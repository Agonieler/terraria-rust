//! Opt-in release 329 comparisons. Replay tests exercise the Rust simulation.
//! Live comparisons use the supplied save as the independent reference.

use crate::sim::{checked_catalog, checked_recipes, compare_sessions, invalid, verify_physics};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use tr_core::{
    CUR_RELEASE, IVec2, ItemId, NpcId, ProjId, Rect, TILE_COUNT, TileId, VERSION, Vec2, WallId,
};
use tr_format::world::{Liquid, TileRun, World};
use tr_protocol::frame::{decode_frame, encode_frame};
use tr_protocol::packet::{
    BinaryReader, CONNECT_VERSION, PacketError, PacketMessage as Message, TileSection,
};
use tr_sim::catalog::GameCatalog;
use tr_sim::inventory::ItemStack;
use tr_sim::npc::{Npc, vanilla_template};
use tr_sim::physics::MoveInput;
use tr_sim::recipes::VanillaRecipeBook;
use tr_sim::session::{GameSession, SessionInput};
use tr_sim::spawner::scan_biomes;
use tr_sim::tiles::{LiquidKind, Slope, TileCell, TileGrid, WorldTiles, coating};

fn identity(world: &World) -> String {
    let h = &world.header;
    format!(
        "Terraria {VERSION} release {CUR_RELEASE} | {:?} id={} seed={:?} spawn={:?}",
        h.name, h.id, h.seed, h.spawn
    )
}

fn spawn(world: &World) -> io::Result<IVec2> {
    let h = &world.header;
    let [x, y] = h.spawn;
    if !(0..h.width).contains(&x) || !(0..h.height).contains(&y) {
        return Err(invalid("world spawn outside map"));
    }
    Ok(IVec2::new(x, y))
}

// Expand only intersecting column runs, transposed into network (row-major)
// order. Run lengths and encoding hints carry no per-cell state.
fn window(world: &World, rect: Rect) -> io::Result<Vec<TileRun>> {
    let h = &world.header;
    if rect.x < 0
        || rect.y < 0
        || rect.width == 0
        || rect.height == 0
        || rect.right() > i64::from(h.width)
        || rect.bottom() > i64::from(h.height)
        || rect.width > 240
        || rect.height > 160
    {
        return Err(invalid(format!("invalid tile window {rect:?}")));
    }
    let mut cells = vec![TileRun::default(); (rect.width * rect.height) as usize];
    let bottom = rect.bottom() as i32;
    for x in rect.x..rect.right() as i32 {
        let column = world
            .columns
            .get(x as usize)
            .ok_or_else(|| invalid("missing world column"))?;
        let mut top = 0;
        for run in column {
            let end = top + i32::from(run.repeats) + 1;
            for y in top.max(rect.y)..end.min(bottom) {
                let index = (y - rect.y) as usize * rect.width as usize + (x - rect.x) as usize;
                cells[index] = TileRun {
                    repeats: 0,
                    encoding: [0; 4],
                    ..*run
                };
            }
            top = end;
            if top >= bottom {
                break;
            }
        }
        if top < bottom {
            return Err(invalid(format!("short world column {x}")));
        }
    }
    Ok(cells)
}

fn sim_cell(tile: TileRun) -> TileCell {
    let [frame_x, frame_y] = tile.frame.unwrap_or(if tile.ids.tile.is_some() {
        [-1; 2]
    } else {
        [0; 2]
    });
    let (liquid_kind, liquid_amount) = match tile.liquid {
        None => (LiquidKind::None, 0),
        Some((Liquid::Water, n)) => (LiquidKind::Water, n),
        Some((Liquid::Lava, n)) => (LiquidKind::Lava, n),
        Some((Liquid::Honey, n)) => (LiquidKind::Honey, n),
        Some((Liquid::Shimmer, n)) => (LiquidKind::Shimmer, n),
    };
    TileCell {
        active: tile.ids.tile,
        wall: tile.ids.wall,
        frame_x,
        frame_y,
        liquid_kind,
        liquid_amount,
        slope: match tile.shape {
            1 => Slope::HalfBrick,
            2 => Slope::BottomLeft,
            3 => Slope::BottomRight,
            4 => Slope::TopLeft,
            5 => Slope::TopRight,
            _ => Slope::Full,
        },
        actuator: tile.actuator,
        actuated: tile.inactive,
        wires: tile.wires,
        tile_paint: tile.tile_paint.unwrap_or_default(),
        wall_paint: tile.wall_paint.unwrap_or_default(),
        coatings: (u8::from(tile.fullbright_tile) * coating::ILLUMINANT)
            | (u8::from(tile.invisible_tile) * coating::INVISIBLE)
            | (u8::from(tile.fullbright_wall) << 4)
            | (u8::from(tile.invisible_wall) << 5),
    }
}

fn item(id: u16) -> ItemId {
    ItemId::new(id).expect("release 329 item constant")
}

fn setup(
    world: &World,
    rect: Rect,
    catalog: GameCatalog,
    book: &VanillaRecipeBook,
) -> io::Result<GameSession> {
    let mut tiles = WorldTiles::new(rect.width as usize, rect.height as usize);
    for (i, tile) in window(world, rect)?.into_iter().enumerate() {
        let pos = IVec2::new((i % tiles.width()) as i32, (i / tiles.width()) as i32);
        *tiles.get_mut(pos).unwrap() = sim_cell(tile);
    }
    tiles.clear_dirty();
    let h = &world.header;
    // The save identifies the ground row. GameSession takes the last air row.
    let start = IVec2::new(h.spawn[0] - rect.x, h.spawn[1] - rect.y - 1);
    if !tiles.in_bounds(start) {
        return Err(invalid("no room above spawn"));
    }
    let mut session = GameSession::from_tiles(
        tiles,
        start,
        (h.surface - rect.y as f64) as i32,
        (h.rock_layer - rect.y as f64) as i32,
        h.height - 200 - rect.y,
    )
    .with_catalog(catalog);
    session.load_vanilla_recipe_book(book);
    if session.recipes.len() != book.recipes().len() {
        return Err(invalid("recipe registry incomplete"));
    }
    // Give one test block and the exact ingredients. Remove starter torches
    // so placement can only spend the result of the loaded recipe.
    let inventory = &mut session.player.inventory;
    inventory.consume_item(item(8), inventory.count_item(item(8)));
    for id in [2, 23, 9] {
        let def = session
            .catalog
            .as_ref()
            .unwrap()
            .item(item(id))
            .ok_or_else(|| invalid(format!("missing item {id}")))?;
        if inventory
            .pickup_item(ItemStack::new(def.id, 1, def.max_stack))
            .is_some()
        {
            return Err(invalid("could not seed inventory"));
        }
    }
    Ok(session)
}

