//! Built-in native Wasm + data-driven mods (Starlight Arsenal & QoL VeinMiner).
#![forbid(unsafe_code)]

use crate::loader::{ModPackage, ModSource, encode_trmod};
use crate::manifest::{
    ItemRef, MOD_ITEM_ID_START, ModItemDef, ModLootRule, ModManifest, ModRecipeDef,
};
use crate::wasm_vm::{CodeBuilder, ValType, WasmBuilder};
use ValType::{F32, I32};
use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub const STARLIGHT_MOD_ID: &str = "starlight-arsenal";
pub const VEINMINER_MOD_ID: &str = "qol-veinminer";

// ABI v1 takes numeric IDs. Starlight must be the first mod declaring items.
const GREATSWORD: i32 = MOD_ITEM_ID_START as i32;
const ELIXIR: i32 = GREATSWORD + 4;

fn starlight_item(key: &str) -> ItemRef {
    ItemRef::Modded {
        mod_id: STARLIGHT_MOD_ID.into(),
        key: key.into(),
    }
}

fn starlight_items() -> Vec<ModItemDef> {
    vec![
        ModItemDef {
            key: "starlight_greatsword".into(),
            name: "Starlight Greatsword".into(),
            tooltip: "Launches twin stars with each swing".into(),
            damage: 135,
            damage_class: "melee".into(),
            crit: 12,
            use_time: 16,
            knockback: 6.5,
            auto_reuse: true,
            shoot: Some(12),
            shoot_speed: 14.0,
            rarity: 9,
            value_copper: 250_000,
            icon_vanilla_fallback: 757,
            ..Default::default()
        },
        ModItemDef {
            key: "astral_longbow".into(),
            name: "Astral Longbow".into(),
            damage: 88,
            damage_class: "ranged".into(),
            crit: 10,
            use_time: 18,
            knockback: 4.0,
            auto_reuse: true,
            shoot: Some(1),
            shoot_speed: 15.0,
            rarity: 8,
            value_copper: 180_000,
            icon_vanilla_fallback: 39,
            ..Default::default()
        },
        ModItemDef {
            key: "nebula_pickaxe".into(),
            name: "Nebula Pickaxe".into(),
            damage: 48,
            damage_class: "melee".into(),
            pick: 225,
            use_time: 12,
            knockback: 5.0,
            auto_reuse: true,
            rarity: 10,
            value_copper: 220_000,
            icon_vanilla_fallback: 2781,
            ..Default::default()
        },
        ModItemDef {
            key: "celestial_boots".into(),
            name: "Celestial Boots".into(),
            defense: 6,
            accessory: true,
            rarity: 7,
            value_copper: 150_000,
            icon_vanilla_fallback: 54,
            ..Default::default()
        },
        ModItemDef {
            key: "starlight_elixir".into(),
            name: "Starlight Elixir".into(),
            heal_life: 150,
            heal_mana: 100,
            buff_id: Some(5),
            buff_time: 18_000,
            consumable: true,
            max_stack: 30,
            rarity: 6,
            value_copper: 15_000,
            icon_vanilla_fallback: 499,
            ..Default::default()
        },
    ]
}

pub fn starlight_arsenal_package() -> ModPackage {
    use ItemRef::Vanilla;
    let manifest = ModManifest {
        id: STARLIGHT_MOD_ID.into(),
        name: "Starlight Arsenal".into(),
        description: "Craft gear from Fallen Stars or type /starlight for a sword and elixirs."
            .into(),
        version: "1.0.0".into(),
        author: "Terraria Rust Core".into(),
        wasm_entry: Some("module.wasm".into()),
        items: starlight_items(),
        recipes: vec![
            ModRecipeDef {
                result: starlight_item("starlight_greatsword"),
                ingredients: vec![(Vanilla(75), 15), (Vanilla(22), 12)],
                station_tile: Some(16),
                ..Default::default()
            },
            ModRecipeDef {
                result: starlight_item("nebula_pickaxe"),
                ingredients: vec![(Vanilla(75), 10), (Vanilla(19), 10)],
                station_tile: Some(16),
                ..Default::default()
            },
            ModRecipeDef {
                result: starlight_item("starlight_elixir"),
                ingredients: vec![(Vanilla(126), 1), (Vanilla(75), 3)],
                ..Default::default()
            },
        ],
        loot_rules: vec![
            ModLootRule {
                npc_id: 4,
                item: starlight_item("starlight_elixir"),
                chance: 1.0,
                min_stack: 2,
                max_stack: 4,
            },
            ModLootRule {
                npc_id: 50,
                item: starlight_item("celestial_boots"),
                chance: 0.5,
                min_stack: 1,
                max_stack: 1,
            },
        ],
        ..Default::default()
    };
    ModPackage {
        manifest,
        wasm_bytes: Some(starlight_wasm()),
        assets: Default::default(),
        source: ModSource::Builtin,
    }
}

