//! Bidirectional `.plr` and `.wld` save bridge between `tr-format` and
//! `tr-sim`.
//!
//! Player conversion preserves template-only data (appearance, colors,
//! loadout, spawn table, and opaque trailing records) when writing a session
//! back into an existing player file. World conversion reuses the column
//! snapshot in [`WorldSnapshot`] so untouched run encodings remain intact.

use crate::world_bridge::WorldSnapshot;
use tr_core::{BuffId, IVec2, ItemId, PrefixId, Vec2};
use tr_format::player::{Buff, EquippedItem, InventoryItem, PlayerFile};
use tr_format::world::{Chest, Sign, World};
use tr_sim::catalog::GameCatalog;
use tr_sim::combat::{BuffSet, Vitals};
use tr_sim::events::MoonPhase;
use tr_sim::inventory::{
    ACCESSORY_SLOTS, ARMOR_SLOTS, DYE_SLOTS, ItemStack, PlayerInventory, TOTAL_INVENTORY_SLOTS,
};
use tr_sim::physics::PhysicsBody;
use tr_sim::session::{CHEST_SLOTS, ChestData, GameSession, SessionPlayer, SignData};
use tr_sim::tiles::TILE_SIZE_F32;

/// Build a default-sized player body positioned at `spawn`.
fn body_at_spawn(spawn: IVec2) -> PhysicsBody {
    let defaults = PhysicsBody::default();
    let position = Vec2::new(
        spawn.x as f32 * TILE_SIZE_F32 + (TILE_SIZE_F32 - defaults.width) * 0.5,
        (spawn.y as f32 + 1.0) * TILE_SIZE_F32 - defaults.height,
    );
    PhysicsBody {
        position,
        ..defaults
    }
}

/// Convert a raw `.plr` prefix byte into an optional modifier ID.
fn prefix_from_raw(raw: u8) -> Option<PrefixId> {
    if raw == 0 {
        None
    } else {
        PrefixId::new(raw).ok()
    }
}

/// Fallback maximum stack size when no item catalog is available.
fn default_max_stack(item_id: ItemId) -> u16 {
    match item_id.get() {
        71..=74 => 100,
        _ => 999,
    }
}

/// Convert raw item fields into a simulation stack.
fn stack_from_parts(item_id: i32, stack: i32, prefix: u8, favorited: bool) -> Option<ItemStack> {
    if item_id <= 0 || stack <= 0 {
        return None;
    }
    let id = ItemId::new(u16::try_from(item_id).ok()?).ok()?;
    let stack = u16::try_from(stack).unwrap_or(u16::MAX);
    Some(ItemStack {
        item_id: id,
        stack,
        max_stack: default_max_stack(id).max(stack),
        prefix: prefix_from_raw(prefix),
        favorited,
    })
}

/// Convert an equipment record into a single-item simulation stack.
fn equipped_to_stack(item: &EquippedItem) -> Option<ItemStack> {
    if item.item_id <= 0 {
        return None;
    }
    let id = ItemId::new(u16::try_from(item.item_id).ok()?).ok()?;
    Some(ItemStack {
        item_id: id,
        stack: 1,
        max_stack: 1,
        prefix: prefix_from_raw(item.prefix),
        favorited: item.favorite,
    })
}

/// Convert a `.plr` inventory slot into a simulation stack.
fn inventory_to_stack(item: &InventoryItem) -> Option<ItemStack> {
    stack_from_parts(item.item_id, item.stack, item.prefix, item.favorite)
}