fn replay(world: &World, catalog: GameCatalog, book: &VanillaRecipeBook) -> io::Result<String> {
    let apex = verify_physics()?;
    let center = spawn(world)?;
    let h = &world.header;
    let (width, height) = (240.min(h.width), 160.min(h.height));
    let rect = Rect::new(
        (center.x - width / 2).clamp(0, h.width - width),
        (center.y - height / 2).clamp(0, h.height - height),
        width as u32,
        height as u32,
    );
    let mut a = setup(world, rect, catalog.clone(), book)?;
    let mut b = setup(world, rect, catalog, book)?;
    compare_sessions(&a, &b, 0)?;
    let start = a.player.spawn;
    let initial = a.player.body.position;
    let target = [-2, 2, -1, 1]
        .into_iter()
        .flat_map(|dx| (0..=2).map(move |dy| IVec2::new(start.x + dx, start.y - dy)))
        .find(|&p| {
            a.world
                .get(p)
                .is_some_and(|c| c.active.is_none() && c.liquid_amount == 0)
        })
        .ok_or_else(|| invalid("no dry placement cell near spawn"))?;
    let torch = TileId::new(4).unwrap();
    let slime = vanilla_template(NpcId::new(1).unwrap());
    // Use the session's explicit projectile position mode. Put the hitbox
    // inside an empty cell so a branch above spawn cannot intercept the hit.
    let shot_tile = (4..=10)
        .map(|dy| IVec2::new(start.x, start.y - dy))
        .find(|&pos| a.world.get(pos).is_some_and(|cell| cell.active.is_none()))
        .ok_or_else(|| invalid("no clear projectile position above spawn"))?;
    let shot = Vec2::new(
        shot_tile.x as f32 * 16.0 + 4.0,
        shot_tile.y as f32 * 16.0 + 4.0,
    );
    let mut pickup = None;
    for tick in 1..=180 {
        let mut input = SessionInput::default();
        match tick {
            1 => input.place_tile = Some((target, TileId::MIN)),
            2 => input.mine_tile = Some(target),
            40 => input.craft_recipe = Some(0),
            41 => input.place_tile = Some((target, torch)),
            50 => {
                for session in [&mut a, &mut b] {
                    let npc = Npc::new(
                        slime,
                        Vec2::new(
                            shot.x + 4. - slime.width / 2.,
                            shot.y + 4. - slime.height / 2.,
                        ),
                    );
                    if session.npcs.spawn(npc) != Some(0) {
                        return Err(invalid("Blue Slime spawn failed"));
                    }
                }
                input.use_projectile = Some((ProjId::new(1).unwrap(), shot, 10));
            }
            60..=115 => {
                input.move_input = MoveInput {
                    move_x: 1.,
                    jump_pressed: tick == 66,
                    jump: (66..=81).contains(&tick),
                    ..Default::default()
                };
            }
            _ => {}
        }
        let summary = a.step(input);
        let second = b.step(input);
        if summary != second || summary.tick != tick {
            return Err(invalid(format!(
                "tick {tick}: summaries A={summary:?} B={second:?}"
            )));
        }
        compare_sessions(&a, &b, tick)?;
        let count = |id| a.player.inventory.count_item(item(id));
        let tile = a.world.tile_at(target);
        let drops = &a.dropped_items;
        if tick > 2 && pickup.is_none() && drops.active_count() == 0 && count(2) == 1 {
            pickup = Some(tick);
        }
        let failure = match tick {
            1 if summary.tiles_placed != 1 || tile != Some(TileId::MIN) || count(2) != 0 => {
                Some("Dirt Block placement")
            }
            2 if summary.tiles_mined != 1
                || tile.is_some()
                || count(2) != 0
                || !drops
                    .items
                    .iter()
                    .any(|d| d.active && d.stack.item_id == item(2) && d.stack.stack == 1) =>
            {
                Some("mining and Dirt Block drop")
            }
            40 if pickup.is_none() => Some("Dirt Block pickup"),
            40 if summary.crafted != Some((item(8), 3))
                || count(8) != 3
                || count(9) != 0
                || count(23) != 0 =>
            {
                Some("recipe 0, Gel + Wood -> 3 Torches")
            }
            41 if summary.tiles_placed != 1 || tile != Some(torch) || count(8) != 2 => {
                Some("Torch placement")
            }
            50 if !a.npcs.get(0).is_some_and(|n| {
                n.active && n.npc_id == slime.id && n.life == 15 && n.max_life == 25
            }) =>
            {
                Some("Blue Slime projectile hit")
            }
            65 if a.player.body.position.x <= initial.x => Some("walk right"),
            66 if a.player.body.velocity.y != -5.01 => Some("grounded jump"),
            _ => None,
        };
        if let Some(reason) = failure {
            return Err(invalid(format!(
                "tick {tick}: {reason} failed at local spawn {start:?}"
            )));
        }
    }
    let pickup = pickup.ok_or_else(|| invalid("missing dirt pickup"))?;
    let biome = scan_biomes(&a.world, start);
    if biome != scan_biomes(&b.world, start) {
        return Err(invalid("biome scans differ"));
    }
    Ok(format!(
        "{}\nWindow {width}x{height} at ({},{}) | items={} recipes={}\n\
        PASS 180/180 ticks | 100% bit-identical player, inventory, drops, tiles and clock (two Rust runs)\n\
        Dry physics | gravity=0.4 cap=10 jump=-5.01 held apex={apex:.5}px at tick 28\n\
        Dirt placed t=1 mined t=2 pickup t={} | recipe 0 Gel + Wood -> 3 Torches, 1 placed | Blue Slime 25 -> 15 HP\n\
        Walk t=60..115 jump t=66..81 | window biome={:?} water={}\n",
        identity(world),
        rect.x,
        rect.y,
        a.catalog().unwrap().items.len(),
        a.recipes.len(),
        pickup,
        biome.zone,
        biome.water
    ))
}

/// Verify complete release data before replaying the same script twice.
pub fn verify_session(world: &World, catalog: &[u8], recipes: &[u8]) -> io::Result<String> {
    let (catalog, _) = checked_catalog(catalog)?;
    let (book, _) = checked_recipes(recipes)?;
    replay(world, catalog, &book)
}

// Small deterministic arena for the checks that must also run without a save.
fn arena() -> GameSession {
    let mut world = WorldTiles::new(128, 64);
    for x in 0..128 {
        world.set_tile(IVec2::new(x, 24), TileId::MIN);
    }
    GameSession::from_tiles(world, IVec2::new(32, 23), 24, 40, 56)
}

fn check_bosses() -> io::Result<String> {
    use tr_sim::bosses::{BossKind, DifficultyMode, ExtraBossKind};

    // These are session bar expectations. Multipart bars round each part
    // before summing. A bar can exclude limbs, clones and shields.
    let baseline = arena();
    let mut bars = 0;
    for (difficulty, factor) in [
        (DifficultyMode::Classic, 1.0),
        (DifficultyMode::Expert, 1.5),
        (DifficultyMode::Master, 1.9125),
    ] {
        let hp = |base: i32| (base as f32 * factor).round() as i32;
        let mut check = |session: &GameSession, spawned: bool, name: &str, expected: i32| {
            let snapshots = session.active_boss_bars();
            if !spawned
                || !matches!(snapshots.as_slice(), [bar]
                if bar.name == name && bar.life == expected && bar.max_life == expected)
            {
                return Err(invalid(format!(
                    "{difficulty:?} {name} expected {expected} HP, spawned={spawned} bars={snapshots:?}"
                )));
            }
            bars += 1;
            Ok(())
        };
        for kind in BossKind::ALL {
            let mut session = baseline.clone();
            session.difficulty = difficulty;
            let expected = match kind {
                BossKind::KingSlime => hp(2000),
                BossKind::EyeOfCthulhu => hp(2800),
                BossKind::EaterOfWorlds => hp(150) + 6 * hp(130) + hp(110),
                BossKind::BrainOfCthulhu => hp(1000) + 20 * hp(100),
                BossKind::QueenBee => hp(3400),
                BossKind::Skeletron => hp(4400),
                BossKind::WallOfFlesh => hp(8000),
                BossKind::TheTwins => 2 * hp(20000),
                BossKind::TheDestroyer => hp(12000),
                BossKind::SkeletronPrime => hp(28000),
                BossKind::Plantera => hp(30000),
                BossKind::Golem | BossKind::LunaticCultist => hp(16000),
                BossKind::CelestialPillars => hp(10000),
                BossKind::MoonLord => hp(45000) + 3 * hp(15000),
            };
            let spawned = session.spawn_boss(kind);
            check(&session, spawned, kind.name(), expected)?;
        }
        for kind in ExtraBossKind::ALL {
            let mut session = baseline.clone();
            session.difficulty = difficulty;
            let base = match kind {
                ExtraBossKind::QueenSlime => 18000,
                ExtraBossKind::DukeFishron => 60000,
                ExtraBossKind::EmpressOfLight => 70000,
                ExtraBossKind::Deerclops => 7000,
            };
            let spawned = session.spawn_extra_boss(kind);
            check(&session, spawned, kind.name(), hp(base))?;
        }
    }
    if bars != 57 {
        return Err(invalid(format!("expected 57 boss bars, got {bars}")));
    }
    Ok(format!(
        "bosses=19 core=15 extra=4 classic=1 expert=1.5 master=1.9125 active_boss_bars={bars}"
    ))
}

fn check_invasions() -> io::Result<String> {
    use tr_sim::invasions::{
        LunarEventState, MoonEventKind, MoonEventState, NPC_GOBLIN_PEON, NPC_SCARECROW,
        NPC_ZOMBIE_ELF, PillarKind, StandardInvasion, StandardInvasionKind,
    };
    use tr_sim::session::EventBarSnapshot;

    let mut session = arena();
    let check = |s: &GameSession, name, wave, points, progress| {
        let expected = EventBarSnapshot {
            name,
            wave,
            points,
            progress,
        };
        let actual = s.active_event_bar();
        if actual != Some(expected) {
            return Err(invalid(format!("expected {expected:?}, got {actual:?}")));
        }
        Ok(())
    };
    let mut army = StandardInvasion::new(StandardInvasionKind::GoblinArmy, 1);
    army.register_kill(NPC_GOBLIN_PEON, 30);
    session.invasions.standard = Some(army);
    check(&session, "Goblin Army", 0, 30, 0.25)?;
    let army = session.invasions.standard.as_mut().unwrap();
    if !army.register_kill(NPC_GOBLIN_PEON, 90) || session.active_event_bar().is_some() {
        return Err(invalid("Goblin Army did not end at 120 points"));
    }
    for (kind, name, enemy) in [
        (MoonEventKind::PumpkinMoon, "Pumpkin Moon", NPC_SCARECROW),
        (MoonEventKind::FrostMoon, "Frost Moon", NPC_ZOMBIE_ELF),
    ] {
        let mut moon = MoonEventState::new(kind);
        moon.register_kill(enemy, 60);
        session.invasions.moon = Some(moon);
        check(&session, name, 2, 60, 0.5)?;
        session.invasions.moon.as_mut().unwrap().tick(true);
        if session.active_event_bar().is_some() {
            return Err(invalid(format!("{name} still active at dawn")));
        }
    }

    session.invasions.lunar = Some(LunarEventState::new(false, 128, 64));
    // Move to each pillar to exercise nearest-pillar selection.
    for (kind, name) in [
        (PillarKind::Solar, "Solar Pillar"),
        (PillarKind::Vortex, "Vortex Pillar"),
        (PillarKind::Nebula, "Nebula Pillar"),
        (PillarKind::Stardust, "Stardust Pillar"),
    ] {
        let lunar = session.invasions.lunar.as_mut().unwrap();
        let p = lunar.pillar(kind).position;
        session.player.body.position = Vec2::new(p.x as f32 * 16., p.y as f32 * 16.);
        lunar.hit_shield(kind, 50);
        if lunar.destroy_pillar(kind) {
            return Err(invalid(format!("{name} fell before shield break")));
        }
        check(&session, name, 0, 50, 0.5)?;
        let lunar = session.invasions.lunar.as_mut().unwrap();
        lunar.hit_shield(kind, 50);
        if !lunar.destroy_pillar(kind) {
            return Err(invalid(format!("{name} still shielded at 100 kills")));
        }
    }
    check(&session, "Impending Doom", 0, 0, 0.)?;
    Ok(
        "goblin_army=120/120 pumpkin_wave=2 frost_wave=2 pillars=4/4 active_event_bar=countdown"
            .into(),
    )
}