pub fn qol_veinminer_package() -> ModPackage {
    ModPackage {
        manifest: ModManifest {
            id: VEINMINER_MOD_ID.into(),
            name: "QoL VeinMiner".into(),
            description: "Mine matching ore directly above, below and beside each ore block."
                .into(),
            version: "1.0.0".into(),
            author: "Terraria Rust Core".into(),
            wasm_entry: Some("module.wasm".into()),
            ..Default::default()
        },
        wasm_bytes: Some(veinminer_wasm()),
        assets: Default::default(),
        source: ModSource::Builtin,
    }
}

pub fn builtin_mod_packages() -> Vec<ModPackage> {
    vec![starlight_arsenal_package(), qol_veinminer_package()]
}

/// Seed a new installation only. Even an unreadable or malformed mod belongs to the user.
pub fn install_builtin_trmods_if_empty(mods_dir: &Path) -> io::Result<usize> {
    fs::create_dir_all(mods_dir)?;
    for entry in fs::read_dir(mods_dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if (kind.is_file() && path.extension().is_some_and(|ext| ext == "trmod"))
            || (kind.is_dir() && path.join("mod.json").try_exists()?)
        {
            return Ok(0);
        }
    }

    let mut created = Vec::new();
    let result = builtin_mod_packages().into_iter().try_for_each(|package| {
        let bytes = encode_trmod(&package);
        if bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid built-in mod",
            ));
        }
        let path = mods_dir.join(format!("{}.trmod", package.manifest.id));
        // A file created after the scan must never be truncated.
        let mut file = fs::File::create_new(&path)?;
        created.push(path);
        file.write_all(&bytes)
    });
    if let Err(error) = result {
        // A partial install would prevent a later retry. Only clean up files
        // that this call created, never the path that failed create_new.
        for path in created {
            let _ = fs::remove_file(path);
        }
        return Err(error);
    }
    Ok(created.len())
}

// Both scripts keep static text at the start of page zero. The runtime places
// command arguments in the last 4 KiB of that page.
struct Script {
    wasm: WasmBuilder,
    chat: u32,
    next_text: u32,
}

impl Script {
    fn new() -> Self {
        let mut wasm = WasmBuilder::new();
        wasm.add_memory(1, Some(1));
        let ty = wasm.add_type([I32; 5], []);
        let chat = wasm.add_import_func("tr_mod", "tr_chat", ty);
        Self {
            wasm,
            chat,
            next_text: 0,
        }
    }

    fn import(&mut self, name: &str, params: &[ValType], results: &[ValType]) -> u32 {
        let ty = self.wasm.add_type(params, results);
        self.wasm.add_import_func("tr_mod", name, ty)
    }

    fn hook(&mut self, name: &str, params: &[ValType], code: CodeBuilder) {
        let ty = self.wasm.add_type(params, []);
        self.wasm.add_func(ty, [], code, name);
    }

    fn emit_chat(&mut self, code: &mut CodeBuilder, text: &str, [r, g, b]: [u8; 3]) {
        let ptr = self.next_text;
        self.next_text += text.len() as u32;
        assert!(self.next_text <= 0xf000);
        self.wasm.add_data_segment(ptr, text);
        code.i32_const(ptr as i32)
            .i32_const(text.len() as i32)
            .i32_const(r.into())
            .i32_const(g.into())
            .i32_const(b.into())
            .call(self.chat);
    }

    fn world_load(&mut self, text: &str, color: [u8; 3]) {
        let mut code = CodeBuilder::new();
        self.emit_chat(&mut code, text, color);
        self.hook("on_world_load", &[], code);
    }
}

