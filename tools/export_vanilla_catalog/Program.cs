using System.Text.Json;

const string Usage = "Usage: dotnet run --project tools/export_vanilla_catalog -- --game-dir <dir> [--out-dir .local/prepared]";

try
{
    string? game = null, output = null;
    for (int i = 0; i < args.Length; i += 2)
    {
        if (i + 1 == args.Length || args[i + 1].StartsWith("--", StringComparison.Ordinal))
            throw new ArgumentException(Usage);
        switch (args[i])
        {
            case "--game-dir" when game == null: game = Path.GetFullPath(args[i + 1]); break;
            case "--out-dir" when output == null: output = Path.GetFullPath(args[i + 1]); break;
            default: throw new ArgumentException(Usage);
        }
    }
    if (game == null) throw new ArgumentException(Usage);
    if (!File.Exists(Path.Combine(game, "TerrariaServer.exe")))
        throw new FileNotFoundException($"No TerrariaServer.exe in {game}");

    string root = Environment.CurrentDirectory;
    string prepared = Path.Combine(root, ".local", "prepared");
    output ??= prepared;
    string relative = Path.GetRelativePath(prepared, output);
    if (Path.IsPathRooted(relative) || relative.Split(Path.DirectorySeparatorChar)[0] == "..")
        throw new ArgumentException("Output must be inside .local/prepared/");
    string parent = root;
    foreach (string component in Path.GetRelativePath(root, output).Split(Path.DirectorySeparatorChar))
    {
        parent = Path.Combine(parent, component);
        if (new DirectoryInfo(parent).LinkTarget != null)
            throw new ArgumentException($"Refusing linked output directory {parent}");
    }

    // Keep even incidental server writes in the private cache. Publish only completed files.
    string scratch = Directory.CreateDirectory(Path.Combine(output, Path.GetRandomFileName())).FullName;
    try
    {
        Environment.CurrentDirectory = scratch;
        var server = new Server(game);
        var (recipes, count) = server.Recipes();
        var catalog = Catalog.Read(server);
        var options = new JsonSerializerOptions { WriteIndented = true, PropertyNamingPolicy = JsonNamingPolicy.CamelCase };
        using (var file = File.Create("catalog.json")) JsonSerializer.Serialize(file, catalog.Summary(count), options);
        var recipeData = JsonSerializer.SerializeToElement(recipes, options);
        using (var file = File.Create("recipes.json")) JsonSerializer.Serialize(file, recipeData, options);
        using (var file = File.Create("recipes.trrec")) RecipeBinary.Write(file, recipeData);
        using (var file = File.Create("catalog.trcat")) catalog.WriteBinary(file);

        foreach (string name in new[] { "catalog.json", "recipes.json", "catalog.trcat", "recipes.trrec" })
            File.Move(name, Path.Combine(output, name), overwrite: true);
        Console.WriteLine($"Terraria {Catalog.Version} release {Catalog.Release} exported to {output}");
        Console.WriteLine($"{catalog.Tiles.Length} tiles, {catalog.Walls.Length} walls, {catalog.Items.Length} items, " +
            $"{catalog.Npcs.Length} NPCs, {catalog.Projectiles.Length} projectiles, {catalog.Buffs.Length} buffs, {count} recipes");
        Console.WriteLine($"Green Slime variant {catalog.GreenSlime.Id} checked and recorded in catalog.json");
        foreach (var item in catalog.Items.Where(i => i.UseStyle != i.WireStyle))
            Console.WriteLine($"Item {item.Id} retains useStyle {item.UseStyle} in JSON. TRCAT1 uses None (0).");
    }
    finally
    {
        Environment.CurrentDirectory = root;
        Directory.Delete(scratch, recursive: true);
    }
    return 0;
}
catch (Exception ex)
{
    Console.Error.WriteLine($"Export failed: {ex.Message}");
    if (ex.InnerException != null) Console.Error.WriteLine(ex.GetBaseException().Message);
    return 1;
}