fn check_furniture() -> io::Result<String> {
    use tr_sim::furniture::{BUFF_COZY_FIRE, CAMPFIRE, PYLON_TILE, PylonKind, VaultKind};

    let mut session = arena();
    let fire = tr_core::BuffId::new(BUFF_COZY_FIRE).unwrap();
    session
        .world
        .set_tile(IVec2::new(36, 23), TileId::new(CAMPFIRE).unwrap());
    session.step(SessionInput::default());
    if !session.furniture.area.has_buff(fire) || !session.player.buffs.has_buff(fire) {
        return Err(invalid("Campfire did not apply Cozy Fire"));
    }
    let from = IVec2::new(34, 23);
    let to = IVec2::new(96, 23);
    for (kind, pos) in [(PylonKind::Forest, from), (PylonKind::Universal, to)] {
        session
            .world
            .set_tile(pos, TileId::new(PYLON_TILE).unwrap());
        session
            .register_pylon(kind, pos)
            .map_err(|e| invalid(format!("{kind:?} pylon: {e:?}")))?;
    }
    session.teleport_between_pylons(from, to).map_err(invalid)?;
    let body = &session.player.body;
    if body.position.x + body.width / 2. != to.x as f32 * 16. + 8.
        || body.position.y + body.height != (to.y + 1) as f32 * 16.
        || session.furniture.area.has_buff(fire)
    {
        return Err(invalid(
            "incorrect pylon destination or stale campfire area",
        ));
    }

    for (i, kind) in VaultKind::ALL.into_iter().enumerate() {
        let mut stack = ItemStack::new(item(2), i as u16 + 1, 999);
        session.furniture.storage.deposit(kind, &mut stack);
        if !stack.is_empty() {
            return Err(invalid(format!("{kind:?} deposit failed")));
        }
    }
    for (i, kind) in VaultKind::ALL.into_iter().enumerate() {
        let expected = Some(ItemStack::new(item(2), i as u16 + 1, 999));
        if session.personal_vault(kind).len() != 40
            || session.furniture.storage.withdraw_stack(kind, 0) != expected
            || session.personal_vault(kind).iter().any(Option::is_some)
        {
            return Err(invalid(format!("{kind:?} vault contents differ")));
        }
    }
    Ok("campfire=CozyFire teleport=Forest->Universal personal_vaults=4 slots_each=40".into())
}

fn check_progression() -> io::Result<String> {
    use tr_sim::achievements::BestiaryUnlockTier;
    use tr_sim::combat::DifficultyMode;

    let mut session = arena();
    let slime = vanilla_template(NpcId::new(1).unwrap());
    let shot = Vec2::new(640., 240.);
    for kill in 1..=50 {
        let npc = Npc::new(
            slime,
            Vec2::new(
                shot.x + 4. - slime.width / 2.,
                shot.y + 4. - slime.height / 2.,
            ),
        );
        session
            .npcs
            .spawn(npc)
            .ok_or_else(|| invalid("slime spawn failed"))?;
        session.step(SessionInput {
            use_projectile: Some((ProjId::new(1).unwrap(), shot, 100)),
            ..Default::default()
        });
        let tier = match kill {
            1..=9 => BestiaryUnlockTier::Portrait,
            10..=24 => BestiaryUnlockTier::Stats,
            25..=49 => BestiaryUnlockTier::Drops,
            _ => BestiaryUnlockTier::ExactDropRates,
        };
        let bestiary = &session.progression.bestiary;
        if bestiary.kills(slime.id) != kill || bestiary.tier(slime.id) != tier {
            return Err(invalid(format!(
                "expected {tier:?} at kill {kill}, got {:?}",
                bestiary.entry(slime.id)
            )));
        }
        let banners = u32::from(kill == 50);
        if session.progression.banners.banner_count(slime.id) != banners
            || session.player.inventory.count_item(item(1683)) != banners
        {
            return Err(invalid(format!(
                "expected {banners} slime banners at kill {kill}"
            )));
        }
    }

    session.difficulty = DifficultyMode::Journey;
    session.player.inventory.slots[20] = Some(ItemStack::new(item(2), 99, 999));
    let partial = session.journey_research_item(20).map_err(invalid)?;
    if partial.remaining != 1 || session.journey_duplicate_item(2, 1).is_ok() {
        return Err(invalid("Dirt research should be incomplete at 99"));
    }
    session.player.inventory.slots[20] = Some(ItemStack::new(item(2), 1, 999));
    let complete = session.journey_research_item(20).map_err(invalid)?;
    if !complete.just_unlocked
        || complete.sacrificed != 100
        || session.player.inventory.slots[20].is_some()
    {
        return Err(invalid(
            "Dirt research did not consume the 100th block and unlock",
        ));
    }
    session.journey_duplicate_item(2, 17).map_err(invalid)?;
    if session.player.inventory.count_item(item(2)) != 17 {
        return Err(invalid("Journey duplication did not grant 17 blocks"));
    }
    let recipes = session.guide_recipes_for_item(23);
    if !recipes.iter().any(|&index| {
        session
            .recipes
            .recipes()
            .get(index)
            .is_some_and(|r| r.output_item == item(8) && r.output_count == 3)
    }) {
        return Err(invalid("Guide lookup for Gel missing three-Torch recipe"));
    }
    session.journey_set_time(true, 27000.).map_err(invalid)?;
    let info = session.info_readout();
    if info.time_text != "12:00 PM"
        || info.layer_name != "Surface"
        || info.compass_feet != -64
        || info.depth_feet != -4
        || info.nearby_enemies != 0
        || info.dps == 0
    {
        return Err(invalid(format!("unexpected InfoReadout {info:?}")));
    }
    Ok(format!(
        "bestiary=ExactDropRates kills=50 banners=1 research=100 duplicated=17 guide=Torch info_readout={info:?}"
    ))
}