// At function scope br_if 0 returns from the hook. Test length before reading
// any command bytes, then return on the first mismatched byte.
fn command_body(name: &str) -> CodeBuilder {
    let mut code = CodeBuilder::new();
    code.local_get(1)
        .i32_const(name.len() as i32)
        .i32_ne()
        .br_if(0);
    for (offset, byte) in name.bytes().enumerate() {
        code.local_get(0)
            .i32_const(offset as i32)
            .i32_add()
            .raw(&[0x2d, 0, 0]) // i32.load8_u, alignment 1, offset 0
            .i32_const(byte.into())
            .i32_ne()
            .br_if(0);
    }
    code
}

// Each event passes its item, NPC or tile ID as the first parameter.
fn body_for_ids(ids: &[i32]) -> CodeBuilder {
    let mut code = CodeBuilder::new();
    for (index, &id) in ids.iter().enumerate() {
        code.local_get(0).i32_const(id).i32_eq();
        if index != 0 {
            code.i32_or();
        }
    }
    code.i32_eqz().br_if(0);
    code
}

fn starlight_wasm() -> Vec<u8> {
    let mut script = Script::new();
    let spawn = script.import("tr_spawn_item", &[I32, I32, F32, F32], &[]);
    let shot = script.import("tr_spawn_projectile", &[I32, F32, F32, F32, F32, I32], &[]);
    let sound = script.import("tr_play_sound", &[I32], &[]);
    let give = script.import("tr_give_item", &[I32; 2], &[]);
    let buff = script.import("tr_add_buff", &[I32; 2], &[]);

    script.world_load(
        "Starlight Arsenal v1.0.0 active (Native Wasm)! Type /starlight for gear.",
        [120, 220, 255],
    );

    let mut kill = body_for_ids(&[4, 50]);
    kill.i32_const(ELIXIR)
        .i32_const(2)
        .local_get(1)
        .local_get(2)
        .call(spawn);
    script.emit_chat(
        &mut kill,
        "Starlight blessing dropped from boss!",
        [255, 225, 110],
    );
    script.hook("on_npc_killed", &[I32, F32, F32], kill);

    let mut swing = body_for_ids(&[GREATSWORD]);
    for vy in [-2.5, 2.5] {
        swing
            .i32_const(12)
            .local_get(1)
            .local_get(2)
            .f32_const(10.0)
            .f32_const(vy)
            .i32_const(135)
            .call(shot);
    }
    swing.i32_const(1).call(sound);
    script.hook("on_player_use_item", &[I32, F32, F32], swing);

    let mut command = command_body("starlight");
    command
        .i32_const(GREATSWORD)
        .i32_const(1)
        .call(give)
        .i32_const(ELIXIR)
        .i32_const(5)
        .call(give)
        .i32_const(5)
        .i32_const(18_000)
        .call(buff);
    script.emit_chat(
        &mut command,
        "Granted Starlight Greatsword + 5 Starlight Elixirs!",
        [100, 255, 210],
    );
    script.hook("on_chat_command", &[I32; 4], command);
    script.wasm.finish()
}

