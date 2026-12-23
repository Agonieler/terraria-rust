using System.Reflection;

// A single active tile at frame (0,0), with empty neighbors and ground below.
// These are observations of one world state, not universal drop or lighting rules.
sealed class TileSampler
{
    const int X = 50, Y = 50;
    readonly Server server;
    readonly Array grid;
    readonly Type tileType;
    readonly object player, scanner, random, black;
    readonly MethodInfo pick, light, drop, wallDrop;
    readonly int hit;

    public TileSampler(Server server)
    {
        this.server = server;
        server.Set("Main", "worldSurface", 25d);
        server.Set("Main", "rockLayer", 35d);
        grid = server.Field<Array>("Main", "tile");
        tileType = server.TypeOf("Tile");
        for (int x = X - 15; x <= X + 15; x++)
            for (int y = Y - 15; y <= Y + 15; y++)
                grid.SetValue(Activator.CreateInstance(tileType), x, y);
        dynamic ground = grid.GetValue(X, Y + 1)!;
        ground.active(true);
        ground.type = (ushort)0;

        player = server.Field<Array>("Main", "player").GetValue(0)!;
        hit = ((dynamic)player).hitTile.HitObject(X, Y, 1);
        pick = server.Method("Player", "GetPickaxeDamage");
        drop = server.Method("WorldGen", "KillTile_GetItemDrops");
        wallDrop = server.Method("WorldGen", "KillWall_GetItemDrops");
        scanner = Activator.CreateInstance(server.TypeOf("Graphics.Light.TileLightScanner"))!;
        light = server.Method("Graphics.Light.TileLightScanner", "ApplyTileLight");
        random = Activator.CreateInstance(server.TypeOf("Utilities.FastRandom"), 0)!;
        black = Activator.CreateInstance(light.GetParameters()[4].ParameterType.GetElementType()!)!;
    }

    (int MinPick, float Resist) Mining(object tile)
    {
        int Damage(int power) => (int)pick.Invoke(player, [X, Y, power, hit, tile])!;
        // Estimate the slope above any pick threshold. Subtraction removes flat bonuses.
        int slope = Damage(2400) - Damage(1200);
        float resist = slope > 0 ? 1200f / slope : 0;
        if (Damage(1) > 0 || Damage(1200) <= 0) return (0, resist);
        int low = 2, high = 1200;
        while (low < high)
        {
            int mid = (low + high) / 2;
            if (Damage(mid) > 0) high = mid;
            else low = mid + 1;
        }
        return (low, resist);
    }

    float[] Light(object tile)
    {
        object[] args = [tile, X, Y, random, black];
        light.Invoke(scanner, args);
        dynamic rgb = args[4];
        return [rgb.X, rgb.Y, rgb.Z];
    }

    bool[] Flags(string name) => server.Field<bool[]>("Main", name);

    public Tile[] Tiles()
    {
        var rows = new Tile[server.Count("Tile", 754)];
        var solid = Flags("tileSolid");
        var top = Flags("tileSolidTop");
        var important = Flags("tileFrameImportant");
        var noAttach = Flags("tileNoAttach");
        var lava = Flags("tileLavaDeath");
        var water = Flags("tileWaterDeath");
        var block = Flags("tileBlockLight");
        var lighted = Flags("tileLighted");
        for (int id = 0; id < rows.Length; id++)
        {
            dynamic tile = Activator.CreateInstance(tileType)!;
            tile.active(true);
            tile.type = (ushort)id;
            tile.frameX = tile.frameY = (short)0;
            grid.SetValue((object)tile, X, Y);
            var (minPick, resist) = Mining((object)tile);
            float[] rgb = lighted[id] ? Light((object)tile) : [0, 0, 0];
            object[] args = [X, Y, tile, 0, 1, 0, 1, false, true];
            drop.Invoke(null, args);
            int item = (int)args[3];
            rows[id] = new Tile(id, solid[id], top[id], important[id], noAttach[id], lava[id],
                water[id], block[id], lighted[id], minPick, resist, rgb, item > 0 ? item : null);
        }
        return rows;
    }

    public Wall[] Walls()
    {
        var rows = new Wall[server.Count("Wall", 367)];
        var house = Flags("wallHouse");
        for (int id = 0; id < rows.Length; id++)
        {
            dynamic tile = Activator.CreateInstance(tileType)!;
            tile.wall = (ushort)id;
            int item = (int)wallDrop.Invoke(null, [tile])!;
            rows[id] = new Wall(id, house[id], item > 0 ? item : null);
        }
        return rows;
    }
}