fn check_sync() -> io::Result<String> {
    use tr_core::Color;
    use tr_protocol::multiplayer_sync::*;
    use tr_protocol::packet::NetworkText;

    // Numeric and string combat text have separate wire IDs. Exercise both
    // directions of module 1 even though they share ID 82.
    let color = Color::rgb(241, 128, 72);
    let packets = [
        SyncPacket::TileEdit(TileEdit {
            action: 1,
            tile_x: 456,
            tile_y: 123,
            var1: 597,
            var2: 3,
        }),
        SyncPacket::NpcUpdate(NpcUpdate {
            npc_slot: 3,
            pos_x: 512.,
            pos_y: 240.,
            vel_x: -1.5,
            vel_y: 0.25,
            target: 2,
            flags1: NPC_FLAG_LIFE_16,
            flags2: NPC_FLAG_RELEASE_OWNER,
            ai: [1., 0., -2., 3.],
            npc_net_id: 4,
            life: Some(2750),
            release_owner: Some(2),
        }),
        SyncPacket::ProjectileUpdate(ProjectileUpdate {
            proj_id: 147,
            pos_x: 99.,
            pos_y: 201.5,
            vel_x: 2.,
            vel_y: -3.,
            owner: 2,
            proj_type: 933,
            flags1: PROJ_FLAG_BANNER_ID | PROJ_FLAG_DAMAGE,
            flags2: PROJ_FLAG_KNOCKBACK | PROJ_FLAG_ORIGINAL_DAMAGE | PROJ_FLAG_UUID,
            ai: [1.5, -1., 0.],
            banner_id: Some(1),
            damage: Some(211),
            knockback: Some(4.5),
            original_damage: Some(190),
            uuid: Some(321),
        }),
        SyncPacket::NpcStrike(NpcStrike {
            npc_slot: 3,
            damage: 50,
            knockback: 2.5,
            hit_direction: 1,
            crit: true,
        }),
        SyncPacket::ProjectileDestroy(ProjectileDestroy {
            proj_id: 147,
            owner: 2,
        }),
        SyncPacket::ChestItemSync(ChestItemSync {
            chest_id: 301,
            slot: 39,
            stack: 10,
            prefix: 0,
            item_id: 23,
        }),
        SyncPacket::ActiveChestSync(ActiveChestSync {
            chest_id: 301,
            chest_x: 456,
            chest_y: 123,
            name: Some("Gel".into()),
        }),
        SyncPacket::CombatTextNumber(CombatTextNumber {
            pos_x: 511.,
            pos_y: 210.,
            color,
            value: 50,
        }),
        SyncPacket::NetModuleChat(NetModuleChat::ClientToServer {
            command: "Say".into(),
            text: "Hello!".into(),
        }),
        SyncPacket::NetModuleChat(NetModuleChat::ServerToClient {
            author_player_id: 2,
            text: NetworkText::literal("Hello!"),
            color,
        }),
        SyncPacket::StatusText(StatusText {
            max_width: 320,
            color,
            text: "Online".into(),
        }),
        SyncPacket::PlayerHurtV2(PlayerHurtV2 {
            player_id: 2,
            death_reason_flags: 1,
            reason_text: None,
            damage: 17,
            hit_direction: 1,
            flags: 3,
            cooldown_counter: -1,
        }),
        SyncPacket::PlayerDeathV2(PlayerDeathV2 {
            player_id: 2,
            death_reason_flags: DEATH_REASON_TEXT_FLAG,
            reason_text: Some("Slime".into()),
            damage: 112,
            hit_direction: 2,
            flags: 1,
            cooldown_counter: 5,
        }),
        SyncPacket::CombatTextString(CombatTextString {
            pos_x: 81.,
            pos_y: 17.5,
            color,
            text: "Hit!".into(),
        }),
    ];
    let ids = [17, 23, 27, 28, 29, 32, 33, 81, 82, 82, 107, 117, 118, 119];
    let mut bytes = 0;
    for (expected_id, packet) in ids.into_iter().zip(&packets) {
        let frame = packet.encode_frame();
        let (wire, len) = decode_frame(&frame)
            .map_err(io::Error::other)?
            .ok_or_else(|| invalid(format!("truncated frame {expected_id}")))?;
        if wire.id.get() != expected_id || len != frame.len() {
            return Err(invalid(format!(
                "incorrect frame header for packet {expected_id}"
            )));
        }
        let decoded = SyncPacket::decode(expected_id, wire.payload)
            .map_err(|e| invalid(format!("packet {expected_id}: {e}")))?
            .ok_or_else(|| invalid(format!("unhandled packet {expected_id}")))?;
        if decoded != *packet || decoded.encode_frame() != frame {
            return Err(invalid(format!("packet {expected_id} round-trip mismatch")));
        }
        bytes += len;
    }
    Ok(format!(
        "types=13/13 frames={} chat_directions=2 bytes={bytes}",
        packets.len()
    ))
}

// The harness has no UI or asset dependency. Run the owning workspace
// tools offline, using the workspace we were built from, never a manifest
// discovered relative to the user's world or Content directory.
fn workspace_cargo(subcommand: &str) -> Command {
    let mut command = Command::new(env!("CARGO"));
    command.current_dir(env!("CARGO_MANIFEST_DIR")).args([
        subcommand,
        "--offline",
        "--locked",
        "--quiet",
    ]);
    command
}

fn run_workspace(command: &mut Command) -> io::Result<String> {
    let output = command
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("starting {command:?}: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let failures = stdout
            .split_once("failures:")
            .map_or(stdout.as_ref(), |(_, tail)| tail);
        return Err(invalid(format!("{} {failures} {stderr}", output.status)));
    }
    Ok(stdout.into_owned())
}