/// Convert a simulation player into a session player for `spawn`.
pub fn player_to_session(file: &PlayerFile, spawn: IVec2) -> SessionPlayer {
    let mut inventory = PlayerInventory::new();
    for (index, item) in file
        .inventory
        .iter()
        .enumerate()
        .take(TOTAL_INVENTORY_SLOTS)
    {
        inventory.slots[index] = inventory_to_stack(item);
    }

    for (index, item) in file
        .active_loadout
        .worn
        .iter()
        .take(ARMOR_SLOTS)
        .enumerate()
    {
        inventory.armor[index] = equipped_to_stack(item);
    }
    for (index, item) in file
        .active_loadout
        .worn
        .iter()
        .skip(ARMOR_SLOTS)
        .take(ACCESSORY_SLOTS)
        .enumerate()
    {
        inventory.accessories[index] = equipped_to_stack(item);
    }
    for (index, item) in file
        .active_loadout
        .vanity
        .iter()
        .take(ARMOR_SLOTS)
        .enumerate()
    {
        inventory.vanity_armor[index] = equipped_to_stack(item);
    }
    for (index, item) in file
        .active_loadout
        .vanity
        .iter()
        .skip(ARMOR_SLOTS)
        .take(ACCESSORY_SLOTS)
        .enumerate()
    {
        inventory.vanity_accessories[index] = equipped_to_stack(item);
    }
    for (index, item) in file.active_loadout.dyes.iter().take(DYE_SLOTS).enumerate() {
        inventory.dye[index] = equipped_to_stack(item);
    }

    let mut buffs = BuffSet::new();
    for buff in &file.buffs {
        if buff.id <= 0 || buff.time <= 0 {
            continue;
        }
        let Ok(raw_id) = u16::try_from(buff.id) else {
            continue;
        };
        let Ok(id) = BuffId::new(raw_id) else {
            continue;
        };
        let remaining = u32::try_from(buff.time).unwrap_or(u32::MAX);
        if !buffs.add(id, remaining) {
            break;
        }
    }

    let mut vitals = Vitals::new(file.stats.max_life, file.stats.max_mana);
    vitals.life = file.stats.life;
    vitals.mana = file.stats.mana;

    SessionPlayer {
        body: body_at_spawn(spawn),
        inventory,
        vitals,
        buffs,
        spawn,
        alive: true,
        respawn_timer: 0,
    }
}

/// Write a session player's mutable state onto a cloned `.plr` template.
///
/// Appearance, colors, equipment/vanity loadouts, spawn points, metadata, and
/// `raw_tail` are retained from `template`.
pub fn session_to_player(player: &SessionPlayer, template: &PlayerFile) -> PlayerFile {
    let mut out = template.clone();
    out.stats.life = player.vitals.life;
    out.stats.max_life = player.vitals.max_life;
    out.stats.mana = player.vitals.mana;
    out.stats.max_mana = player.vitals.max_mana;

    for (slot, stack) in out.inventory.iter_mut().zip(player.inventory.slots.iter()) {
        *slot = match stack {
            Some(stack) if !stack.is_empty() => InventoryItem {
                item_id: i32::from(stack.item_id.get()),
                stack: i32::from(stack.stack),
                prefix: stack.prefix.map_or(0, PrefixId::get),
                favorite: stack.favorited,
            },
            _ => InventoryItem::default(),
        };
    }

    for buff in &mut out.buffs {
        *buff = Buff::default();
    }
    for (slot, active) in out.buffs.iter_mut().zip(player.buffs.iter()) {
        *slot = Buff {
            id: i32::from(active.id.get()),
            time: i32::try_from(active.remaining_ticks).unwrap_or(i32::MAX),
        };
    }
    out
}

/// Convert a saved `.wld` chest record into a simulation chest.
fn chest_from_format(chest: &Chest) -> ChestData {
    let mut items = vec![None; CHEST_SLOTS];
    for (slot, source) in items.iter_mut().zip(chest.slots.iter()) {
        if source.stack > 0 {
            *slot = stack_from_parts(
                source.item_id,
                i32::from(source.stack),
                source.prefix,
                false,
            );
        }
    }
    ChestData {
        position: IVec2::new(chest.x, chest.y),
        name: chest.name.clone(),
        items,
    }
}

/// Convert a saved `.wld` sign record into a simulation sign.
fn sign_from_format(sign: &Sign) -> SignData {
    SignData::new(IVec2::new(sign.x, sign.y), sign.text.clone())
}

/// Build a live [`GameSession`] from a decoded `.wld` world.
///
/// Tiles are expanded through [`WorldSnapshot::from_world`]. Spawn, layer
/// boundaries, clock state, chests, signs, and an optional catalog are copied
/// into the session.
pub fn world_to_session(
    world: &World,
    catalog: Option<GameCatalog>,
) -> Result<GameSession, String> {
    let snapshot = WorldSnapshot::from_world(world).map_err(|e| e.to_string())?;
    let header = &snapshot.header;
    let height = header.height;
    let spawn = IVec2::new(header.spawn[0], header.spawn[1]);
    let surface_y = (header.surface as i32).clamp(0, height);
    let rock_y = (header.rock_layer as i32).clamp(0, height);
    let underworld_y = ((i64::from(height) * 82) / 100) as i32;
    let underworld_y = underworld_y.clamp(rock_y, height);

    let mut session =
        GameSession::from_tiles(snapshot.tiles, spawn, surface_y, rock_y, underworld_y);
    session.events.day_time = header.daytime;
    session.events.time = header.time;
    session.events.blood_moon = header.blood_moon;
    session.events.solar_eclipse = header.eclipse;
    session.events.moon_phase = u8::try_from(header.moon_phase)
        .ok()
        .and_then(MoonPhase::from_index)
        .unwrap_or_default();
    session.chests = world.chests.iter().map(chest_from_format).collect();
    session.signs = world.signs.iter().map(sign_from_format).collect();
    if let Some(catalog) = catalog {
        session.set_catalog(catalog);
    }
    Ok(session)
}