fn veinminer_wasm() -> Vec<u8> {
    let mut script = Script::new();
    let read = script.import("tr_get_tile", &[I32; 2], &[I32]);
    let write = script.import("tr_set_tile", &[I32; 3], &[]);

    script.world_load(
        "QoL VeinMiner v1.0.0 active (Native Wasm)! Mine ore veins or type /mods.",
        [170, 255, 150],
    );

    // Private guest function clear_matching(ore, nx, ny) reuses the exact
    // coordinates read from the live world for the queued tile mutation.
    let ty = script.wasm.add_type([I32; 3], []);
    let clear_matching = script.wasm.add_func(
        ty,
        [],
        CodeBuilder::new()
            .local_get(1)
            .local_get(2)
            .call(read)
            .local_get(0)
            .i32_ne()
            .br_if(0)
            .local_get(1)
            .local_get(2)
            .i32_const(-1)
            .call(write),
        None,
    );
    let mut mine = body_for_ids(&[6, 7, 8, 9, 22, 58, 166, 167, 168, 169, 204]);
    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        mine.local_get(0).local_get(1);
        if dx != 0 {
            mine.i32_const(dx).i32_add();
        }
        mine.local_get(2);
        if dy != 0 {
            mine.i32_const(dy).i32_add();
        }
        mine.call(clear_matching);
    }
    script.hook("on_tile_mined", &[I32; 3], mine);

    let mut command = command_body("mods");
    script.emit_chat(
        &mut command,
        "Native Wasm Mod Engine: 2 active mods (starlight-arsenal, qol-veinminer)",
        [255, 235, 120],
    );
    script.hook("on_chat_command", &[I32; 4], command);
    script.wasm.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{ModHostCommand, ModWorldView};
    use crate::loader::{ModManager, decode_trmod};
    use crate::runtime::ModRuntime;
    use ModHostCommand::*;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tr_core::Color;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "tr-builtin-mods-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn runtime() -> ModRuntime {
        let mut runtime = ModRuntime::new();
        for package in builtin_mod_packages() {
            let init = runtime
                .load_wasm_mod(
                    package.manifest.id,
                    package.wasm_bytes.as_deref().unwrap(),
                    &ModWorldView::default(),
                )
                .unwrap();
            assert!(init.is_empty());
        }
        runtime
    }

    fn chat(id: &str, text: &str, [r, g, b]: [u8; 3]) -> ModHostCommand {
        ChatMessage {
            mod_id: id.into(),
            text: text.into(),
            color: Color::rgb(r, g, b),
        }
    }

    #[test]
    fn both_archives_round_trip_with_wasm_and_metadata() {
        let packages = builtin_mod_packages();
        assert_eq!(packages.len(), 2);
        for (mut package, id) in packages
            .into_iter()
            .zip([STARLIGHT_MOD_ID, VEINMINER_MOD_ID])
        {
            assert_eq!(package.source, ModSource::Builtin);
            assert_eq!(package.manifest.id, id);
            assert_eq!(package.manifest.author, "Terraria Rust Core");
            assert_eq!(package.manifest.version, "1.0.0");
            assert_eq!(package.manifest.wasm_entry.as_deref(), Some("module.wasm"));
            assert!(
                package
                    .wasm_bytes
                    .as_ref()
                    .unwrap()
                    .starts_with(b"\0asm\x01\0\0\0")
            );
            let archive = encode_trmod(&package);
            let path = PathBuf::from(format!("{id}.trmod"));
            let decoded = decode_trmod(&archive, path.clone()).unwrap();
            package.source = ModSource::Archive(path);
            assert_eq!(decoded, package);
            assert_eq!(encode_trmod(&decoded), archive);
        }
    }

    #[test]
    fn first_install_creates_discoverable_archives_and_preserves_edits() {
        let tmp = TempDir::new();
        let dir = tmp.0.join("Mods");
        assert_eq!(install_builtin_trmods_if_empty(&dir).unwrap(), 2);
        let manager = ModManager::discover(&dir, vec![]);
        let active = manager.enabled_packages();
        assert_eq!(active.len(), 2);
        for mut package in builtin_mod_packages() {
            let path = dir.join(format!("{}.trmod", package.manifest.id));
            package.source = ModSource::Archive(path);
            assert!(active.iter().any(|p| **p == package));
        }
        let edited = dir.join("starlight-arsenal.trmod");
        fs::write(&edited, "custom file").unwrap();
        assert_eq!(install_builtin_trmods_if_empty(&dir).unwrap(), 0);
        assert_eq!(fs::read(edited).unwrap(), b"custom file");
    }

    #[test]
    fn failed_second_create_preserves_the_collision_and_allows_retry() {
        let tmp = TempDir::new();
        let collision = tmp.0.join("qol-veinminer.trmod");
        fs::create_dir(&collision).unwrap();
        assert!(install_builtin_trmods_if_empty(&tmp.0).is_err());
        assert!(collision.is_dir());
        assert!(!tmp.0.join("starlight-arsenal.trmod").exists());
        fs::remove_dir(collision).unwrap();
        fs::write(tmp.0.join("enabled.json"), "[]").unwrap();
        assert_eq!(install_builtin_trmods_if_empty(&tmp.0).unwrap(), 2);
        assert_eq!(install_builtin_trmods_if_empty(&tmp.0).unwrap(), 0);
    }

    #[test]
    fn either_user_mod_format_prevents_seeding_even_if_invalid() {
        let tmp = TempDir::new();
        let dir = &tmp.0;
        let file = dir.join("user.trmod");
        fs::write(&file, b"private").unwrap();
        assert_eq!(install_builtin_trmods_if_empty(dir).unwrap(), 0);
        assert_eq!(fs::read(&file).unwrap(), b"private");
        fs::remove_file(file).unwrap();
        fs::create_dir(dir.join("user")).unwrap();
        fs::write(dir.join("user/mod.json"), b"{}").unwrap();
        assert_eq!(install_builtin_trmods_if_empty(dir).unwrap(), 0);
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }

    #[test]
    fn registry_resolves_starlight_items_recipes_and_loot_in_manifest_order() {
        let tmp = TempDir::new();
        let manager = ModManager::discover(&tmp.0, builtin_mod_packages());
        let registry = &manager.registry;
        for (key, id) in [
            ("starlight_greatsword", 10_000),
            ("astral_longbow", 10_001),
            ("nebula_pickaxe", 10_002),
            ("celestial_boots", 10_003),
            ("starlight_elixir", 10_004),
        ] {
            assert_eq!(registry.item_id(STARLIGHT_MOD_ID, key), Some(id));
        }
        assert!(registry.item_def(10_005).is_none());
        let active = manager.enabled_packages();
        let manifest = &active
            .iter()
            .find(|p| p.manifest.id == STARLIGHT_MOD_ID)
            .unwrap()
            .manifest;
        let recipes: Vec<_> = manifest
            .recipes
            .iter()
            .map(|recipe| {
                let ingredients: Vec<_> = recipe
                    .ingredients
                    .iter()
                    .map(|(item, count)| (registry.resolve_item(item).unwrap(), *count))
                    .collect();
                (
                    registry.resolve_item(&recipe.result).unwrap(),
                    recipe.result_stack,
                    ingredients,
                    recipe.station_tile,
                )
            })
            .collect();
        assert_eq!(
            recipes,
            [
                (10_000, 1, vec![(75, 15), (22, 12)], Some(16)),
                (10_002, 1, vec![(75, 10), (19, 10)], Some(16)),
                (10_004, 1, vec![(126, 1), (75, 3)], None),
            ]
        );
        let drops: Vec<_> = manifest
            .loot_rules
            .iter()
            .map(|rule| {
                (
                    rule.npc_id,
                    registry.resolve_item(&rule.item).unwrap(),
                    rule.chance,
                    rule.min_stack,
                    rule.max_stack,
                )
            })
            .collect();
        assert_eq!(drops, [(4, 10_004, 1.0, 2, 4), (50, 10_003, 0.5, 1, 1)]);
    }

    #[test]
    fn both_world_load_messages_survive_chat_scratch_writes() {
        let mut rt = runtime();
        let view = ModWorldView::default();
        let expected = [
            chat(
                STARLIGHT_MOD_ID,
                "Starlight Arsenal v1.0.0 active (Native Wasm)! Type /starlight for gear.",
                [120, 220, 255],
            ),
            chat(
                VEINMINER_MOD_ID,
                "QoL VeinMiner v1.0.0 active (Native Wasm)! Mine ore veins or type /mods.",
                [170, 255, 150],
            ),
        ];
        assert_eq!(rt.on_world_load(&view), expected);
        assert!(
            rt.on_chat_command("other", &"x".repeat(4089), &view)
                .is_empty()
        );
        assert_eq!(rt.on_world_load(&view), expected);
    }

    #[test]
    fn greatsword_fires_two_stars_and_one_sound_only_for_its_own_id() {
        let mut rt = runtime();
        let view = ModWorldView::default();
        let shot = |vy| SpawnProjectile {
            proj_id: 12,
            x: 14.25,
            y: 33.5,
            vx: 10.0,
            vy,
            damage: 135,
        };
        assert!(rt.on_player_use_item(10_001, 1.0, 2.0, &view).is_empty());
        assert_eq!(
            rt.on_player_use_item(10_000, 14.25, 33.5, &view),
            [shot(-2.5), shot(2.5), PlaySound { sound_id: 1 }]
        );
    }

    #[test]
    fn only_the_two_bosses_trigger_extra_elixirs_at_the_kill_position() {
        let mut rt = runtime();
        let view = ModWorldView::default();
        assert!(rt.on_npc_killed(5, 1.0, 2.0, &view).is_empty());
        for id in [4, 50] {
            assert_eq!(
                rt.on_npc_killed(id, 120.5, 19.0, &view),
                [
                    SpawnItem {
                        item_id: 10_004,
                        stack: 2,
                        world_x: 120.5,
                        world_y: 19.0
                    },
                    chat(
                        STARLIGHT_MOD_ID,
                        "Starlight blessing dropped from boss!",
                        [255, 225, 110]
                    ),
                ]
            );
        }
    }

    #[test]
    fn starlight_command_gives_gear_and_buff() {
        assert_eq!(
            runtime().on_chat_command("starlight", "", &ModWorldView::default()),
            [
                GivePlayerItem {
                    item_id: 10_000,
                    stack: 1
                },
                GivePlayerItem {
                    item_id: 10_004,
                    stack: 5
                },
                AddBuff {
                    buff_id: 5,
                    ticks: 18_000
                },
                chat(
                    STARLIGHT_MOD_ID,
                    "Granted Starlight Greatsword + 5 Starlight Elixirs!",
                    [100, 255, 210]
                ),
            ]
        );
    }

    #[test]
    fn mods_command_reports_active_packages() {
        assert_eq!(
            runtime().on_chat_command("mods", "", &ModWorldView::default()),
            [chat(
                VEINMINER_MOD_ID,
                "Native Wasm Mod Engine: 2 active mods (starlight-arsenal, qol-veinminer)",
                [255, 235, 120]
            ),]
        );
    }

    #[test]
    fn command_matching_checks_length_and_interior_bytes_and_ignores_args() {
        let mut rt = runtime();
        let view = ModWorldView::default();
        for cmd in [
            "",
            "starligh",
            "starlights",
            "starLight",
            "s1234567t",
            "møs",
            "mads",
            "mods!",
        ] {
            assert!(rt.on_chat_command(cmd, "mods starlight", &view).is_empty());
        }
        assert_eq!(rt.on_chat_command("mods", "starlight", &view).len(), 1);
        assert_eq!(rt.on_chat_command("starlight", "mods", &view).len(), 4);
        assert!(rt.errors().is_empty());
    }

    fn clear(tx: i32, ty: i32) -> ModHostCommand {
        SetTile {
            tx,
            ty,
            tile_id: -1,
        }
    }

    #[test]
    fn copper_reads_four_live_neighbors_and_leaves_dirt_stone_and_diagonals() {
        let mut rt = runtime();
        let mut grid = [[7; 3]; 3];
        grid[1][0] = 0;
        grid[2][1] = 1;
        let reads = RefCell::new(Vec::new());
        let read = |x: i32, y: i32| {
            reads.borrow_mut().push((x, y));
            grid[(y - 9) as usize][(x - 9) as usize]
        };
        let view = ModWorldView {
            tile_reader: Some(&read),
            ..Default::default()
        };
        let commands = rt.on_tile_mined(7, 10, 10, &view);
        assert_eq!(*reads.borrow(), [(11, 10), (9, 10), (10, 11), (10, 9)]);
        assert_eq!(commands, [clear(11, 10), clear(10, 9)]);
        for command in commands {
            if let SetTile { tx, ty, tile_id } = command {
                grid[(ty - 9) as usize][(tx - 9) as usize] = tile_id;
            }
        }
        assert_eq!(grid, [[7, -1, 7], [0, 7, -1], [7, 1, 7]]);
    }

    #[test]
    fn veinminer_accepts_only_listed_ores_and_matches_every_direction() {
        let mut rt = runtime();
        let no_reads = ModWorldView {
            tile_reader: Some(&|_, _| panic!("non-ore should not query the world")),
            ..Default::default()
        };
        for id in [0, 1, 5, 10, 21, 57, 165, 170, 203, 205] {
            assert!(rt.on_tile_mined(id, 0, 0, &no_reads).is_empty());
        }
        for id in [6, 7, 8, 9, 22, 58, 166, 167, 168, 169, 204] {
            let view = ModWorldView {
                tile_reader: Some(&|_, _| i32::from(id)),
                ..Default::default()
            };
            assert_eq!(
                rt.on_tile_mined(id, 3, 9, &view),
                [clear(4, 9), clear(2, 9), clear(3, 10), clear(3, 8)]
            );
        }
        let edge = ModWorldView {
            tile_reader: Some(&|x, y| if x < 0 || y < 0 { -1 } else { 8 }),
            ..Default::default()
        };
        assert!(rt.on_tile_mined(7, 0, 0, &edge).is_empty());
        assert_eq!(rt.on_tile_mined(8, 0, 0, &edge), [clear(1, 0), clear(0, 1)]);
        assert!(rt.errors().is_empty());
    }
}