// Both the public UI probe and tr-prepare need private, disposable output.
fn in_scratch<T>(label: &str, run: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let dir = std::env::temp_dir().join(format!("tr-harness-{label}-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let result = run(&dir);
    fs::remove_dir_all(dir)?;
    result
}

// The UI suite checks the named palette entries but only samples the fallback
// range. Exercise all 25 values in a standalone consumer of the public API.
// Only build artifacts go to scratch. No generated crate or edited manifest.
fn ui_metrics(dir: &Path) -> io::Result<String> {
    const PROBE: &str = r#"
        #![forbid(unsafe_code)]
        use tr_ui::{achievements_ui::AchievementsUiState, settings::SettingsTab, tooltip::rarity_color};

        fn main() {
            let achievements = AchievementsUiState::catalog().len();
            let tabs = SettingsTab::ALL.len();
            assert!(achievements >= 104, "{achievements} achievements");
            assert_eq!(tabs, 6);
            let palette = [
                0xff2800, 0xff00ff, 0xffaf00,
                0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff,
                0x828282, 0xffffff, 0x9696ff, 0x96ff96, 0xffc896, 0xff9696, 0xff96ff,
                0xd2a0ff, 0x96ff0a, 0xffff0a, 0x05c8ff, 0xff2864, 0xb428ff,
            ];
            for rarity in -13..=11 {
                let c = rarity_color(rarity);
                let rgb = u32::from_be_bytes([0, c.r, c.g, c.b]);
                assert_eq!((rgb, c.a), (palette[(rarity + 13) as usize], 255), "rarity {rarity}");
            }
            println!("achievements={achievements} settings_tabs={tabs} tooltip_rarities=-13..=11");
        }
    "#;
    run_workspace(
        workspace_cargo("build")
            .args(["-p", "tr-ui", "-p", "tr-core", "--target-dir"])
            .arg(dir),
    )?;
    let probe = dir.join(format!("ui-metrics{}", std::env::consts::EXE_SUFFIX));
    let mut compiler = Command::new("rustc")
        .current_dir(dir)
        .args([
            "--edition=2024",
            "--crate-name",
            "ui_metrics",
            "-L",
            "dependency=debug",
            "--extern",
            "tr_ui=debug/libtr_ui.rlib",
            "-",
            "-o",
        ])
        .arg(&probe)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    compiler.stdin.take().unwrap().write_all(PROBE.as_bytes())?;
    let build = compiler.wait_with_output()?;
    if !build.status.success() {
        return Err(invalid(String::from_utf8_lossy(&build.stderr)));
    }
    run_workspace(&mut Command::new(probe))
}

fn check_ui() -> io::Result<String> {
    let output = run_workspace(workspace_cargo("test").args([
        "-p", "tr-ui", "--lib", "--", "--format", "pretty", "--color", "never",
    ]))?;
    // Successful cargo exit alone also allows an empty or filtered suite.
    let passed: Vec<_> = output
        .lines()
        .filter_map(|line| line.strip_prefix("test ")?.strip_suffix(" ... ok"))
        .collect();
    for required in [
        "bestiary_ui::tests::filters_toggle_and_match_category_flags",
        "bestiary_ui::tests::sorting_is_monotonic_for_every_key_and_direction",
        "journey_ui::tests::personal_power_toggles_and_spawn_rate_clamping",
        "journey_ui::tests::difficulty_presets_multipliers_and_slider_snapping",
        "tooltip::tests::rarity_colors_match_vanilla_palette",
        "tooltip::tests::master_and_expert_rarities_animate_deterministically",
        "settings::tests::tabs_and_display_options_cycle_in_order",
        "menus::tests::character_creation_validation_and_flow",
        "menus::tests::world_creation_validation_and_evil_resolution",
    ] {
        if !passed.contains(&required) {
            return Err(invalid(format!("missing passing tr-ui test {required}")));
        }
    }
    let metrics = in_scratch("ui", ui_metrics)?;
    Ok(format!(
        "tests={} {} bestiary=filters+sort journey=powers validation=CharacterCreate+WorldCreate",
        passed.len(),
        metrics.trim()
    ))
}

fn check_fonts(content: &Path) -> io::Result<String> {
    let fonts = content.join("Fonts").canonicalize()?;
    let mut count = 0;
    for entry in fs::read_dir(&fonts)? {
        let entry = entry?;
        if entry
            .path()
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xnb"))
        {
            count += 1;
        }
    }
    if count == 0 {
        return Err(invalid("no Fonts/*.xnb files"));
    }

    // Pass only Fonts to the real XNB decoder. tr-prepare always publishes
    // metadata, so isolate it from the user's prepared manifest and discard it.
    let output = in_scratch("fonts", |scratch| {
        run_workspace(
            workspace_cargo("run")
                .args(["-p", "tr-prepare", "--", "--verify-all", "--content-dir"])
                .arg(&fonts)
                .arg("--out-dir")
                .arg(scratch.join(".local")),
        )
    })?;
    let metrics = output.lines().next().unwrap_or_default();
    for expected in [
        format!("fonts={count}"),
        format!("total={count}"),
        "failures=0".into(),
    ] {
        if !metrics.split_whitespace().any(|value| value == expected) {
            return Err(invalid(format!("expected {expected}, got {metrics:?}")));
        }
    }
    Ok(format!("decoded={count}/{count} directory={fonts:?}"))
}

fn checked_world(bytes: &[u8]) -> io::Result<(World, String)> {
    let world = World::decode(bytes)?;
    let encoded = world.encode()?;
    if let Some(diff) = crate::format::first_difference(bytes, &encoded, &world.offsets) {
        return Err(invalid(diff.to_string()));
    }
    let metrics = format!("bytes={} identical=true {}", bytes.len(), identity(&world));
    Ok((world, metrics))
}

#[derive(Default)]
struct Report {
    passed: usize,
    failed: usize,
    skipped: usize,
    text: String,
}

impl Report {
    fn record<T>(&mut self, name: &str, result: io::Result<(T, String)>) -> Option<T> {
        let (status, detail, value) = match result {
            Ok((value, detail)) => {
                self.passed += 1;
                ("PASS", detail, Some(value))
            }
            Err(error) => {
                self.failed += 1;
                ("FAIL", error.to_string(), None)
            }
        };
        self.text.push_str(&format!(
            "{status} {name} {}\n",
            detail.trim().replace(['\n', '\r'], " ")
        ));
        value
    }

    fn check(&mut self, name: &str, result: io::Result<String>) {
        self.record(name, result.map(|metrics| ((), metrics)));
    }

    fn skip(&mut self, name: &str, reason: &str) {
        self.skipped += 1;
        self.text.push_str(&format!("SKIP {name} {reason}\n"));
    }
}

/// Run all independent checks even after a failure. Only the replay depends on
/// the three decoded fixtures. Write the complete report before returning errors.
pub fn verify_full_vanilla(
    world: &Path,
    catalog: &Path,
    recipes: &Path,
    content: Option<&Path>,
    mut output: impl Write,
) -> io::Result<()> {
    writeln!(
        output,
        "Terraria {VERSION} release {CUR_RELEASE} | verify-full-vanilla"
    )?;
    writeln!(
        output,
        "world={world:?} catalog={catalog:?} recipes={recipes:?}"
    )?;
    let mut report = Report::default();
    let world = report.record(
        "world",
        fs::read(world).and_then(|bytes| checked_world(&bytes)),
    );
    let catalog = report.record("catalog", fs::read(catalog).and_then(|bytes| {
        let (c, _) = checked_catalog(&bytes)?;
        let metrics = format!("tiles={} walls={} items={} npcs={} projectiles={} buffs={} bytes={} identical=true",
            c.tiles.len(), c.walls.len(), c.items.len(), c.npcs.len(), c.projectiles.len(), c.buffs.len(), bytes.len());
        Ok((c, metrics))
    }));
    let book = report.record(
        "recipes",
        fs::read(recipes).and_then(|bytes| {
            let (book, _) = checked_recipes(&bytes)?;
            let metrics = format!(
                "recipes={} groups={} bytes={} identical=true",
                book.recipes().len(),
                book.groups().len(),
                bytes.len()
            );
            Ok((book, metrics))
        }),
    );
    if let (Some(world), Some(catalog), Some(book)) = (world, catalog, book) {
        report.check(
            "session",
            replay(&world, catalog, &book)
                .map(|_| "ticks=180/180 rust_runs=2 identical=true".into()),
        );
    } else {
        report.skip("session", "requires passing world, catalog and recipes");
    }
    report.check("bosses", check_bosses());
    report.check("invasions", check_invasions());
    report.check("furniture", check_furniture());
    report.check("progression", check_progression());
    report.check("multiplayer_sync", check_sync());
    report.check("tr_ui", check_ui());
    if let Some(dir) = content {
        report.check("fonts", check_fonts(dir));
    } else {
        report.skip("fonts", "--content omitted");
    }
    write!(output, "{}", report.text)?;
    writeln!(
        output,
        "SUMMARY passed={} failed={} skipped={}",
        report.passed, report.failed, report.skipped
    )?;
    if report.failed > 0 {
        return Err(invalid(format!(
            "{} verification checks failed",
            report.failed
        )));
    }
    Ok(())
}

// tr-protocol validates the entire RFC 1951 stream when constructing a
// TileSection, but retains only the header and compressed bytes. Accept
// only that validated type here, and bound the expanded body independently.
mod deflate {
    use super::invalid;
    use std::io;
    use tr_protocol::packet::TileSection;

    struct Bits<'a> {
        data: &'a [u8],
        offset: usize,
    }

    impl Bits<'_> {
        fn read(&mut self, count: usize) -> io::Result<usize> {
            let mut value = 0;
            for shift in 0..count {
                let byte = self
                    .data
                    .get(self.offset / 8)
                    .ok_or_else(|| invalid("short DEFLATE stream"))?;
                value |= usize::from((byte >> (self.offset % 8)) & 1) << shift;
                self.offset += 1;
            }
            Ok(value)
        }
    }

    // Canonical codes: symbols of a given length occupy consecutive codes
    // in increasing symbol order. Unlike extra bits, codes arrive MSB first.
    #[derive(Default)]
    struct Alphabet([Vec<usize>; 16]);

    impl Alphabet {
        fn new(lengths: &[usize]) -> Self {
            let mut table = Self::default();
            for (symbol, &len) in lengths.iter().enumerate() {
                if len != 0 {
                    table.0[len].push(symbol);
                }
            }
            table
        }

        fn decode(&self, bits: &mut Bits<'_>) -> io::Result<usize> {
            let mut index = 0;
            for group in &self.0[1..] {
                index = index * 2 + bits.read(1)?;
                if let Some(&symbol) = group.get(index) {
                    return Ok(symbol);
                }
                index -= group.len();
            }
            Err(invalid("invalid Huffman symbol"))
        }

        fn dynamic(bits: &mut Bits<'_>) -> io::Result<(Self, Self)> {
            let split = 257 + bits.read(5)?;
            let total = split + 1 + bits.read(5)?;
            let count = 4 + bits.read(4)?;
            let mut codes = [0; 19];
            for &index in &[
                16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
            ][..count]
            {
                codes[index] = bits.read(3)?;
            }
            let codebook = Self::new(&codes);
            let mut lengths = Vec::with_capacity(total);
            while lengths.len() < total {
                let (len, n) = match codebook.decode(bits)? {
                    16 => (
                        *lengths
                            .last()
                            .ok_or_else(|| invalid("missing previous length"))?,
                        3 + bits.read(2)?,
                    ),
                    17 => (0, 3 + bits.read(3)?),
                    18 => (0, 11 + bits.read(7)?),
                    n => (n, 1),
                };
                lengths.resize(lengths.len() + n, len);
            }
            Ok((Self::new(&lengths[..split]), Self::new(&lengths[split..])))
        }
    }

    pub(super) fn inflate(section: &TileSection) -> io::Result<Vec<u8>> {
        // 30,000 cells plus the sign, chest and tile entity tables.
        const LIMIT: usize = 1024 * 1024;
        let mut bits = Bits {
            data: section.compressed(),
            offset: 0,
        };
        let mut out = Vec::new();
        loop {
            let last = bits.read(1)? != 0;
            let kind = bits.read(2)?;
            if kind == 0 {
                bits.offset = bits.offset.next_multiple_of(8);
                let n = bits.read(16)?;
                if n ^ bits.read(16)? != 0xffff || n > LIMIT - out.len() {
                    return Err(invalid("invalid stored block length"));
                }
                let start = bits.offset / 8;
                out.extend_from_slice(
                    bits.data
                        .get(start..start + n)
                        .ok_or_else(|| invalid("short stored block"))?,
                );
                bits.offset += n * 8;
            } else {
                let (literals, distances) = match kind {
                    1 => {
                        let mut lengths = [8; 288];
                        lengths[144..256].fill(9);
                        lengths[256..280].fill(7);
                        (Alphabet::new(&lengths), Alphabet::new(&[5; 32]))
                    }
                    2 => Alphabet::dynamic(&mut bits)?,
                    _ => return Err(invalid("reserved DEFLATE block")),
                };
                loop {
                    let symbol = literals.decode(&mut bits)?;
                    if symbol == 256 {
                        break;
                    }
                    if out.len() == LIMIT {
                        return Err(invalid("oversized tile section"));
                    }
                    let n = match symbol {
                        0..=255 => {
                            out.push(symbol as u8);
                            continue;
                        }
                        257..=264 => symbol - 254,
                        265..=284 => {
                            let extra = (symbol - 261) / 4;
                            3 + ((4 + (symbol - 265) % 4) << extra) + bits.read(extra)?
                        }
                        285 => 258,
                        _ => return Err(invalid("reserved length code")),
                    };
                    let distance = match distances.decode(&mut bits)? {
                        d @ 0..=3 => d + 1,
                        d @ 4..=29 => {
                            let extra = d / 2 - 1;
                            1 + ((2 + d % 2) << extra) + bits.read(extra)?
                        }
                        _ => return Err(invalid("reserved distance code")),
                    };
                    if distance > out.len() || n > LIMIT - out.len() {
                        return Err(invalid("invalid section back-reference"));
                    }
                    // Overlap is intentional for repeated strings.
                    for _ in 0..n {
                        out.push(out[out.len() - distance]);
                    }
                }
            }
            if last {
                return Ok(out);
            }
        }
    }
}

