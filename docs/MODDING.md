# Native Modding Guide (`tr-mod`)

`terraria-rust` runs mods **natively on both Desktop and Android arm64** using a zero-dependency, `#![forbid(unsafe_code)]` WebAssembly 1.0 MVP interpreter (`crates/tr-mod/src/wasm_vm.rs`) paired with a data-driven `.trmod` package format.

---

## 1. Where Mods Live

- **Desktop**: `<profile_root>/Mods/`
- **Android**: `/sdcard/Android/data/org.terrariarust.app/files/Mods/`

Supported formats inside `Mods/`:
1. **Single-file `.trmod` archive** (`TRMOD1` binary container with FNV-1a/CRC integrity check)
2. **Unpacked folder** (`Mods/<mod_id>/mod.json` + optional `module.wasm` + optional `assets/`)

Load order and enabled/disabled state persist automatically in `Mods/enabled.json` and can be changed live in **Main Menu → Workshop → Native Mods**.

---

## 2. `mod.json` Manifest Schema

```json
{
  "id": "my-awesome-mod",
  "name": "My Awesome Mod",
  "version": "1.0.0",
  "author": "YourName",
  "description": "Adds custom gear and native Wasm gameplay hooks.",
  "api_version": "1.0",
  "wasm_entry": "module.wasm",
  "dependencies": [],
  "items": [
    {
      "key": "void_blade",
      "name": "Void Blade",
      "tooltip": "Forged from starlight.",
      "damage": 120,
      "damage_class": "melee",
      "crit": 10,
      "use_time": 16,
      "knockback": 6.0,
      "auto_reuse": true,
      "shoot": 12,
      "shoot_speed": 14.0,
      "rarity": 9,
      "value_copper": 200000,
      "icon_vanilla_fallback": 757
    }
  ],
  "recipes": [
    {
      "result": "my-awesome-mod:void_blade",
      "result_stack": 1,
      "ingredients": [
        [75, 10],
        [22, 12]
      ],
      "station_tile": 16
    }
  ],
  "npcs": [],
  "loot_rules": []
}
```

- Runtime IDs are allocated deterministically in load order (`>= 10_000` for items, `>= 2_000` for NPCs).
- References inside recipes and loot rules accept either vanilla numeric IDs (`75`) or namespaced modded keys (`"my-awesome-mod:void_blade"`).

---

## 3. Native WebAssembly Host ABI (`tr_mod`)

Compile any Rust (`wasm32-unknown-unknown`), C/Zig, AssemblyScript, or TinyGo module importing from `"tr_mod"` (or `"env"`). Every hook runs inside a deterministic fuel budget (`100_000` ops/hook by default); traps or infinite loops are isolated cleanly without crashing the game.

### Host Imports (`"tr_mod"`)

| Function | Signature | Description |
|---|---|---|
| `tr_log` | `(ptr: i32, len: i32)` | Write UTF-8 message to mod log |
| `tr_chat` | `(ptr: i32, len: i32, r: i32, g: i32, b: i32)` | Post colored message to in-game chat |
| `tr_spawn_item` | `(item_id: i32, stack: i32, x: f32, y: f32)` | Spawn world item drop at world pixels `(x, y)` |
| `tr_give_item` | `(item_id: i32, stack: i32)` | Add item directly to player inventory |
| `tr_add_buff` | `(buff_id: i32, ticks: i32)` | Apply buff to player (60 ticks = 1 second) |
| `tr_spawn_npc` | `(npc_id: i32, x: f32, y: f32)` | Spawn NPC at world pixels `(x, y)` |
| `tr_spawn_projectile` | `(proj_id: i32, x: f32, y: f32, vx: f32, vy: f32, dmg: i32)` | Spawn projectile |
| `tr_get_tile` | `(tx: i32, ty: i32) -> i32` | Read active tile ID (`-1` if air / out of bounds) |
| `tr_set_tile` | `(tx: i32, ty: i32, tile_id: i32)` | Set tile (`-1` breaks/clears tile) |
| `tr_get_player_x` / `y` | `() -> f32` | Query player center X / Y in world pixels |
| `tr_get_player_life` | `() -> i32` | Query player current HP |
| `tr_heal_player` | `(amount: i32)` | Heal player HP (clamped to max life) |
| `tr_world_tick` | `() -> i64` | Current simulation tick |
| `tr_world_time` | `() -> f32` | Current day/night clock |
| `tr_is_day` | `() -> i32` | `1` during daytime, `0` at night |
| `tr_play_sound` | `(sound_id: i32)` | Queue SFX playback |

### Guest Exports (Lifecycle Hooks)

All exports are optional:

- `on_load()` — called once when the mod is instantiated
- `on_world_load()` — called when entering or reloading a world
- `on_tick()` — called every simulation tick (60 Hz)
- `on_player_use_item(item_id: i32, x: f32, y: f32)`
- `on_npc_killed(npc_id: i32, x: f32, y: f32)`
- `on_tile_mined(tile_id: i32, tx: i32, ty: i32)`
- `on_chat_command(cmd_ptr: i32, cmd_len: i32, args_ptr: i32, args_len: i32)` — receives `/command args` UTF-8 slices written into guest memory (using exported `tr_alloc(len)` if present, otherwise scratch offset `0xF000`).

---

## 4. Built-in Reference Mods

See [crates/tr-mod/src/builtin_mods.rs](../crates/tr-mod/src/builtin_mods.rs) for two complete working examples that emit real `.wasm` modules and `.trmod` archives:
- **`starlight-arsenal`**: custom items, recipes, boss loot, `/starlight` kit command, and twin star projectile swing hook.
- **`qol-veinminer`**: native Wasm ore vein mining via `tr_get_tile` / `tr_set_tile` and `/mods` status command.
