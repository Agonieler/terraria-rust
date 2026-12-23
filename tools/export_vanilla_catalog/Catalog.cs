using System.Text.Json;
using System.Text.Json.Serialization;

record Tile(int Id, bool Solid, bool SolidTop, bool FrameImportant, bool NoAttach, bool LavaDeath,
    bool WaterDeath, bool BlockLight, bool TileLighted, int MinPick, float MineResist,
    float[] LightRGB, int? DropItem);

record Wall(int Id, bool House, int? DropItem);

record Item(int Id, int MaxStack, int Damage, float KnockBack, int Crit, int UseTime,
    int UseAnimation, int UseStyle, bool AutoReuse, int Pick, int Axe, int Hammer, int CreateTile,
    int PlaceStyle, int CreateWall, int Shoot, float ShootSpeed, int Mana, int HealLife,
    int HealMana, int BuffType, int BuffTime, int Defense, bool Accessory, bool Consumable,
    int Value, int Rare, int Ammo, int UseAmmo)
{
    public static Item Read(int id, dynamic i) => new(id, i.maxStack, i.damage, i.knockBack,
        i.crit, i.useTime, i.useAnimation, i.useStyle, i.autoReuse, i.pick, i.axe, i.hammer,
        i.createTile, i.placeStyle, i.createWall, i.shoot, i.shootSpeed, i.mana, i.healLife,
        i.healMana, i.buffType, i.buffTime, i.defense, i.accessory, i.consumable, i.value,
        i.rare, i.ammo, i.useAmmo);

    // tr-sim's UseStyle currently ends at RaiseLamp (14). Keep the originals in JSON.
    [JsonIgnore]
    public byte WireStyle => UseStyle switch
    {
        >= 0 and <= 14 => (byte)UseStyle,
        15 or 16 => 0,
        _ => throw new InvalidDataException($"Unknown use style {UseStyle} on item {Id}")
    };
}

record Npc(int Id, int AiStyle, int Width, int Height, int LifeMax, int Damage, int Defense,
    float KnockBackResist, float Value, bool Boss, bool TownNPC, bool Friendly, bool NoGravity,
    bool NoTileCollide)
{
    public static Npc Read(int id, dynamic n) => new(id, n.aiStyle, n.width, n.height, n.lifeMax,
        n.damage, n.defense, n.knockBackResist, n.value, n.boss, n.townNPC, n.friendly,
        n.noGravity, n.noTileCollide);
}

record Projectile(int Id, int AiStyle, int Width, int Height, bool Friendly, bool Hostile,
    int Penetrate, int TimeLeft, bool TileCollide, int ExtraUpdates)
{
    public static Projectile Read(int id, dynamic p) => new(id, p.aiStyle, p.width, p.height,
        p.friendly, p.hostile, p.penetrate, p.timeLeft, p.tileCollide, p.extraUpdates);
}

record Buff(int Id, bool Debuff, bool BuffNoSave, bool LightPet, bool VanityPet);