fn network_run(
    reader: &mut BinaryReader<'_>,
    important: &[bool; TILE_COUNT],
) -> Result<(TileRun, usize), PacketError> {
    use PacketError::InvalidSection;
    let mut flags = [0; 4];
    for byte in &mut flags {
        *byte = reader.read_u8()?;
        if *byte & 1 == 0 {
            break;
        }
    }
    let [a, b, c, d] = flags;
    let mut tile = TileRun {
        wires: [b & 2 != 0, b & 4 != 0, b & 8 != 0, c & 32 != 0],
        shape: (b >> 4) & 7,
        actuator: c & 2 != 0,
        inactive: c & 4 != 0,
        invisible_tile: d & 2 != 0,
        invisible_wall: d & 4 != 0,
        fullbright_tile: d & 8 != 0,
        fullbright_wall: d & 16 != 0,
        ..Default::default()
    };
    if a & 2 != 0 {
        let raw = if a & 32 != 0 {
            reader.read_u16()?
        } else {
            u16::from(reader.read_u8()?)
        };
        let id = TileId::new(raw).map_err(|_| InvalidSection("invalid tile ID"))?;
        tile.ids.tile = Some(id);
        if important[id.index()] {
            tile.frame = Some([reader.read_i16()?, reader.read_i16()?]);
        }
        if c & 8 != 0 {
            tile.tile_paint = Some(reader.read_u8()?);
        }
    }
    let mut wall = 0;
    if a & 4 != 0 {
        wall = u16::from(reader.read_u8()?);
        if c & 16 != 0 {
            tile.wall_paint = Some(reader.read_u8()?);
        }
    }
    if a & 24 != 0 {
        let kind = match a & 24 {
            _ if c & 128 != 0 => Liquid::Shimmer,
            8 => Liquid::Water,
            16 => Liquid::Lava,
            _ => Liquid::Honey,
        };
        tile.liquid = Some((kind, reader.read_u8()?));
    }
    // The high wall byte follows both paints and the liquid amount.
    if c & 64 != 0 {
        if a & 4 == 0 {
            return Err(InvalidSection("extended wall without wall"));
        }
        wall |= u16::from(reader.read_u8()?) << 8;
    }
    if a & 4 != 0 {
        tile.ids.wall = Some(WallId::new(wall).map_err(|_| InvalidSection("invalid wall ID"))?);
    }
    let repeats = match a >> 6 {
        0 => 0,
        1 => usize::from(reader.read_u8()?),
        2 => usize::from(reader.read_u16()?),
        _ => return Err(InvalidSection("reserved network run type")),
    };
    Ok((tile, repeats + 1))
}

#[derive(Default, Debug)]
struct Comparison {
    sections: Vec<Rect>,
    cells: usize,
    exact: usize,
    liquids: usize,
    plants: usize,
    fields: BTreeMap<&'static str, usize>,
    examples: Vec<String>,
}

fn plant(tile: TileRun) -> bool {
    matches!(
        tile.ids.tile.map(TileId::get),
        Some(
            3 | 24 | 32 | 52 | 61 | 62 | 69 | 71 | 73 | 74 | 82
                ..=84 | 110 | 113 | 115 | 201 | 205 | 227 | 233 | 352
        )
    )
}

impl Comparison {
    fn record(&mut self, x: i32, y: i32, file: TileRun, live: TileRun) {
        self.cells += 1;
        if file == live {
            self.exact += 1;
            return;
        }
        // Keep all changes in the denominator. Only classify differences
        // isolated to liquid or plant fields as possible world updates.
        if (TileRun {
            liquid: live.liquid,
            ..file
        }) == live
        {
            self.liquids += 1;
        } else if (plant(file) || plant(live))
            && (plant(file) || file.ids.tile.is_none())
            && (plant(live) || live.ids.tile.is_none())
        {
            let mut adjusted = file;
            adjusted.ids.tile = live.ids.tile;
            adjusted.frame = live.frame;
            if adjusted == live {
                self.plants += 1;
            }
        }
        let mut details = Vec::new();
        macro_rules! diff {
            ($($field:ident),*) => {
                $(
                    if file.$field != live.$field {
                        *self.fields.entry(stringify!($field)).or_default() += 1;
                        if self.examples.len() < 8 {
                            details.push(format!("{} {:?} -> {:?}", stringify!($field), file.$field, live.$field));
                        }
                    }
                )*
            };
        }
        diff!(
            ids,
            frame,
            liquid,
            shape,
            wires,
            actuator,
            inactive,
            tile_paint,
            wall_paint,
            invisible_tile,
            invisible_wall,
            fullbright_tile,
            fullbright_wall
        );
        if !details.is_empty() {
            self.examples
                .push(format!("({x},{y}) {}", details.join(", ")));
        }
    }

    fn section(&mut self, world: &World, section: &TileSection) -> io::Result<()> {
        let r = section.bounds();
        if r.width > 200 || r.height > 150 || self.sections.iter().any(|old| old.intersects(r)) {
            return Err(invalid(format!("oversized or overlapping section {r:?}")));
        }
        let expected = window(world, r)?;
        let bytes = deflate::inflate(section)?;
        let mut reader = BinaryReader::new(&bytes[12..]);
        let mut pos = 0;
        while pos < expected.len() {
            let (tile, len) = network_run(&mut reader, &world.frame_important)
                .map_err(|e| invalid(format!("section {r:?} cell {pos}: {e}")))?;
            if len > expected.len() - pos {
                return Err(invalid(format!("run exceeds section {r:?} at cell {pos}")));
            }
            for &file in &expected[pos..pos + len] {
                let x = r.x + (pos % r.width as usize) as i32;
                let y = r.y + (pos / r.width as usize) as i32;
                self.record(x, y, file, tile);
                pos += 1;
            }
        }
        // The remaining bytes are chest, sign and entity data, not tiles.
        self.sections.push(r);
        Ok(())
    }

    fn report(&self, world: &World) -> String {
        let diff = self.cells - self.exact;
        let other = diff - self.liquids - self.plants;
        let percent = 100.0 * self.exact as f64 / self.cells as f64;
        let mut report = format!(
            "{}\nCompleteConnectionAndSpawn | TileSection={} cells={} exact={} ({percent:.6}%) differences={diff}\nLiquid-only={} possible plant updates={} other={other}\n",
            identity(world),
            self.sections.len(),
            self.cells,
            self.exact,
            self.liquids,
            self.plants
        );
        if diff > 0 {
            report.push_str("Changed cells by field");
            for (field, count) in &self.fields {
                report.push_str(&format!(" {field}={count}"));
            }
            report.push_str("\nFirst differences (save -> live)\n");
            for example in &self.examples {
                report.push_str(example);
                report.push('\n');
            }
        }
        report
    }
}

fn send(stream: &mut impl Write, message: Message) -> io::Result<()> {
    let payload = message.encode().map_err(io::Error::other)?;
    let mut frame = Vec::new();
    encode_frame(message.id(), &payload, &mut frame).map_err(io::Error::other)?;
    stream.write_all(&frame)
}

fn receive(stream: &mut impl Read, frame: &mut Vec<u8>) -> io::Result<Message> {
    let mut prefix = [0; 2];
    stream.read_exact(&mut prefix)?;
    let length = usize::from(u16::from_le_bytes(prefix));
    if length < 3 {
        return Err(invalid("short frame length"));
    }
    frame.resize(length, 0);
    frame[..2].copy_from_slice(&prefix);
    stream.read_exact(&mut frame[2..])?;
    let (packet, _) = decode_frame(frame)
        .map_err(io::Error::other)?
        .ok_or_else(|| invalid("incomplete frame"))?;
    Message::decode(packet).map_err(|e| invalid(format!("message {}: {e}", packet.id.get())))
}

fn character(stream: &mut impl Write, player_id: u8) -> io::Result<()> {
    for msg in [
        Message::PlayerInfo {
            player_id,
            skin_variant: 0,
            hair: 1,
            voice_variant: 0,
            voice_pitch: 0.,
            name: "TileParity".into(),
            hair_dye: 0,
            visibility: [0; 3],
            colors: [[120, 100, 90]; 7],
            flags: [0; 3],
        },
        Message::PlayerLife {
            player_id,
            life: 100,
            max_life: 100,
            trailing: vec![],
        },
        Message::PlayerMana {
            player_id,
            mana: 20,
            max_mana: 20,
            trailing: vec![],
        },
        Message::InventorySlot {
            player_id,
            slot: 0,
            stack: 0,
            prefix: 0,
            item_type: 0,
            flags: 0,
        },
        Message::RequestWorldData,
    ] {
        send(stream, msg)?;
    }
    Ok(())
}