/// Write session tiles and world clock state back into a saved world.
///
/// Uses [`WorldSnapshot::write_back`] so edited cells split runs without
/// merging across original boundaries, preserving untouched encoding hints.
pub fn apply_session_to_world(session: &GameSession, world: &mut World) -> Result<(), String> {
    let mut header = world.header.clone();
    header.daytime = session.events.day_time;
    header.time = session.events.time;
    header.blood_moon = session.events.blood_moon;
    header.eclipse = session.events.solar_eclipse;
    header.moon_phase = i32::from(session.events.moon_phase.index());
    let snapshot = WorldSnapshot {
        header,
        tiles: session.world.clone(),
    };
    snapshot.write_back(world).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{TILE_COUNT, TileId, WallId};
    use tr_format::player::{Buff, EquippedItem, InventoryItem, PlayerFile, SpawnPoint, Stats};
    use tr_format::world::{
        Chest, ChestSlot, Footer, Liquid, SECTIONS, Sign, TileIds, TileRun, WorldHeader,
    };
    use tr_sim::combat::BuffSet;
    use tr_sim::events::MoonPhase;
    use tr_sim::inventory::ItemStack;
    use tr_sim::tiles::{LiquidKind, Slope, coating};

    fn sample_player() -> PlayerFile {
        let mut player = PlayerFile {
            name: "Alex".into(),
            difficulty: 1,
            play_time_ticks: 123_456,
            raw_tail: vec![0x10, 0x20, 0x30, 0x40, 0x55],
            ..PlayerFile::default()
        };
        player.appearance.hair_style = 7;
        player.appearance.hair_dye = 3;
        player.appearance.team = 2;
        player.appearance.hidden_accessories = 0x1234;
        player.appearance.hidden_equipment = 0x5A;
        player.appearance.skin_variant = 4;
        player.stats = Stats {
            life: 90,
            max_life: 100,
            mana: 40,
            max_mana: 60,
            demon_heart: true,
            biome_torches: true,
            ..Stats::default()
        };
        player.colors.hair = [1, 2, 3];
        player.colors.skin = [4, 5, 6];
        player.colors.eyes = [7, 8, 9];
        player.colors.shirt = [10, 11, 12];
        player.colors.undershirt = [13, 14, 15];
        player.colors.pants = [16, 17, 18];
        player.colors.shoes = [19, 20, 21];
        player.active_loadout.worn[0] = EquippedItem {
            item_id: 5,
            prefix: 0,
            favorite: true,
        };
        player.active_loadout.worn[3] = EquippedItem {
            item_id: 11,
            prefix: 2,
            favorite: false,
        };
        player.active_loadout.vanity[1] = EquippedItem {
            item_id: 12,
            prefix: 0,
            favorite: false,
        };
        player.active_loadout.dyes[0] = EquippedItem {
            item_id: 13,
            prefix: 0,
            favorite: true,
        };
        player.inventory[0] = InventoryItem {
            item_id: 8,
            stack: 25,
            prefix: 0,
            favorite: true,
        };
        player.inventory[1] = InventoryItem {
            item_id: 3507,
            stack: 1,
            prefix: 1,
            favorite: false,
        };
        player.inventory[50] = InventoryItem {
            item_id: 71,
            stack: 99,
            prefix: 0,
            favorite: false,
        };
        player.inventory[54] = InventoryItem {
            item_id: 40,
            stack: 50,
            prefix: 0,
            favorite: false,
        };
        player.buffs[0] = Buff { id: 1, time: 600 };
        player.buffs[1] = Buff { id: 5, time: 1200 };
        player.spawn_points.push(SpawnPoint {
            x: 10,
            y: 20,
            world_id: 7,
            world_name: "World".into(),
        });
        player
    }

    fn synthetic_world() -> World {
        let mut important = [false; TILE_COUNT];
        important[4] = true;

        let original_run = TileRun {
            ids: TileIds {
                tile: Some(TileId::new(4).unwrap()),
                wall: Some(WallId::new(1).unwrap()),
            },
            frame: Some([18, 36]),
            liquid: Some((Liquid::Water, 128)),
            wires: [true, false, true, false],
            shape: 2,
            actuator: true,
            invisible_tile: true,
            fullbright_tile: true,
            tile_paint: Some(7),
            wall_paint: Some(9),
            ..TileRun::default()
        };
        let column = |x: usize| -> Vec<TileRun> {
            if x == 2 {
                vec![
                    TileRun {
                        repeats: 2,
                        ..TileRun::default()
                    },
                    original_run,
                    TileRun {
                        repeats: 3,
                        ..TileRun::default()
                    },
                ]
            } else {
                vec![TileRun {
                    repeats: 7,
                    ..TileRun::default()
                }]
            }
        };
        let header = WorldHeader {
            name: "Synthetic".into(),
            id: 42,
            width: 8,
            height: 8,
            spawn: [2, 3],
            surface: 3.0,
            rock_layer: 5.0,
            daytime: true,
            time: 1234.5,
            moon_phase: 5,
            blood_moon: false,
            eclipse: false,
            ..WorldHeader::default()
        };
        World {
            metadata: Default::default(),
            offsets: [0; SECTIONS.len()],
            frame_important: important,
            frame_padding: 0,
            header: header.clone(),
            columns: (0..8).map(column).collect(),
            chests: vec![Chest {
                x: 4,
                y: 5,
                name: "Loot".into(),
                slots: vec![
                    ChestSlot {
                        stack: 3,
                        item_id: 8,
                        prefix: 0,
                    },
                    ChestSlot::default(),
                ],
            }],
            signs: vec![Sign {
                text: "Hello".into(),
                x: 1,
                y: 2,
            }],
            npcs: Default::default(),
            entities: vec![],
            plates: vec![],
            rooms: vec![],
            bestiary: Default::default(),
            powers: vec![],
            footer: Footer {
                valid: true,
                name: header.name,
                id: header.id,
            },
        }
    }

    #[test]
    fn player_round_trip_preserves_template_and_persists_mutations() {
        let template = sample_player();
        let encrypted = template.encode().unwrap();
        assert_eq!(
            encrypted,
            tr_format::player::encrypt(&template.encode_plaintext().unwrap())
        );
        let decoded = PlayerFile::decode(&encrypted).unwrap();
        assert_eq!(decoded, template);

        let spawn = IVec2::new(10, 20);
        let mut session = player_to_session(&decoded, spawn);
        assert_eq!(session.spawn, spawn);
        assert_eq!(session.vitals.life, 90);
        assert_eq!(session.vitals.max_life, 100);
        assert_eq!(session.vitals.mana, 40);
        assert_eq!(session.vitals.max_mana, 60);

        let slot0 = session.inventory.slots[0].unwrap();
        assert_eq!(slot0.item_id.get(), 8);
        assert_eq!(slot0.stack, 25);
        assert!(slot0.favorited);
        assert_eq!(
            session.inventory.slots[1].unwrap().prefix,
            Some(PrefixId::new(1).unwrap())
        );
        assert_eq!(session.inventory.slots[50].unwrap().item_id.get(), 71);
        assert_eq!(session.inventory.slots[54].unwrap().item_id.get(), 40);
        assert_eq!(session.inventory.armor[0].unwrap().item_id.get(), 5);
        assert!(session.inventory.armor[0].unwrap().favorited);
        assert_eq!(session.inventory.accessories[0].unwrap().item_id.get(), 11);
        assert_eq!(
            session.inventory.accessories[0].unwrap().prefix,
            Some(PrefixId::new(2).unwrap())
        );
        assert_eq!(session.inventory.vanity_armor[1].unwrap().item_id.get(), 12);
        assert_eq!(session.inventory.dye[0].unwrap().item_id.get(), 13);
        assert_eq!(
            session.buffs.remaining_ticks(BuffId::new(1).unwrap()),
            Some(600)
        );
        assert_eq!(
            session.buffs.remaining_ticks(BuffId::new(5).unwrap()),
            Some(1200)
        );

        // Mutate vitals, inventory, and buffs.
        session.vitals.life = 120;
        session.vitals.max_life = 150;
        session.vitals.mana = 70;
        session.vitals.max_mana = 90;
        session.inventory.slots[0] = Some(ItemStack {
            item_id: ItemId::new(300).unwrap(),
            stack: 777,
            max_stack: 999,
            prefix: Some(PrefixId::new(7).unwrap()),
            favorited: false,
        });
        session.inventory.slots[1] = None;
        session.inventory.slots[50] = Some(ItemStack::new(ItemId::new(72).unwrap(), 42, 100));
        session.buffs = BuffSet::new();
        assert!(session.buffs.add(BuffId::new(9).unwrap(), 1800));
        assert!(session.buffs.add(BuffId::new(3).unwrap(), 240));

        let updated = session_to_player(&session, &decoded);
        assert_eq!(updated.name, decoded.name);
        assert_eq!(updated.difficulty, decoded.difficulty);
        assert_eq!(updated.play_time_ticks, decoded.play_time_ticks);
        assert_eq!(updated.metadata, decoded.metadata);
        assert_eq!(updated.appearance, decoded.appearance);
        assert_eq!(updated.colors, decoded.colors);
        assert_eq!(updated.active_loadout, decoded.active_loadout);
        assert_eq!(updated.spawn_points, decoded.spawn_points);
        assert_eq!(updated.raw_tail, decoded.raw_tail);

        assert_eq!(updated.stats.life, 120);
        assert_eq!(updated.stats.max_life, 150);
        assert_eq!(updated.stats.mana, 70);
        assert_eq!(updated.stats.max_mana, 90);
        assert!(updated.stats.demon_heart);
        assert_eq!(updated.inventory[0].item_id, 300);
        assert_eq!(updated.inventory[0].stack, 777);
        assert_eq!(updated.inventory[0].prefix, 7);
        assert!(!updated.inventory[0].favorite);
        assert_eq!(updated.inventory[1], InventoryItem::default());
        assert_eq!(updated.inventory[50].item_id, 72);
        assert_eq!(updated.inventory[50].stack, 42);
        assert_eq!(updated.buffs[0], Buff { id: 9, time: 1800 });
        assert_eq!(updated.buffs[1], Buff { id: 3, time: 240 });
        assert_eq!(updated.buffs[2], Buff::default());

        // Encode through the public ciphertext codec and decode both ways.
        let bytes = updated.encode().unwrap();
        let plain = tr_format::player::decrypt(&bytes).unwrap();
        let from_plain = PlayerFile::decode_plaintext(&plain).unwrap();
        let round = PlayerFile::decode(&bytes).unwrap();
        assert_eq!(from_plain, round);
        assert_eq!(round, updated);

        let reimported = player_to_session(&round, spawn);
        assert_eq!(reimported.vitals.life, 120);
        assert_eq!(reimported.vitals.max_life, 150);
        assert_eq!(reimported.vitals.mana, 70);
        assert_eq!(reimported.vitals.max_mana, 90);
        assert_eq!(reimported.inventory.slots[0].unwrap().stack, 777);
        assert_eq!(
            reimported.buffs.remaining_ticks(BuffId::new(9).unwrap()),
            Some(1800)
        );
    }

    #[test]
    fn world_round_trip_applies_tile_and_clock_edits() {
        let original = synthetic_world();
        let original_bytes = original.encode().unwrap();
        let mut world = World::decode(&original_bytes).unwrap();

        let mut session = world_to_session(&world, Some(GameCatalog::starter_vanilla())).unwrap();
        assert!(session.catalog().is_some());
        assert_eq!(session.player.spawn, IVec2::new(2, 3));
        assert_eq!(session.surface_y, 3);
        assert_eq!(session.rock_y, 5);
        assert_eq!(session.underworld_y, 6);
        assert!(session.events.day_time);
        assert_eq!(session.events.time, 1234.5);
        assert_eq!(session.events.moon_phase, MoonPhase::WaxingCrescent);
        assert!(!session.events.blood_moon);
        assert!(!session.events.solar_eclipse);

        assert_eq!(session.chests.len(), 1);
        assert_eq!(session.chests[0].position, IVec2::new(4, 5));
        assert_eq!(session.chests[0].name, "Loot");
        assert_eq!(session.chests[0].items[0].unwrap().item_id.get(), 8);
        assert_eq!(session.chests[0].items[0].unwrap().stack, 3);
        assert_eq!(session.signs.len(), 1);
        assert_eq!(session.signs[0].position, IVec2::new(1, 2));
        assert_eq!(session.signs[0].text, "Hello");

        let mined = IVec2::new(2, 3);
        let initial = *session.world.get(mined).unwrap();
        assert_eq!(initial.active, Some(TileId::new(4).unwrap()));
        assert_eq!(initial.frame_x, 18);
        assert_eq!(initial.frame_y, 36);
        assert_eq!(initial.liquid_kind, LiquidKind::Water);
        assert_eq!(initial.liquid_amount, 128);
        assert_eq!(initial.slope, Slope::BottomLeft);
        assert_eq!(initial.wires, [true, false, true, false]);
        assert!(initial.actuator);
        assert!(initial.has_coating(coating::ILLUMINANT));
        assert!(initial.has_coating(coating::INVISIBLE));

        // Mine the original tile and clear its attached state.
        assert!(session.world.clear_tile(mined));
        assert!(session.world.set_wall(mined, None));
        assert!(session.world.set_liquid(mined, LiquidKind::None, 0));

        // Place a new frame-important tile with every persisted attribute.
        let placed = IVec2::new(1, 1);
        let tile = TileId::new(4).unwrap();
        let wall = WallId::new(2).unwrap();
        assert!(session.world.set_tile(placed, tile));
        assert!(session.world.set_wall(placed, Some(wall)));
        assert!(session.world.set_frame(placed, 36, 54));
        assert!(session.world.set_liquid(placed, LiquidKind::Lava, 77));
        assert!(session.world.set_slope(placed, Slope::HalfBrick));
        {
            let cell = session.world.get_mut(placed).unwrap();
            assert!(cell.set_wire(1, true));
            cell.actuator = true;
            cell.actuated = true;
            cell.tile_paint = 5;
            cell.wall_paint = 6;
            cell.coatings = coating::ILLUMINANT | coating::INVISIBLE;
        }

        // Advance the clock and set every persisted event field explicitly.
        let before = session.events.time;
        let _ = session.events.tick(60.0, 7);
        assert!(session.events.time > before);
        session.events.day_time = false;
        session.events.blood_moon = true;
        session.events.solar_eclipse = true;
        session.events.moon_phase = MoonPhase::ThirdQuarter;
        let expected_time = session.events.time;

        apply_session_to_world(&session, &mut world).unwrap();
        let edited_bytes = world.encode().unwrap();
        let decoded = World::decode(&edited_bytes).unwrap();
        assert_eq!(decoded.encode().unwrap(), edited_bytes);
        assert_eq!(decoded.header.name, "Synthetic");
        assert_eq!(decoded.header.id, 42);
        assert_eq!(decoded.header.spawn, [2, 3]);
        assert_eq!(decoded.footer.name, "Synthetic");
        assert!(!decoded.header.daytime);
        assert_eq!(decoded.header.time, expected_time);
        assert!(decoded.header.blood_moon);
        assert!(decoded.header.eclipse);
        assert_eq!(decoded.header.moon_phase, 2);

        // Untouched entities remain present.
        assert_eq!(decoded.chests.len(), 1);
        assert_eq!(decoded.chests[0].name, "Loot");
        assert_eq!(decoded.signs.len(), 1);
        assert_eq!(decoded.signs[0].text, "Hello");

        let snapshot = WorldSnapshot::from_world(&decoded).unwrap();
        let mined_cell = snapshot.tiles.get(mined).unwrap();
        assert_eq!(mined_cell.active, None);
        assert_eq!(mined_cell.wall, None);
        assert_eq!(mined_cell.liquid_kind, LiquidKind::None);

        let placed_cell = snapshot.tiles.get(placed).unwrap();
        assert_eq!(placed_cell.active, Some(tile));
        assert_eq!(placed_cell.wall, Some(wall));
        assert_eq!((placed_cell.frame_x, placed_cell.frame_y), (36, 54));
        assert_eq!(placed_cell.liquid_kind, LiquidKind::Lava);
        assert_eq!(placed_cell.liquid_amount, 77);
        assert_eq!(placed_cell.slope, Slope::HalfBrick);
        assert_eq!(placed_cell.wires, [false, true, false, false]);
        assert!(placed_cell.actuator);
        assert!(placed_cell.actuated);
        assert_eq!(placed_cell.tile_paint, 5);
        assert_eq!(placed_cell.wall_paint, 6);
        assert!(placed_cell.has_coating(coating::ILLUMINANT));
        assert!(placed_cell.has_coating(coating::INVISIBLE));
    }

    #[test]
    fn world_to_session_rejects_malformed_columns() {
        let mut world = synthetic_world();
        world.columns[0][0].repeats = 6;
        assert!(world_to_session(&world, None).is_err());
    }
}
