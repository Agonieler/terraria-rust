using System.Collections;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.Loader;

// Load only runtime dependencies of the selected server. Never start its entry point.
sealed class Server
{
    const BindingFlags Static = BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
    const BindingFlags Instance = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;
    readonly Assembly server;
    readonly string directory;

    public Server(string gameDir)
    {
        directory = gameDir;
        server = AssemblyLoadContext.Default.LoadFromAssemblyPath(Path.Combine(directory, "TerrariaServer.exe"));
        AssemblyLoadContext.Default.Resolving += (_, name) => Resolve(name);
        AppDomain.CurrentDomain.AssemblyResolve += (_, args) => Resolve(new AssemblyName(args.Name));

        var version = server.GetName().Version;
        int release = Field<int>("Main", "curRelease");
        if (version?.ToString() != Catalog.Version || release != Catalog.Release)
            throw new InvalidDataException($"Unsupported server {version}, release {release}");

        // Main's static initializer needs a save path even in dedicated server mode.
        Set("Program", "SavePath", Environment.CurrentDirectory);
        Set("Main", "dedServ", true);
        Set("Main", "rand", Activator.CreateInstance(TypeOf("Utilities.UnifiedRandom"), 0)!);
        dynamic worldRandom = TypeOf("WorldGen").GetProperty("genRand", Static)!.GetValue(null)!;
        worldRandom.SetSeed(0);
        Init("Main", "Initialize_TileAndNPCData1");
        Init("Main", "Initialize_TileAndNPCData2");
        Init("ID.TorchID", "Initialize");
        Init("Minecart", "Initialize");
        Fill("player");
        Fill("npc");
        Fill("projectile");
        Fill("recipe");
        Init("Lang", "InitializeLegacyLocalization");
        Init("Recipe", "SetupRecipeGroups");
        Init("ID.ContentSamples", "Initialize");
    }

    Assembly? Resolve(AssemblyName request)
    {
        string? name = request.Name;
        if (string.IsNullOrEmpty(name) || name != Path.GetFileName(name) ||
            name == "mscorlib" || name == "System" || name.StartsWith("System.", StringComparison.Ordinal))
            return null;

        var context = AssemblyLoadContext.Default;
        var loaded = context.Assemblies.FirstOrDefault(a => AssemblyName.ReferenceMatchesDefinition(a.GetName(), request));
        if (loaded != null) return loaded;

        string dll = name + ".dll";
        string local = Path.Combine(directory, dll);
        if (File.Exists(local)) return context.LoadFromAssemblyPath(local);

        foreach (string resource in server.GetManifestResourceNames())
        {
            string filename = resource.EndsWith(".compressed", StringComparison.OrdinalIgnoreCase)
                ? resource[..^".compressed".Length] : resource;
            if (!filename.Equals(dll, StringComparison.OrdinalIgnoreCase) &&
                !filename.EndsWith("." + dll, StringComparison.OrdinalIgnoreCase)) continue;

            using var stream = server.GetManifestResourceStream(resource)!;
            int first = stream.ReadByte(), second = stream.ReadByte();
            stream.Position = 0;
            if (first == 'M' && second == 'Z') return context.LoadFromStream(stream);

            using Stream inflated = (first, second) switch
            {
                (0x1f, 0x8b) => new GZipStream(stream, CompressionMode.Decompress),
                (0x78, _) when (first * 256 + second) % 31 == 0 => new ZLibStream(stream, CompressionMode.Decompress),
                _ => new DeflateStream(stream, CompressionMode.Decompress)
            };
            using var image = new MemoryStream();
            inflated.CopyTo(image);
            image.Position = 0;
            return context.LoadFromStream(image);
        }
        return null;
    }

    public Type TypeOf(string name) => server.GetType("Terraria." + name, throwOnError: true)!;
    public T Field<T>(string type, string name) => (T)TypeOf(type).GetField(name, Static)!.GetValue(null)!;
    public void Set(string type, string name, object value) => TypeOf(type).GetField(name, Static)!.SetValue(null, value);
    public MethodInfo Method(string type, string name) => TypeOf(type).GetMethod(name, Static | Instance)
        ?? throw new MissingMethodException(type, name);

    void Init(string type, string method) => Method(type, method).Invoke(null, null);

    void Fill(string name)
    {
        var array = Field<Array>("Main", name);
        Type type = array.GetType().GetElementType()!;
        for (int i = 0; i < array.Length; i++)
            array.SetValue(Activator.CreateInstance(type), i);
    }

    public int Count(string kind, int expected)
    {
        int count = Convert.ToInt32(Field<object>($"ID.{kind}ID", "Count"));
        if (count != expected) throw new InvalidDataException($"Expected {expected} {kind} IDs, got {count}");
        return count;
    }

    public T[] Defaults<T>(string kind, int expected, Func<int, dynamic, T> read)
    {
        var result = new T[Count(kind, expected)];
        var method = Method(kind, "SetDefaults");
        for (int id = 0; id < result.Length; id++)
        {
            try
            {
                object entity = Activator.CreateInstance(TypeOf(kind))!;
                method.Invoke(entity, kind == "Projectile" ? [id] : [id, null]);
                result[id] = read(id, entity);
            }
            catch (Exception ex)
            {
                throw new InvalidDataException($"{kind} {id} failed", ex);
            }
        }
        return result;
    }

    public Npc GreenSlime()
    {
        int id = Field<short>("ID.NPCID", "GreenSlime");
        dynamic npc = Activator.CreateInstance(TypeOf("NPC"))!;
        Method("NPC", "SetDefaultsFromNetId").Invoke((object)npc, [id, null]);
        if (npc.netID != id || npc.type != 1 || npc.aiStyle != 1 || npc.lifeMax <= 0)
            throw new InvalidDataException("Unexpected Green Slime variant");
        return Npc.Read(id, (object)npc);
    }

    public (object Data, int Count) Recipes()
    {
        Init("Recipe", "SetupRecipes");
        int count = Field<int>("Recipe", "numRecipes");
        var slots = Field<Array>("Main", "recipe");
        if (count <= 0 || count > slots.Length) throw new InvalidDataException($"Invalid recipe count {count}");

        static object Stack(dynamic item) => new { item.type, item.stack };
        static object[] Stacks(IEnumerable? items) => items == null ? [] :
            items.Cast<dynamic>().Where(i => i.type > 0 && i.stack > 0).Select(i => Stack((object)i)).ToArray();

        var recipes = slots.Cast<dynamic>().Take(count).Select((r, id) => new
        {
            id,
            createItem = Stack((object)r.createItem),
            requiredItem = Stacks((IEnumerable)r.requiredItem),
            r.requiredTile,
            acceptedGroups = ((int[])r.acceptedGroups).Where(g => g >= 0).ToArray(),
            r.needHoney, r.needWater, r.needLava, r.needTorchGodsFavor, r.alchemy,
            r.needSnowBiome, r.needGraveyardBiome, r.needMechdusa, r.crimson, r.corruption,
            r.notDecraftable,
            customShimmerResults = Stacks((IEnumerable?)r.customShimmerResults)
        }).ToArray();
        var groups = Field<IDictionary>("RecipeGroup", "recipeGroups").Values.Cast<dynamic>()
            .OrderBy(g => (int)g.RegisteredId).Select(g => new
            {
                id = g.RegisteredId,
                validItems = ((IEnumerable<int>)g.ValidItems).Order().ToArray(),
                g.DecraftItemId
            }).ToArray();
        return (new { Catalog.Release, count, groups, recipes }, count);
    }
}