record Catalog(Tile[] Tiles, Wall[] Walls, Item[] Items, Npc[] Npcs, Projectile[] Projectiles,
    Buff[] Buffs, Npc GreenSlime)
{
    public const string Version = "1.4.6.2";
    public const int Release = 329;

    public static Catalog Read(Server server)
    {
        var items = server.Defaults<Item>("Item", 6196, Item.Read);
        var npcs = server.Defaults<Npc>("NPC", 697, Npc.Read);
        var projectiles = server.Defaults<Projectile>("Projectile", 1137, Projectile.Read);
        var greenSlime = server.GreenSlime();
        var buffs = new Buff[server.Count("Buff", 401)];
        var debuff = server.Field<bool[]>("Main", "debuff");
        var noSave = server.Field<bool[]>("Main", "buffNoSave");
        var light = server.Field<bool[]>("Main", "lightPet");
        var vanity = server.Field<bool[]>("Main", "vanityPet");
        for (int i = 0; i < buffs.Length; i++)
            buffs[i] = new Buff(i, debuff[i], noSave[i], light[i], vanity[i]);
        var sampler = new TileSampler(server);
        return new Catalog(sampler.Tiles(), sampler.Walls(), items, npcs, projectiles, buffs, greenSlime);
    }

    public object Summary(int recipes) => new
    {
        Version, Release,
        counts = new
        {
            tiles = Tiles.Length, walls = Walls.Length, items = Items.Length,
            npcs = Npcs.Length, projectiles = Projectiles.Length, buffs = Buffs.Length, recipes
        },
        seed = 0,
        tileSample = "Frame (0,0) over dirt below rock layer. One primary drop and light sample. " +
            "minPick measures first positive damage (0 if unrestricted or unknown). mineResist estimates inverse damage slope.",
        useStyleFallbacks = Items.Where(i => i.UseStyle != i.WireStyle)
            .Select(i => new { i.Id, i.UseStyle, binaryUseStyle = i.WireStyle }),
        npcVariants = new { greenSlime = GreenSlime, baseType = 1 },
        Tiles, Walls, Items, Npcs, Projectiles, Buffs
    };

    // BinaryWriter emits little-endian primitives. All narrowing casts are checked by the project.
    public void WriteBinary(Stream stream)
    {
        using var w = new BinaryWriter(stream);
        void U16(int value) => w.Write((ushort)value);
        void Optional(int? id, int count)
        {
            if (id < 0 || id >= count) throw new InvalidDataException($"Invalid reference {id} for count {count}");
            U16(id ?? ushort.MaxValue);
        }
        void Flags(params ReadOnlySpan<bool> flags)
        {
            int mask = 0;
            for (int i = 0; i < flags.Length; i++)
                if (flags[i]) mask |= 1 << i;
            w.Write((byte)mask);
        }

        w.Write("TRCAT1"u8);
        w.Write(Release);
        w.Write((uint)Tiles.Length);
        foreach (var t in Tiles)
        {
            U16(t.Id);
            Flags(t.Solid, t.SolidTop, t.FrameImportant, t.NoAttach, t.LavaDeath, t.WaterDeath, t.BlockLight);
            U16(t.MinPick);
            w.Write(t.MineResist);
            foreach (float channel in t.LightRGB) w.Write(channel);
            Optional(t.DropItem, Items.Length);
        }
        w.Write((uint)Walls.Length);
        foreach (var wall in Walls)
        {
            U16(wall.Id);
            Flags(wall.House);
            Optional(wall.DropItem, Items.Length);
        }
        w.Write((uint)Items.Length);
        foreach (var i in Items)
        {
            U16(i.Id);
            U16(i.MaxStack);
            w.Write(i.Damage);
            w.Write(i.KnockBack);
            w.Write((sbyte)i.Crit);
            U16(i.UseTime);
            U16(i.UseAnimation);
            w.Write(i.WireStyle);
            Flags(i.AutoReuse, i.Accessory, i.Consumable);
            U16(i.Pick);
            U16(i.Axe);
            U16(i.Hammer);
            Optional(i.CreateTile == -1 ? null : i.CreateTile, Tiles.Length);
            U16(i.PlaceStyle);
            Optional(i.CreateWall == -1 ? null : i.CreateWall, Walls.Length);
            Optional(i.Shoot == 0 ? null : i.Shoot, Projectiles.Length);
            w.Write(i.ShootSpeed);
            U16(i.Mana);
            w.Write(i.HealLife);
            w.Write(i.HealMana);
            Optional(i.BuffType == 0 ? null : i.BuffType, Buffs.Length);
            w.Write((uint)i.BuffTime);
            w.Write(i.Defense);
            w.Write(i.Value);
            w.Write((sbyte)i.Rare);
            U16(i.Ammo);
            U16(i.UseAmmo);
        }
        w.Write((uint)Npcs.Length);
        foreach (var n in Npcs)
        {
            U16(n.Id);
            U16(n.AiStyle);
            w.Write((float)n.Width);
            w.Write((float)n.Height);
            w.Write(n.LifeMax);
            w.Write(n.Damage);
            w.Write(n.Defense);
            w.Write(n.KnockBackResist);
            w.Write(n.Value);
            Flags(n.Boss, n.TownNPC, n.Friendly, n.NoGravity, n.NoTileCollide);
        }
        w.Write((uint)Projectiles.Length);
        foreach (var p in Projectiles)
        {
            U16(p.Id);
            U16(p.AiStyle);
            w.Write((float)p.Width);
            w.Write((float)p.Height);
            Flags(p.Friendly, p.Hostile, p.TileCollide);
            w.Write(p.Penetrate);
            w.Write((uint)p.TimeLeft);
            w.Write((byte)p.ExtraUpdates);
        }
        w.Write((uint)Buffs.Length);
        foreach (var b in Buffs)
        {
            U16(b.Id);
            Flags(b.Debuff, b.BuffNoSave, b.LightPet, b.VanityPet);
        }
    }
}

// Use the same snapshot as recipes.json, preserving recipe, group and stack order.
static class RecipeBinary
{
    private static readonly string[] FlagNames = [
        "needWater", "needLava", "needHoney", "needSnowBiome", "needGraveyardBiome",
        "alchemy", "needTorchGodsFavor", "needMechdusa", "crimson", "corruption", "notDecraftable"
    ];

    public static void Write(Stream stream, JsonElement data)
    {
        using var w = new BinaryWriter(stream);
        void Stack(JsonElement item)
        {
            w.Write(item.GetProperty("type").GetUInt16());
            w.Write(item.GetProperty("stack").GetUInt16());
        }
        void Stacks(JsonElement items)
        {
            w.Write((byte)items.GetArrayLength());
            foreach (var item in items.EnumerateArray()) Stack(item);
        }

        w.Write("TRREC1\0\0"u8);
        w.Write(data.GetProperty("release").GetInt32());
        var groups = data.GetProperty("groups");
        w.Write((uint)groups.GetArrayLength());
        foreach (var group in groups.EnumerateArray())
        {
            w.Write(group.GetProperty("id").GetInt32());
            w.Write(group.GetProperty("decraftItemId").GetUInt16());
            var valid = group.GetProperty("validItems");
            w.Write((ushort)valid.GetArrayLength());
            foreach (var item in valid.EnumerateArray()) w.Write(item.GetUInt16());
        }

        var recipes = data.GetProperty("recipes");
        w.Write((uint)recipes.GetArrayLength());
        foreach (var recipe in recipes.EnumerateArray())
        {
            w.Write(recipe.GetProperty("id").GetUInt16());
            Stack(recipe.GetProperty("createItem"));
            // Release 329 exposes one signed station ID, with -1 for no station.
            int tile = recipe.GetProperty("requiredTile").GetInt32();
            w.Write((byte)(tile >= 0 ? 1 : 0));
            if (tile >= 0) w.Write((ushort)tile);
            Stacks(recipe.GetProperty("requiredItem"));
            var accepted = recipe.GetProperty("acceptedGroups");
            w.Write((byte)accepted.GetArrayLength());
            foreach (var group in accepted.EnumerateArray()) w.Write(group.GetInt32());
            ushort flags = 0;
            for (int i = 0; i < FlagNames.Length; i++)
                if (recipe.GetProperty(FlagNames[i]).GetBoolean()) flags |= (ushort)(1 << i);
            w.Write(flags);
            Stacks(recipe.GetProperty("customShimmerResults"));
        }
    }
}