fn exchange(stream: &mut (impl Read + Write), world: &World) -> io::Result<Comparison> {
    let spawn = spawn(world)?;
    let h = &world.header;
    send(
        stream,
        Message::ConnectRequest {
            version: CONNECT_VERSION.into(),
        },
    )?;
    let mut frame = Vec::new();
    let mut assigned = false;
    let mut requested = false;
    let mut expected = None;
    let mut stats = Comparison::default();
    for packet in 1..=10_000 {
        let msg = receive(stream, &mut frame).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("RX #{packet} before CompleteConnectionAndSpawn: {e}"),
            )
        })?;
        match msg {
            Message::Disconnect { reason } => {
                return Err(invalid(format!("server disconnected: {reason:?}")));
            }
            Message::SetUserSlot { player_id, .. } => {
                if assigned || player_id == u8::MAX {
                    return Err(invalid("duplicate or invalid slot"));
                }
                assigned = true;
                character(stream, player_id)?;
            }
            Message::WorldInfo {
                world_id,
                world_name,
                width,
                height,
                spawn_x,
                spawn_y,
                ..
            } => {
                if !assigned {
                    return Err(invalid("world info before slot assignment"));
                }
                if world_id != h.id
                    || world_name != h.name
                    || i32::from(width) != h.width
                    || i32::from(height) != h.height
                    || [i32::from(spawn_x), i32::from(spawn_y)] != h.spawn
                {
                    return Err(invalid(format!(
                        "wrong world {world_name:?} id={world_id} {width}x{height} spawn=({spawn_x},{spawn_y}), expected {}",
                        identity(world)
                    )));
                }
                if !requested {
                    send(stream, Message::RequestTileData { x: -1, y: -1 })?;
                    requested = true;
                }
            }
            Message::Status { status_max, .. } => {
                if !requested || status_max <= 0 || expected.replace(status_max as usize).is_some()
                {
                    return Err(invalid("unexpected section status"));
                }
            }
            Message::TileSection(section) => {
                if expected.is_none_or(|count| stats.sections.len() >= count) {
                    return Err(invalid("unannounced tile section"));
                }
                stats.section(world, &section)?;
            }
            Message::CompleteConnectionAndSpawn => {
                if expected != Some(stats.sections.len())
                    || !stats.sections.iter().any(|r| r.contains(spawn))
                {
                    return Err(invalid(format!(
                        "incomplete spawn transfer: {} sections, expected {expected:?}",
                        stats.sections.len()
                    )));
                }
                return Ok(stats);
            }
            _ => {}
        }
    }
    Err(invalid("packet limit before CompleteConnectionAndSpawn"))
}

/// Compare every received spawn section. A completed comparison reports
/// changes without treating a moving world as a failed network transfer.
pub fn verify_live_tiles(endpoint: &str, world: &World) -> io::Result<String> {
    const TIMEOUT: Duration = Duration::from_secs(15);
    let mut error = io::Error::other("no server address resolved");
    for address in endpoint.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(mut stream) => {
                stream.set_read_timeout(Some(TIMEOUT))?;
                stream.set_write_timeout(Some(TIMEOUT))?;
                stream.set_nodelay(true)?;
                let stats = exchange(&mut stream, world)?;
                return Ok(format!(
                    "{CONNECT_VERSION} at {address}\n{}",
                    stats.report(world)
                ));
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_format::world::{Footer, SECTIONS, TileIds, WorldHeader};

    #[test]
    fn offline_encounters_check_all_difficulties_and_event_bars() {
        assert!(check_bosses().unwrap().contains("active_boss_bars=57"));
        assert!(check_invasions().unwrap().contains("pillars=4/4"));
    }

    #[test]
    fn offline_furniture_and_progression_use_session_state() {
        assert!(check_furniture().unwrap().contains("personal_vaults=4"));
        assert!(check_progression().unwrap().contains("banners=1"));
    }

    #[test]
    fn offline_sync_checks_every_wire_id_and_both_chat_directions() {
        assert!(check_sync().unwrap().contains("types=13/13 frames=14"));
    }

    #[test]
    fn offline_ui_checks_all_required_screen_tests() {
        let report = check_ui().unwrap();
        assert!(report.contains("tooltip_rarities=-13..=11"));
        assert!(report.contains("settings_tabs=6"));
    }

    #[test]
    fn full_world_check_rejects_truncated_records() {
        let mut data = flat_world().encode().unwrap();
        assert_eq!(checked_world(&data).unwrap().0, flat_world());
        data.pop();
        assert!(checked_world(&data).is_err());
    }

    fn world(width: i32, height: i32) -> World {
        let header = WorldHeader {
            width,
            height,
            name: "Offline".into(),
            seed: "7".into(),
            id: 123,
            spawn: [width / 2, height / 2],
            surface: f64::from(height) / 2.,
            rock_layer: f64::from(height) * 0.7,
            ..Default::default()
        };
        World {
            metadata: Default::default(),
            offsets: [0; SECTIONS.len()],
            frame_important: [false; TILE_COUNT],
            frame_padding: 0,
            columns: vec![
                vec![TileRun {
                    repeats: (height - 1) as u16,
                    ..Default::default()
                }];
                width as usize
            ],
            footer: Footer {
                valid: true,
                id: header.id,
                name: header.name.clone(),
            },
            header,
            chests: vec![],
            signs: vec![],
            npcs: Default::default(),
            entities: vec![],
            plates: vec![],
            rooms: vec![],
            bestiary: Default::default(),
            powers: vec![],
        }
    }

    fn flat_world() -> World {
        let mut w = world(64, 48);
        let air = TileRun {
            repeats: 23,
            ..Default::default()
        };
        let mut dirt = air;
        dirt.ids.tile = Some(TileId::MIN);
        w.columns.fill(vec![air, dirt]);
        World::decode(&w.encode().unwrap()).unwrap()
    }

    fn torch_book(output: u8) -> VanillaRecipeBook {
        let mut data = b"TRREC1\0\0".to_vec();
        data.extend(CUR_RELEASE.to_le_bytes());
        data.extend(0u32.to_le_bytes()); // no groups
        data.extend(1u32.to_le_bytes());
        data.extend([
            0, 0, 8, 0, output, 0, 0, 2, 23, 0, 1, 0, 9, 0, 1, 0, 0, 0, 0, 0,
        ]);
        VanillaRecipeBook::decode_binary(&data).unwrap()
    }

    #[test]
    fn replay_checks_actions_even_when_both_runs_agree() {
        let w = flat_world();
        let catalog = GameCatalog::starter_vanilla();
        let report = replay(&w, catalog.clone(), &torch_book(3)).unwrap();
        assert!(report.contains("PASS 180/180"));
        assert!(report.contains("apex=109.08011"));
        let error = replay(&w, catalog.clone(), &torch_book(2)).unwrap_err();
        assert!(error.to_string().contains("tick 40"), "{error}");
        let mut broken = catalog;
        broken.tiles[0].drop_item = None;
        assert!(
            replay(&w, broken, &torch_book(3))
                .unwrap_err()
                .to_string()
                .contains("tick 2:")
        );
    }

    #[test]
    fn comparison_detects_signed_zero_and_discrete_state_changes() {
        let a = setup(
            &flat_world(),
            Rect::new(0, 0, 64, 48),
            GameCatalog::starter_vanilla(),
            &torch_book(3),
        )
        .unwrap();
        let mut b = a.clone();
        b.player.body.velocity.y = -0.0;
        assert_eq!(a.player, b.player);
        assert!(compare_sessions(&a, &b, 0).is_err());
        b.player = a.player.clone();
        b.dropped_items.items[17].position.x = -0.0;
        assert!(compare_sessions(&a, &b, 0).is_err());
        b.dropped_items.items[17].position.x = 0.;
        b.player.vitals.life -= 1;
        assert!(compare_sessions(&a, &b, 0).is_err());
        b.player.vitals.life += 1;
        b.player.inventory.slots[0] = None;
        assert!(compare_sessions(&a, &b, 0).is_err());
        b.player = a.player.clone();
        b.world.set_tile(IVec2::new(63, 1), TileId::MIN);
        assert!(
            compare_sessions(&a, &b, 0)
                .unwrap_err()
                .to_string()
                .contains("(63,1)")
        );
        assert!(compare_sessions(&a, &a, 1).is_err());
    }

    fn stored(x: i32, y: i32, width: i16, height: i16, body: &[u8]) -> TileSection {
        let len = u16::try_from(12 + body.len()).unwrap();
        let mut bytes = vec![1];
        bytes.extend(len.to_le_bytes());
        bytes.extend((!len).to_le_bytes());
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        bytes.extend(body);
        TileSection::decode(&bytes).unwrap()
    }

    #[test]
    fn fixed_and_dynamic_huffman_expand_overlapping_back_references() {
        // Raw RFC 1951 encodings of a header followed by all-air cells.
        let fixed = [99, 96, 128, 0, 13, 6, 70, 6, 98, 1, 0];
        let mut dynamic = vec![
            237, 193, 49, 1, 0, 48, 12, 192, 160, 248, 23, 80, 77, 147, 213, 163, 22, 118, 2, 117,
            94, 19,
        ];
        dynamic.resize(50, 0);
        dynamic.extend([192, 47, 11]);
        for (bytes, n) in [(&fixed[..], 40), (&dynamic[..], 30_000)] {
            let section = TileSection::decode(bytes).unwrap();
            let inflated = deflate::inflate(&section).unwrap();
            assert_eq!(inflated.len(), 12 + n);
            assert!(inflated[12..].iter().all(|&b| b == 0));
            let mut stats = Comparison::default();
            stats.section(&world(200, 150), &section).unwrap();
            assert_eq!((stats.cells, stats.exact), (n, n));
        }
    }

    #[test]
    fn stored_section_crosses_rows_and_matches_clipped_save_runs() {
        let mut w = world(5, 5);
        w.frame_important[300] = true;
        let tile = TileRun {
            ids: TileIds {
                tile: Some(TileId::new(300).unwrap()),
                wall: Some(WallId::new(301).unwrap()),
            },
            frame: Some([18, -2]),
            shape: 2,
            actuator: true,
            inactive: true,
            wires: [true; 4],
            liquid: Some((Liquid::Shimmer, 175)),
            tile_paint: Some(9),
            wall_paint: Some(21),
            invisible_tile: true,
            invisible_wall: true,
            fullbright_tile: true,
            fullbright_wall: true,
            ..Default::default()
        };
        // Rectangle at (1,1): air T T / T T air. Both the save and network
        // contain runs, but only the network run crosses a row boundary.
        let air = TileRun::default();
        let two = TileRun { repeats: 1, ..air };
        let three = TileRun { repeats: 2, ..air };
        w.columns[1] = vec![two, tile, two];
        w.columns[2] = vec![air, TileRun { repeats: 1, ..tile }, two];
        w.columns[3] = vec![air, tile, three];
        let mut w = World::decode(&w.encode().unwrap()).unwrap();
        let packet = stored(
            1,
            1,
            3,
            2,
            &[
                0, 0x6f, 0x2f, 0xff, 0x1e, 44, 1, 18, 0, 254, 255, 9, 45, 21, 175, 1, 3, 0, 0, 0,
                0, 0, 0, 0,
            ],
        );
        let mut stats = Comparison::default();
        stats.section(&w, &packet).unwrap();
        assert_eq!((stats.cells, stats.exact), (6, 6), "{stats:?}");
        assert!(stats.section(&w, &packet).is_err());
        w.columns[3][1].frame = Some([18, 0]);
        let mut stats = Comparison::default();
        stats.section(&w, &packet).unwrap();
        assert_eq!(stats.exact, 5);
        assert!(stats.report(&w).contains("frame=1"));
        assert!(stats.report(&w).contains("(3,1) frame"));
        assert!(stats.report(&w).contains("83.333333%"));
    }

    #[test]
    fn extended_runs_and_liquid_changes_are_counted_per_cell() {
        let w = world(100, 4);
        let packet = stored(
            0,
            0,
            100,
            4,
            &[
                0x80, 0x8f, 0x01, // 400 air cells
            ],
        );
        let mut stats = Comparison::default();
        stats.section(&w, &packet).unwrap();
        assert_eq!(stats.exact, 400);
        let mut stats = Comparison::default();
        stats
            .section(
                &w,
                &stored(2, 1, 5, 1, &[8, 1, 16, 2, 24, 3, 2, 3, 3, 16, 0]),
            )
            .unwrap();
        assert_eq!(
            (stats.cells, stats.exact, stats.liquids, stats.plants),
            (5, 0, 3, 1)
        );
        let report = stats.report(&w);
        for detail in ["Water", "Lava", "Honey", "shape 0 -> 1", "other=1"] {
            assert!(report.contains(detail), "{report}");
        }
    }

    #[test]
    fn field_counts_include_every_mismatch_after_example_limit() {
        let mut stats = Comparison::default();
        // An active type zero (Dirt) differs from air. Half bricks and
        // slopes are separate shape values, even on otherwise identical tiles.
        let mut w = world(10, 1);
        let mut dirt = TileRun::default();
        dirt.ids.tile = Some(TileId::MIN);
        w.columns.fill(vec![dirt]);
        let mut body = vec![0, 2, 1, 6, 0, 1];
        for shape in 1..=5 {
            body.extend([3, shape << 4, 0]);
        }
        body.extend([3, 2, 0, 3, 1, 2, 0]);
        stats.section(&w, &stored(0, 0, 10, 1, &body)).unwrap();
        assert_eq!((stats.cells, stats.exact, stats.examples.len()), (10, 0, 8));
        assert_eq!(stats.fields["ids"], 3);
        assert_eq!(stats.fields["shape"], 5);
        assert_eq!(stats.fields["wires"], 1);
        assert_eq!(stats.fields["actuator"], 1);
    }

    #[test]
    fn rejects_bad_ids_short_reads_runs_and_bounds() {
        let mut w = world(4, 4);
        w.frame_important[4] = true;
        for body in [
            &[2, 4, 1, 2][..],
            &[34, 255, 255],
            &[5, 1, 64, 1, 255],
            &[1, 1, 64, 1],
            &[64, 1],
            &[128, 0],
            &[192],
        ] {
            assert!(
                Comparison::default()
                    .section(&w, &stored(0, 0, 1, 1, body))
                    .is_err(),
                "{body:?}"
            );
        }
        assert!(
            Comparison::default()
                .section(&w, &stored(3, 3, 2, 1, &[0, 0]))
                .is_err()
        );
        let valid = stored(0, 0, 1, 1, &[0]);
        let mut damaged = valid.compressed().to_vec();
        damaged[3] ^= 1;
        assert!(TileSection::decode(&damaged).is_err());
    }

    #[derive(Default)]
    struct Replay {
        rx: io::Cursor<Vec<u8>>,
        tx: Vec<u8>,
    }

    impl Read for Replay {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(1);
            self.rx.read(&mut buf[..n])
        }
    }
    impl Write for Replay {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.tx.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn transfer(id: i32, count: i32) -> Replay {
        let mut replay = Replay::default();
        let info = Message::WorldInfo {
            world_id: id,
            world_name: "Offline".into(),
            width: 4,
            height: 4,
            spawn_x: 2,
            spawn_y: 2,
            time: 0,
            time_flags: 0,
            moon_phase: 0,
            world_surface: 1,
            rock_layer: 2,
            game_mode: 0,
            trailing: vec![],
        };
        for msg in [
            Message::SetUserSlot {
                player_id: 7,
                flags: 0,
            },
            info.clone(),
            info,
            Message::Status {
                status_max: count,
                text: "Loading".into(),
                flags: 0,
            },
            Message::TileSection(stored(0, 0, 4, 2, &[64, 7])),
            Message::TileSection(stored(0, 2, 4, 2, &[64, 7])),
            Message::CompleteConnectionAndSpawn,
        ] {
            send(replay.rx.get_mut(), msg).unwrap();
        }
        replay
    }

    #[test]
    fn fragmented_handshake_compares_all_sections_and_stops_at_49() {
        let w = world(4, 4);
        let mut replay = transfer(123, 2);
        let stats = exchange(&mut replay, &w).unwrap();
        assert_eq!(
            (stats.sections.len(), stats.exact, stats.cells),
            (2, 16, 16)
        );
        let mut bytes = replay.tx.as_slice();
        for id in [1, 4, 16, 42, 5, 6, 8] {
            let (packet, n) = decode_frame(bytes).unwrap().unwrap();
            assert_eq!(packet.id.get(), id);
            match id {
                1 => assert_eq!(packet.payload, b"\x0bTerraria329"),
                6 => assert!(packet.payload.is_empty()),
                8 => assert_eq!(packet.payload, [255; 8]),
                _ => assert_eq!(packet.payload[0], 7),
            }
            bytes = &bytes[n..];
        }
        assert!(bytes.is_empty());
    }

    #[test]
    fn wrong_world_partial_or_unannounced_transfer_cannot_pass() {
        let w = world(4, 4);
        for (id, count, reason) in [
            (100, 2, "wrong world"),
            (123, 3, "incomplete spawn"),
            (123, 1, "unannounced"),
        ] {
            let e = exchange(&mut transfer(id, count), &w).unwrap_err();
            assert!(e.to_string().contains(reason), "{e}");
        }
        let mut replay = transfer(123, 2);
        replay.rx.get_mut().pop();
        assert_eq!(
            exchange(&mut replay, &w).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
}
