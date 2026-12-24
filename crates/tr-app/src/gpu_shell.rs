//! Shared winit event loop. Only the window and its GPU resources live for
//! one resume interval. A suspended application retains its session and cache.

use crate::{
    audio_output::{LiveAudioOutput, load_bindings},
    entity_renderer::{EntityScene, PlayerVisual},
    game_driver::{
        FIXED_DT, FrameControl, GameDriver, MAX_FRAME_DT, MAX_TICKS_PER_FRAME, RawDesktopInput,
        player_center, world_to_tile,
    },
    gpu_scene::GpuSceneCompiler,
    live_client::{LiveClient, LiveClientConfig, RemotePlayer},
    mod_bridge::ActiveModHost,
    play_ui::{PlayRequest, PlayUi, touch_layout},
    save_bridge::{apply_session_to_world, player_to_session, session_to_player, world_to_session},
    save_manager::{self, SaveManager},
    texture_cache::TextureCache,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tr_core::{Color, IVec2, MessageId, NpcId, Rect, TILE_COUNT, Vec2};
use tr_format::{
    player::{EquipmentItem, EquippedItem, PlayerFile},
    world::{Chest, ChestSlot, Footer, SECTIONS, TileRun, World, WorldHeader},
};
use tr_protocol::{
    frame::{decode_frame, encode_frame},
    packet::{BinaryWriter, CONNECT_VERSION, PacketMessage as Message},
};
use tr_render::{atlas::CompiledFrame, gpu::WgpuRenderer, software::RgbaImage};
use tr_sim::{
    bosses::{BossPhase, ExtraBossPhase},
    catalog::GameCatalog,
    combat::DifficultyMode,
    events::MoonPhase,
    inventory::ItemStack,
    npc::{Npc, vanilla_template},
    particles::CombatTextKind,
    recipes::{RecipeRegistry, VanillaRecipeBook},
    session::{ChestData, GameSession},
    tiles::{TileCell, WorldTiles},
    worldgen::{EvilKind, WorldGenConfig, WorldSize, generate_world},
};
use tr_ui::{
    ButtonAction, MapMode, Touch,
    menus::{AppScreen, MenuInput, MultiplayerMode, SaveTarget},
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

#[derive(Clone, Debug)]
pub struct PlayConfig {
    pub content_dir: PathBuf,
    pub world_path: Option<PathBuf>,
    pub player_path: Option<PathBuf>,
    pub connect_host: Option<String>,
    pub start_in_menu: bool,
    pub catalog_path: Option<PathBuf>,
    pub recipes_path: Option<PathBuf>,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub zoom: f32,
}

impl PlayConfig {
    pub fn new(content_dir: PathBuf) -> Self {
        Self {
            content_dir,
            world_path: None,
            player_path: None,
            connect_host: None,
            start_in_menu: false,
            catalog_path: None,
            recipes_path: None,
            title: "Terraria Rust".into(),
            width: 1280,
            height: 720,
            zoom: 2.0,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.content_dir.as_os_str().is_empty() {
            return Err("missing --content-dir".into());
        }
        if self.connect_host.is_some() && self.world_path.is_some() {
            return Err("--connect and --world are mutually exclusive".into());
        }
        if let Some(addr) = &self.connect_host {
            // Validate syntax only. Even DNS resolution belongs on the worker.
            let valid = addr.rsplit_once(':').is_some_and(|(host, port)| {
                !host.is_empty()
                    && !host.contains(char::is_whitespace)
                    && (!host.contains(':') || addr.parse::<std::net::SocketAddr>().is_ok())
                    && port.parse::<u16>().is_ok_and(|port| port != 0)
            });
            if !valid {
                return Err("--connect requires host:port with a port in 1..=65535".into());
            }
        }
        if self.width == 0 || self.height == 0 || !self.zoom.is_finite() || self.zoom <= 0. {
            return Err("width, height and zoom must be finite and positive".into());
        }
        if u64::from(self.width) * u64::from(self.height) > 64 * 1024 * 1024 {
            return Err("viewport exceeds 64 megapixels".into());
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn generated_session(size: WorldSize) -> (GameSession, WorldHeader) {
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let world = generate_world(WorldGenConfig::new(seed, size, EvilKind::Corruption));
    let width = world.tiles.width() as i32;
    let height = world.tiles.height() as i32;
    let header = WorldHeader {
        name: "New world".into(),
        seed: seed.to_string(),
        id: (seed & i32::MAX as u64) as i32,
        width,
        height,
        right: width * 16,
        bottom: height * 16,
        spawn: [world.spawn.x, world.spawn.y],
        surface: world.surface_y.into(),
        rock_layer: world.rock_y.into(),
        daytime: true,
        ..Default::default()
    };
    let chests = world
        .placed_chests()
        .into_iter()
        .map(|placed| {
            let mut chest = ChestData::new(placed.pos, "");
            for (slot, loot) in chest.items.iter_mut().zip(&placed.loot) {
                *slot = Some(ItemStack::new(
                    loot.item_id,
                    loot.count,
                    999.max(loot.count),
                ));
            }
            chest
        })
        .collect();
    let mut session = GameSession::from_generated(world);
    session.chests = chests;
    (session, header)
}

// ProfilePaths normalizes file names. Explicit paths must retain their exact
// spelling and directory, including non-UTF-8 names.
fn replace_save(path: &Path, bytes: io::Result<Vec<u8>>) -> Result<(), String> {
    let write = || -> io::Result<()> {
        let bytes = bytes?;
        let mut temp = path.as_os_str().to_owned();
        temp.push(format!(".{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = (|| {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            let mut backup = path.as_os_str().to_owned();
            backup.push(".bak");
            fs::copy(path, backup)?;
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    };
    write().map_err(|e| format!("saving {}: {e}", path.display()))
}

fn generated_template(header: &WorldHeader, catalog: Option<&GameCatalog>) -> World {
    let mut frame_important = [false; TILE_COUNT];
    let starter;
    let catalog = match catalog {
        Some(catalog) => catalog,
        None => {
            starter = GameCatalog::starter_vanilla();
            &starter
        }
    };
    for tile in &catalog.tiles {
        frame_important[tile.id.index()] = tile.frame_important;
    }
    let empty = TileRun {
        repeats: (header.height - 1) as u16,
        ..Default::default()
    };
    World {
        metadata: Default::default(),
        offsets: [0; SECTIONS.len()],
        frame_important,
        frame_padding: 0,
        header: header.clone(),
        columns: vec![vec![empty]; header.width as usize],
        chests: Vec::new(),
        signs: Vec::new(),
        npcs: Default::default(),
        entities: Vec::new(),
        plates: Vec::new(),
        rooms: Vec::new(),
        bestiary: Default::default(),
        powers: Vec::new(),
        footer: Footer {
            valid: true,
            name: header.name.clone(),
            id: header.id,
        },
    }
}

fn update_world(session: &GameSession, world: &mut World) -> Result<(), String> {
    apply_session_to_world(session, world)?;
    // The bridge writes terrain and clock only. Preserve extra file slots
    // beyond the simulation's chest capacity.
    for (i, source) in session.chests.iter().enumerate() {
        if i == world.chests.len() {
            world.chests.push(Chest {
                x: source.position.x,
                y: source.position.y,
                name: source.name.clone(),
                slots: vec![ChestSlot::default(); source.items.len()],
            });
        }
        world.chests[i].name.clone_from(&source.name);
        let slots = &mut world.chests[i].slots;
        for (index, item) in source.items.iter().enumerate() {
            if index >= slots.len() {
                if item.is_none() {
                    continue;
                }
                slots.resize(index + 1, ChestSlot::default());
            }
            slots[index] = match item {
                Some(item) => ChestSlot {
                    item_id: item.item_id.get().into(),
                    stack: item
                        .stack
                        .try_into()
                        .map_err(|_| "chest stack exceeds save format")?,
                    prefix: item.prefix.map_or(0, |id| id.get()),
                },
                None => ChestSlot::default(),
            };
        }
    }
    Ok(())
}

fn profile(config: &PlayConfig) -> SaveManager {
    #[cfg(target_os = "android")]
    let mut mgr = SaveManager::from_root(config.content_dir.parent().unwrap_or(Path::new(".")));
    #[cfg(not(target_os = "android"))]
    let mut mgr = SaveManager::default_platform();
    for (file, dir) in [
        (&config.player_path, &mut mgr.paths.players_dir),
        (&config.world_path, &mut mgr.paths.worlds_dir),
    ] {
        if let Some(parent) = file.as_deref().and_then(Path::parent) {
            *dir = if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_owned()
            };
        }
    }
    mgr
}

fn load_world_session(world: &World, catalog: Option<GameCatalog>) -> Result<GameSession, String> {
    let mut session = world_to_session(world, catalog)?;
    if !session.world.in_bounds(session.player.spawn) {
        return Err("spawn outside world".into());
    }
    session.difficulty = match world.header.game_mode {
        1 => DifficultyMode::Expert,
        2 => DifficultyMode::Master,
        3 => DifficultyMode::Journey,
        _ => DifficultyMode::Classic,
    };
    for npc in &world.npcs.town {
        let Some(id) = u16::try_from(npc.id)
            .ok()
            .and_then(|id| NpcId::new(id).ok())
        else {
            continue;
        };
        let [x, y] = npc.position;
        if x.is_finite() && y.is_finite() {
            let mut template = vanilla_template(id);
            template.friendly = true;
            if let Some(slot) = session.npcs.spawn(Npc::new(template, Vec2::new(x, y)))
                && !npc.homeless
            {
                let _ = session.assign_npc_home(slot, IVec2::new(npc.home[0], npc.home[1]));
            }
        }
    }
    Ok(session)
}

fn equip_player(session: &mut GameSession, file: &PlayerFile, header: &WorldHeader) {
    session.player = player_to_session(file, session.player.spawn);
    let up = &mut session.upgrades;
    up.life_crystals = ((file.stats.max_life.clamp(100, 400) - 100) / 20) as u32;
    up.life_fruits = ((file.stats.max_life.clamp(400, 500) - 400) / 5) as u32;
    up.mana_crystals = ((file.stats.max_mana.clamp(20, 200) - 20) / 20) as u32;
    up.demon_heart = file.stats.demon_heart;
    up.artisan_loaf = file.stats.artisan_loaf;
    up.vital_crystal = file.stats.vital_crystal;
    up.aegis_fruit = file.stats.aegis_fruit;
    up.arcane_crystal = file.stats.arcane_crystal;
    up.ambrosia = file.stats.ambrosia;
    session.furniture.bed.spawn_point = file
        .spawn_points
        .iter()
        .find(|p| p.world_id == header.id && p.world_name == header.name)
        .map(|p| IVec2::new(p.x, p.y))
        .filter(|&p| session.world.in_bounds(p));
}

fn load_gear(ui: &mut PlayUi, file: &PlayerFile) {
    fn stack(item: EquipmentItem) -> Option<ItemStack> {
        let id = tr_core::ItemId::new(item.item_id.try_into().ok()?).ok()?;
        if id.get() == 0 {
            return None;
        }
        let mut stack = ItemStack::new(id, 1, 1);
        if item.prefix != 0 {
            stack.prefix = tr_core::PrefixId::new(item.prefix).ok();
        }
        Some(stack)
    }
    for (i, slot) in file.equipment.iter().enumerate() {
        ui.gear[i] = stack(slot.item);
        ui.gear_dyes[i] = stack(slot.dye);
    }
}

fn load_player_file(path: PathBuf) -> Result<(PathBuf, PlayerFile), String> {
    let file = SaveManager::load_player(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, file))
}

// Match the driver's tolerance for fractional ticks split across redraws.
const STEP_TOLERANCE: f32 = 1e-5;

struct PlaySession {
    driver: GameDriver,
    header: WorldHeader,
    cache: TextureCache,
    compiler: GpuSceneCompiler,
    ui: PlayUi,
    mods: ActiveModHost,
    // Injection is additive. Restore these on changes so removed definitions
    // disappear without rebuilding recipe groups or resetting the world.
    base_catalog: Option<GameCatalog>,
    base_recipes: RecipeRegistry,
    next_item_use: u64,
    local_world: Option<(PathBuf, World)>,
    player: Option<(PathBuf, PlayerFile)>,
    local_slot: Option<u8>,
    saves: SaveManager,
}

impl PlaySession {
    fn load(config: &PlayConfig, saves: SaveManager) -> Result<Self, String> {
        config.validate()?;
        let validation = save_manager::validate_content_dir(&config.content_dir);

        // Live TileSection framing needs the release-specific importance table.
        let prepared = Path::new(".local/prepared/catalog.trcat");
        let catalog = config
            .catalog_path
            .as_deref()
            .or_else(|| (!cfg!(test) && prepared.is_file()).then_some(prepared))
            .map(|path| {
                GameCatalog::from_bytes(&read(path)?)
                    .map_err(|e| format!("{}: {e}", path.display()))
            })
            .transpose()?;
        let local_world = config
            .world_path
            .as_ref()
            .filter(|_| validation.valid)
            .map(|path| {
                save_manager::load_world(path)
                    .map(|world| (path.clone(), world))
                    .map_err(|e| format!("{}: {e}", path.display()))
            })
            .transpose()?;
        let (mut session, header) = if let Some((_, world)) = &local_world {
            let session = load_world_session(world, catalog)?;
            (session, world.header.clone())
        } else if !validation.valid || config.connect_host.is_some() || config.start_in_menu {
            // No local world generation or simulation during the handshake.
            let mut session =
                GameSession::from_tiles(WorldTiles::new(100, 80), IVec2::new(50, 32), 36, 48, 70);
            session.catalog = catalog;
            (
                session,
                WorldHeader {
                    name: config.connect_host.clone().unwrap_or_default(),
                    width: 100,
                    height: 80,
                    surface: 36.,
                    rock_layer: 48.,
                    ..Default::default()
                },
            )
        } else {
            // Keep the transient startup world small on mobile.
            let (mut session, header) = generated_session(WorldSize::Custom {
                width: 1024,
                height: 512,
            });
            if let Some(catalog) = catalog {
                session.set_catalog(catalog);
            }
            (session, header)
        };
        let player = if validation.valid
            && let Some(path) = &config.player_path
            && path
                .try_exists()
                .map_err(|e| format!("{}: {e}", path.display()))?
        {
            let file =
                save_manager::load_player(path).map_err(|e| format!("{}: {e}", path.display()))?;
            equip_player(&mut session, &file, &header);
            Some((path.clone(), file))
        } else {
            None
        };
        if let Some(path) = &config.recipes_path {
            let book = VanillaRecipeBook::decode_binary(&read(path)?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            session.load_vanilla_recipe_book(&book);
        }
        let mut driver =
            GameDriver::with_viewport(session, Rect::new(0, 0, config.width, config.height));
        driver.set_zoom(config.zoom);
        driver.touch.set_layout(touch_layout(driver.viewport));
        driver.ui.touch = driver.touch.clone();
        if validation.valid {
            load_bindings(&mut driver, &config.content_dir);
        }
        let mut ui = PlayUi::new(&driver.session);
        if let Some((_, file)) = &player {
            load_gear(&mut ui, file);
        }
        ui.set_world_name(&header.name);
        if !validation.valid {
            ui.set_screen(AppScreen::ContentOnboarding);
            ui.menu.onboarding.selected_path = Some(config.content_dir.clone());
            ui.menu.last_error = Some(format!("Missing {}", validation.missing.join(", ")));
            driver.paused = true;
        } else if let Some(address) = &config.connect_host {
            ui.set_screen(AppScreen::MultiplayerConnect);
            ui.menu.multiplayer_mode = Some(MultiplayerMode::JoinViaIp);
            if let Some((host, port)) = address.rsplit_once(':') {
                ui.menu.multiplayer.host = host.to_owned();
                ui.menu.multiplayer.port =
                    port.parse().map_err(|e| format!("Invalid port: {e}"))?;
            }
            ui.menu.multiplayer.status_message = format!("Connecting to {address}...");
            driver.paused = true;
        } else if config.start_in_menu {
            ui.show_title(&mut driver, &header.name);
        }
        ui.sync_saves(&saves);
        let mut game = Self {
            mods: ActiveModHost::load_from_dir(saves.mods_dir()),
            base_catalog: driver.session.catalog.clone(),
            base_recipes: driver.session.recipes.clone(),
            next_item_use: 0,
            ui,
            player,
            local_world,
            local_slot: None,
            saves,
            driver,
            header,
            compiler: GpuSceneCompiler::new(),
            cache: TextureCache::new(&config.content_dir),
        };
        game.load_world_mods();
        Ok(game)
    }

    fn push_mod_chat(&mut self, lines: Vec<(String, Color)>) {
        for (text, color) in lines {
            self.ui.push_chat(text, color);
        }
    }

    // A dense release-329 catalog has no gaps for the bridge's bounded
    // ItemIds. Only offer records identical to air and unreferenced by the
    // loaded world, player, drops or crafting data, in the session copy.
    fn reserve_mod_items(&mut self) {
        use tr_core::{ITEM_COUNT, ItemId};
        use tr_sim::catalog::ItemDef;
        let session = &mut self.driver.session;
        let Some(catalog) = session
            .catalog
            .as_mut()
            .filter(|c| c.items.len() == ITEM_COUNT)
        else {
            return;
        };
        let packages = self.mods.manager.enabled_packages();
        let count = packages
            .iter()
            .map(|p| p.manifest.items.len())
            .sum::<usize>();
        if count == 0 {
            return;
        }
        let Some(&air) = catalog.item(ItemId::MIN) else {
            return;
        };
        let mut used = BTreeSet::from([ItemId::MIN]);
        let inv = &session.player.inventory;
        for stacks in [
            &inv.slots[..],
            &inv.armor,
            &inv.accessories,
            &inv.vanity_armor,
            &inv.vanity_accessories,
            &inv.dye,
            &self.ui.gear,
            &self.ui.gear_dyes,
        ] {
            used.extend(stacks.iter().flatten().map(|s| s.item_id));
        }
        used.extend(inv.trash_slot.map(|s| s.item_id));
        for chest in &session.chests {
            used.extend(chest.items.iter().flatten().map(|s| s.item_id));
        }
        used.extend(
            session
                .dropped_items
                .items
                .iter()
                .filter(|d| d.active)
                .map(|d| d.stack.item_id),
        );
        used.extend(catalog.tiles.iter().filter_map(|t| t.drop_item));
        used.extend(catalog.walls.iter().filter_map(|w| w.drop_item));
        for group in session.recipes.groups() {
            used.extend(&group.accepted_items);
        }
        for recipe in session.recipes.recipes() {
            used.insert(recipe.output_item);
            used.extend(recipe.ingredients.iter().map(|i| i.item_id));
        }
        for package in packages {
            for recipe in &package.manifest.recipes {
                for item in std::iter::once(&recipe.result)
                    .chain(recipe.ingredients.iter().map(|(item, _)| item))
                {
                    if let tr_mod::manifest::ItemRef::Vanilla(raw) = item
                        && let Ok(id) = ItemId::new(*raw)
                    {
                        used.insert(id);
                    }
                }
            }
        }
        let available: BTreeSet<_> = catalog
            .items
            .iter()
            .filter(|item| !used.contains(&item.id) && **item == ItemDef { id: item.id, ..air })
            .map(|item| item.id)
            .take(count)
            .collect();
        if available.len() == count {
            catalog.items.retain(|item| !available.contains(&item.id));
        }
    }

    fn load_world_mods(&mut self) {
        self.next_item_use = 0;
        self.reserve_mod_items();
        self.mods.apply_to_session(&mut self.driver.session);
        let mut chat = Vec::new();
        self.mods.on_world_load(&mut self.driver.session, &mut chat);
        self.push_mod_chat(chat);
        self.ui.sync_mods(&self.mods);
    }

    fn refresh_mods(&mut self, status: String) {
        let session = &mut self.driver.session;
        session.catalog.clone_from(&self.base_catalog);
        session.recipes.clone_from(&self.base_recipes);
        self.reserve_mod_items();
        self.mods.apply_to_session(&mut self.driver.session);
        self.ui.sync_mods(&self.mods);
        self.ui.menu.last_error = None;
        self.ui.push_chat(&status, Color::rgb(122, 255, 167));
        self.ui.workshop.status = status;
        if let Some(error) = self.ui.workshop.error.clone() {
            self.ui.push_chat(error, Color::rgb(255, 165, 145));
        }
    }

    // The driver normally batches several ticks into one summary. Interleave
    // guest mutations with fixed steps so the next tick observes them, even
    // during a slow redraw. Input::frame consumes presses but retains holds.
    fn advance(&mut self, dt: f32, input: &mut Input) {
        if self.driver.paused || self.ui.screen() != AppScreen::InGame {
            self.driver
                .step_frame(dt, input.frame(self.driver.viewport));
            return;
        }
        let elapsed = self.driver.accumulator + dt.min(MAX_FRAME_DT);
        let steps = (((elapsed + STEP_TOLERANCE) / FIXED_DT) as u32).min(MAX_TICKS_PER_FRAME);
        self.driver.accumulator = 0.;
        for _ in 0..steps {
            self.step_with_mods(input.frame(self.driver.viewport));
        }
        self.driver.accumulator = (elapsed - steps as f32 * FIXED_DT).max(0.);
    }

    fn step_with_mods(&mut self, input: FrameControl) {
        // SessionTickSummary exposes counts, so retain the target and IDs
        // before mining, consumption or a hotbar change can erase them.
        let session = &self.driver.session;
        let center = player_center(session);
        let (aim, primary, secondary, heal) = match &input {
            FrameControl::Desktop(raw) => (
                self.driver.camera.screen_to_world(raw.cursor_screen),
                raw.primary_held || raw.primary_just_pressed,
                raw.secondary_just_pressed,
                raw.quick_heal,
            ),
            FrameControl::Mobile { touches, .. } => {
                // Preview the same stick sample without consuming its edges.
                let frame = self.driver.touch.clone().update(touches);
                let len = frame.aim.length_squared().sqrt();
                let aim = if frame.aim_active && len > 0.001 {
                    // GameDriver aims twelve tiles along the mobile stick.
                    center + frame.aim * (192. / len)
                } else {
                    center
                };
                (
                    aim,
                    frame.auto_fire || frame.held(ButtonAction::Interact),
                    frame.pressed(ButtonAction::SmartCursor),
                    frame.pressed(ButtonAction::QuickHeal),
                )
            }
        };
        let tile = world_to_tile(aim);
        let mined = session.world.get(tile).and_then(|cell| cell.active);
        let slots = session.player.inventory.slots;
        let mut npcs: Vec<_> = session
            .npcs
            .slots
            .iter()
            .enumerate()
            .filter(|(_, npc)| npc.active && npc.life > 0)
            .map(|(slot, npc)| (slot, npc.npc_id))
            .collect();
        let boss_alive = session
            .active_boss
            .as_ref()
            .is_some_and(|b| b.phase.is_alive())
            || session
                .active_extra_boss
                .as_ref()
                .is_some_and(|b| !b.phase.is_terminal());

        let result = self.driver.step_frame(FIXED_DT, input);
        if result.ticks == 0 {
            return;
        }
        let session = &mut self.driver.session;
        // Resolve all deltas before a guest can spawn into a vacated slot.
        npcs.retain(|&(slot, id)| {
            let npc = &session.npcs.slots[slot];
            !npc.active && npc.life <= 0 && npc.npc_id == id
        });
        let boss = boss_alive.then(|| defeated_boss(session)).flatten();
        let inv = &session.player.inventory;
        let consumed = |stack: &ItemStack| {
            let id = stack.item_id;
            slots
                .iter()
                .flatten()
                .filter(|s| s.item_id == id)
                .map(|s| u32::from(s.stack))
                .sum::<u32>()
                > inv.count_item(id)
        };
        let potion = heal
            .then(|| {
                slots.iter().flatten().find(|s| {
                    session
                        .catalog()
                        .and_then(|c| c.item(s.item_id))
                        .is_some_and(|def| def.heal_life > 0)
                        && consumed(s)
                })
            })
            .flatten();
        let selected = slots[inv.selected_hotbar];
        // A held button is not a use. Observe the successful animation or
        // consumption and respect the definition's reuse interval.
        let used = potion.or_else(|| {
            selected.as_ref().filter(|stack| {
                result.tiles_placed != 0
                    || ((secondary || (primary && mined.is_none()))
                        && (consumed(stack)
                            || (session.player_anim.item_offset != Vec2::ZERO
                                && session.tick >= self.next_item_use)))
            })
        });
        let mut chat = Vec::new();
        if let Some(stack) = used {
            let time = session
                .catalog()
                .and_then(|c| c.item(stack.item_id))
                .map_or(17, |def| def.use_time);
            self.next_item_use = session.tick.saturating_add(u64::from(time));
            self.mods.on_player_use_item(
                stack.item_id.get(),
                center.x,
                center.y,
                session,
                &mut chat,
            );
        }
        if result.tiles_mined > 0
            && let Some(id) = mined
        {
            self.mods
                .on_tile_mined(id.get(), tile.x, tile.y, session, &mut chat);
        }
        for (slot, id) in npcs {
            let pos = session.npcs.slots[slot].center();
            self.mods
                .on_npc_killed(id.get(), pos.x, pos.y, session, &mut chat);
        }
        if let Some((id, pos)) = boss {
            self.mods
                .on_npc_killed(id.get(), pos.x, pos.y, session, &mut chat);
        }
        self.mods.on_tick(session, &mut chat);
        self.push_mod_chat(chat);
    }

    fn save(&mut self, explicit: bool) -> Result<(), String> {
        if !self.ui.stow_cursor(&mut self.driver) {
            return Err("no room to stow held item before saving".into());
        }
        let session = &self.driver.session;
        if let Some((path, world)) = &mut self.local_world {
            update_world(session, world)?;
            replace_save(path, world.encode())?;
        } else if explicit && self.local_slot.is_none() {
            let mut world = generated_template(&self.header, session.catalog());
            update_world(session, &mut world)?;
            let path = self
                .saves
                .save_world_atomic(&world, &format!("New world-{}", self.header.seed))
                .map_err(|e| format!("saving generated world: {e}"))?;
            eprintln!("Saved {}", path.display());
        }
        if let Some((path, template)) = &self.player {
            let mut file = session_to_player(&session.player, template);
            let bag = &session.player.inventory;
            let equipped = |item: Option<ItemStack>| {
                item.map_or_else(EquippedItem::default, |i| EquippedItem {
                    item_id: i.item_id.get().into(),
                    prefix: i.prefix.map_or(0, |p| p.get()),
                    favorite: i.favorited,
                })
            };
            let loadout = &mut file.active_loadout;
            for (slot, item) in loadout
                .worn
                .iter_mut()
                .chain(&mut loadout.vanity)
                .chain(&mut loadout.dyes)
                .zip(
                    bag.armor
                        .iter()
                        .chain(&bag.accessories)
                        .chain(&bag.vanity_armor)
                        .chain(&bag.vanity_accessories)
                        .chain(&bag.dye),
                )
            {
                *slot = equipped(*item);
            }
            let gear = |stack| {
                let i = equipped(stack);
                EquipmentItem {
                    item_id: i.item_id,
                    prefix: i.prefix,
                }
            };
            for (i, slot) in file.equipment.iter_mut().enumerate() {
                slot.item = gear(self.ui.gear[i]);
                slot.dye = gear(self.ui.gear_dyes[i]);
            }
            // PlayerFile::encode encrypts the serialized template exactly once.
            replace_save(path, file.encode())?;
        }
        Ok(())
    }

    fn load_pair(
        &mut self,
        player_path: Option<PathBuf>,
        world_path: PathBuf,
    ) -> Result<(), String> {
        let player = player_path.map(load_player_file).transpose()?;
        let world = SaveManager::load_world(&world_path).map_err(|e| e.to_string())?;
        let session = load_world_session(&world, None)?;
        self.player = player;
        self.replace_world(session, world.header.clone());
        self.local_world = Some((world_path, world));
        Ok(())
    }

    fn replace_world(&mut self, mut session: GameSession, header: WorldHeader) {
        let old = &mut self.driver;
        session.catalog.clone_from(&self.base_catalog);
        session.recipes.clone_from(&self.base_recipes);
        if let Some((_, file)) = &self.player {
            equip_player(&mut session, file, &header);
        }
        let mut driver = GameDriver::with_viewport(session, old.viewport);
        driver.set_zoom(old.camera.zoom);
        driver.ui.settings = old.ui.settings.clone();
        driver.audio = old.audio.clone();
        driver.set_audio_bindings(*old.audio_bindings());
        driver.touch.set_layout(touch_layout(driver.viewport));
        driver.ui.touch = driver.touch.clone();
        self.ui.reset_world(&driver.session);
        self.ui.set_screen(AppScreen::InGame);
        self.ui.sync_saves(&self.saves);
        if let Some((path, _)) = &self.player {
            self.ui.menu.selected_character = self
                .ui
                .menu
                .characters
                .iter()
                .position(|c| Path::new(&c.path_hint) == path);
        }
        self.ui.set_world_name(&header.name);
        if let Some((_, file)) = &self.player {
            load_gear(&mut self.ui, file);
        }
        self.driver = driver;
        self.header = header;
        self.compiler = GpuSceneCompiler::new();
        self.local_world = None;
        self.local_slot = None;
        self.load_world_mods();
    }

    fn drain_live_events(&mut self, npc_slot: Option<i16>) {
        let Some(client) = &mut self.driver.live_client else {
            return;
        };
        let session = &mut self.driver.session;
        let plain = std::mem::take(&mut client.state.chat_log);
        let sync = client.sync_state_mut();
        // The legacy log also contains a plain copy of each typed line.
        let mut colored = sync.chat_log.drain(..).peekable();
        for text in plain {
            let color = colored
                .next_if(|line| line.text == text)
                .map_or(Color::WHITE, |line| line.color);
            self.ui.push_chat(text, color);
        }
        for line in colored {
            self.ui.push_chat(line.text, line.color);
        }
        for text in sync.combat_texts.drain(..) {
            if let Some(value) = text.value {
                let pool = &mut session.combat_text;
                let slot = pool.spawn(CombatTextKind::DamageEnemy, value, text.position());
                pool.texts_mut()[slot].color = text.color;
            } else {
                // The simulation's floating text pool holds numbers only.
                self.ui.push_chat(text.text, text.color);
            }
        }
        // Apply the snapshot at spawn and one changed slot thereafter.
        if let Some(slot) = npc_slot {
            if let Some(remote) = sync.npcs.get(&slot) {
                sync_npc(session, remote);
            } else {
                session.npcs.despawn(slot as usize);
            }
        }
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.driver
            .set_viewport(Rect::new(0, 0, size.width, size.height));
        self.driver
            .touch
            .set_layout(touch_layout(self.driver.viewport));
        self.driver.ui.touch = self.driver.touch.clone();
    }

    fn compile(&mut self) -> std::io::Result<CompiledFrame> {
        if self.ui.screen() != AppScreen::InGame && self.ui.screen() != AppScreen::Pause {
            return Ok(CompiledFrame::from_draw_list(
                self.driver.viewport,
                tr_core::Color::rgb(18, 30, 60),
                &tr_render::batch::DrawList::new(),
                |_| 0,
                None,
            ));
        }
        let session = &self.driver.session;
        let clock = &session.events;
        self.header.time = clock.time;
        self.header.daytime = clock.day_time;
        self.header.blood_moon = clock.blood_moon;
        self.header.eclipse = clock.solar_eclipse;
        self.header.moon_phase = clock.moon_phase.index().into();
        let camera = self.driver.camera;
        let mut scene = EntityScene::from_session(session);
        let player = &mut scene.players[0];
        player.facing_right = self.driver.effective_facing_right();
        let body = &session.player.body;
        player.leg_frame = if !body.on_ground {
            5
        } else if body.velocity.x.abs() > 0.05 {
            6 + ((session.tick / 5) % 14) as u8
        } else {
            0
        };
        player.body_frame = player.leg_frame;
        if let Some(client) = &self.driver.live_client {
            scene.players.extend(
                client
                    .state
                    .players
                    .iter()
                    .filter(|p| p.active && Some(p.id) != self.local_slot)
                    .map(|p| PlayerVisual {
                        position: p.position,
                        facing_right: p.velocity.x >= 0.,
                        ..Default::default()
                    }),
            );
        }
        if self.driver.ui.inventory.open {
            scene.hud = None;
        } else if let Some(hud) = &mut scene.hud {
            // Preserve the GPU hotbar. The overlay owns both resource bars.
            hud.max_mana = 0;
            hud.max_life = 0;
        }
        self.compiler.compile_frame(
            &session.world,
            &self.header,
            camera,
            self.driver.viewport,
            &mut self.cache,
            Some(&scene),
        )
    }
}

// Multipart encounters live outside the NPC pool and can also despawn.
fn defeated_boss(session: &GameSession) -> Option<(NpcId, Vec2)> {
    if let Some(boss) = &session.active_boss
        && boss.phase == BossPhase::Defeated
    {
        let id = session.loot_db.boss_by_name(boss.kind.name())?.npc_id;
        return Some((id, boss.parts.first()?.center()));
    }
    let boss = session.active_extra_boss.as_ref()?;
    (boss.phase == ExtraBossPhase::Defeated).then(|| (boss.kind.npc_id(), boss.parts[0].center()))
}

fn sync_npc(session: &mut GameSession, remote: &crate::live_client::SyncedNpc) {
    let slot = remote.npc_slot as usize;
    let Some(npc) = session.npcs.get_mut(slot) else {
        return;
    };
    let Some(id) = u16::try_from(remote.npc_net_id)
        .ok()
        .and_then(|id| NpcId::new(id).ok())
    else {
        return;
    };
    if !remote.pos_x.is_finite()
        || !remote.pos_y.is_finite()
        || !remote.vel_x.is_finite()
        || !remote.vel_y.is_finite()
    {
        return;
    }
    *npc = Npc::new(vanilla_template(id), remote.position());
    npc.slot = slot;
    npc.velocity = remote.velocity();
    npc.ai = remote.ai;
    if let Some(life) = remote.life {
        npc.life = life;
        npc.max_life = npc.max_life.max(life);
    }
}

// The worker owns TCP, framing and section decompression. Transfer one full
// copy at spawn, then only the changed rectangles and player slots.
enum LiveUpdate {
    Spawn(Box<LiveClient>, u8),
    Tiles(Rect, Vec<TileCell>, u64),
    Event(Message),
    Player(RemotePlayer),
    Time(bool, i32, u8),
}

struct Outgoing {
    packets: Vec<Message>,
    frames: Vec<Vec<u8>>,
}

struct Connection {
    updates: mpsc::Receiver<Result<LiveUpdate, String>>,
    outgoing: mpsc::SyncSender<Outgoing>,
}

impl Connection {
    fn start(host: String, password: String, game: &PlaySession) -> Result<Self, String> {
        let config = game
            .player
            .as_ref()
            .map(|(_, p)| LiveClientConfig {
                player_name: p.name.clone(),
                skin_variant: p.appearance.skin_variant,
                hair: p.appearance.hair_style.try_into().unwrap_or_default(),
                max_life: p.stats.max_life.clamp(1, i16::MAX.into()) as i16,
                max_mana: p.stats.max_mana.clamp(0, i16::MAX.into()) as i16,
            })
            .unwrap_or_default();
        let mut client = LiveClient::new(config);
        if let Some(catalog) = game.driver.session.catalog() {
            client.set_catalog(catalog);
        }
        let (send, updates) = mpsc::sync_channel(64);
        let (outgoing, packets) = mpsc::sync_channel(64);
        thread::Builder::new()
            .name("live-client".into())
            .spawn(move || {
                if let Err(error) = live_loop(&host, &password, client, &send, packets) {
                    let _ = send.send(Err(format!("{host}: {error}")));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { updates, outgoing })
    }

    fn send(&self, driver: &mut GameDriver) -> Result<(), String> {
        let mut packets = driver.drain_outgoing_packets();
        let frames = driver
            .live_client
            .as_mut()
            .map(LiveClient::drain_outgoing_frames)
            .unwrap_or_default();
        if packets.is_empty() && frames.is_empty() {
            return Ok(());
        }
        for packet in &mut packets {
            if let Message::PlayerUpdate { selected_item, .. } = packet {
                // The wire value is a slot index. The driver supplies an item ID.
                *selected_item = driver.session.player.inventory.selected_hotbar as u8;
            }
        }
        self.outgoing
            .try_send(Outgoing { packets, frames })
            .map_err(|e| format!("live send: {e}"))
    }

    fn receive(&self, game: &mut PlaySession) -> Result<(), String> {
        // Bound work per redraw even while new sections are streaming.
        for _ in 0..64 {
            let update = match self.updates.try_recv() {
                Ok(result) => result?,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Err("live worker stopped".into()),
            };
            match update {
                LiveUpdate::Spawn(mut client, slot) => {
                    let state = &mut client.state;
                    let tiles = std::mem::replace(&mut state.tiles, WorldTiles::new(0, 0));
                    let width = tiles.width() as i32;
                    let height = tiles.height() as i32;
                    let header = WorldHeader {
                        name: state.world_name.clone(),
                        id: state.world_id,
                        width,
                        height,
                        right: width * 16,
                        bottom: height * 16,
                        spawn: [state.spawn.x, state.spawn.y],
                        surface: state.surface_y.into(),
                        rock_layer: state.rock_y.into(),
                        ..Default::default()
                    };
                    let mut session = GameSession::from_tiles(
                        tiles,
                        state.spawn,
                        state.surface_y,
                        state.rock_y,
                        height * 82 / 100,
                    );
                    session.events.day_time = state.daytime;
                    session.events.time = state.time.into();
                    session.events.moon_phase =
                        MoonPhase::from_index(state.moon_phase).unwrap_or_default();
                    for npc in client.sync_state().npcs.values() {
                        sync_npc(&mut session, npc);
                    }
                    game.ui.menu.finish_connection(Ok(()));
                    let server = std::mem::take(&mut game.ui.menu.multiplayer);
                    game.replace_world(session, header);
                    game.ui.menu.multiplayer = server;
                    game.local_slot = Some(slot);
                    game.driver.attach_live_client(*client);
                    game.drain_live_events(None);
                    eprintln!("Joined {} as player {slot}", game.header.name);
                }
                LiveUpdate::Event(message) => {
                    let npc_slot = match &message {
                        Message::Raw { id, payload } if id.get() == 23 && payload.len() >= 2 => {
                            Some(i16::from_le_bytes([payload[0], payload[1]]))
                        }
                        _ => None,
                    };
                    if let Some(client) = &mut game.driver.live_client {
                        client.apply_message(message)?;
                        game.drain_live_events(npc_slot);
                    }
                }
                LiveUpdate::Tiles(bounds, cells, edits) => {
                    if let Some(client) = &mut game.driver.live_client {
                        client.state.tile_edits_applied = edits;
                        client.sync_state_mut().tile_edits_applied = edits;
                    }
                    let mut cells = cells.into_iter();
                    for y in bounds.y..bounds.bottom() as i32 {
                        for x in bounds.x..bounds.right() as i32 {
                            *game.driver.session.world.get_mut(IVec2::new(x, y)).unwrap() =
                                cells.next().unwrap();
                        }
                    }
                    if bounds.width > 1 {
                        break;
                    }
                }
                LiveUpdate::Player(player) => {
                    let players = &mut game.driver.live_client.as_mut().unwrap().state.players;
                    match players.binary_search_by_key(&player.id, |p| p.id) {
                        Ok(i) => players[i] = player,
                        Err(i) => players.insert(i, player),
                    }
                }
                LiveUpdate::Time(day, time, moon) => {
                    let events = &mut game.driver.session.events;
                    events.day_time = day;
                    events.time = time.into();
                    events.moon_phase = MoonPhase::from_index(moon).unwrap_or_default();
                }
            }
        }
        Ok(())
    }
}

fn send_message(stream: &mut TcpStream, message: Message) -> io::Result<()> {
    let mut frame = Vec::new();
    let payload = message.encode().map_err(io::Error::other)?;
    encode_frame(message.id(), &payload, &mut frame).map_err(io::Error::other)?;
    stream.write_all(&frame)
}

fn live_loop(
    host: &str,
    password: &str,
    client: LiveClient,
    updates: &mpsc::SyncSender<Result<LiveUpdate, String>>,
    outgoing: mpsc::Receiver<Outgoing>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut socket = Err(io::Error::other("no server address resolved"));
    for addr in host.to_socket_addrs()? {
        socket = TcpStream::connect_timeout(&addr, Duration::from_secs(5));
        if socket.is_ok() {
            break;
        }
    }
    let mut socket = socket?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_millis(10)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    send_message(
        &mut socket,
        Message::ConnectRequest {
            version: CONNECT_VERSION.into(),
        },
    )?;
    let start = Instant::now();
    let mut sync = LiveSync {
        client,
        slot: None,
        spawn_received: false,
    };
    let mut buffer = Vec::new();
    let mut chunk = [0; 16384];
    loop {
        // Dropping the shell's sender cancels even an idle connection.
        loop {
            match outgoing.try_recv() {
                Ok(batch) => {
                    for packet in batch.packets {
                        send_message(&mut socket, packet)?;
                    }
                    for frame in batch.frames {
                        socket.write_all(&frame)?;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        if !sync.client.state.spawn_complete && start.elapsed() > Duration::from_secs(30) {
            return Err("live handshake timed out".into());
        }
        match socket.read(&mut chunk) {
            Ok(0) => return Err("server closed the connection".into()),
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        }
        // Keep the partial frame across timeouts so writes never have to wait
        // for the server to finish a fragmented packet.
        let mut used = 0;
        while let Some((packet, size)) = decode_frame(&buffer[used..])? {
            used += size;
            let msg =
                Message::decode(packet).map_err(|e| format!("packet {}: {e}", packet.id.get()))?;
            // The server requests a password (37) before assigning a slot.
            if packet.id.get() == 37 && sync.slot.is_none() {
                let mut payload = BinaryWriter::new();
                payload.write_string(password)?;
                send_message(
                    &mut socket,
                    Message::Raw {
                        id: MessageId::new(38).unwrap(),
                        payload: payload.into_bytes(),
                    },
                )?;
                continue;
            }
            if let Some(update) = sync.apply(msg, &mut socket)?
                && updates.send(Ok(update)).is_err()
            {
                return Ok(());
            }
        }
        buffer.drain(..used);
    }
}

struct LiveSync {
    client: LiveClient,
    slot: Option<u8>,
    spawn_received: bool,
}

impl LiveSync {
    fn apply(
        &mut self,
        msg: Message,
        socket: &mut TcpStream,
    ) -> Result<Option<LiveUpdate>, Box<dyn std::error::Error>> {
        let client = &mut self.client;
        let state = client.state();
        let joined = state.spawn_complete;
        // After spawn the driver applies small UI and NPC packets once.
        // Keep section decompression and tile edits on the worker.
        if joined
            && (matches!(msg, Message::Status { .. })
                || matches!(msg.id().get(), 23 | 25 | 81 | 82 | 107 | 119))
        {
            return Ok(Some(LiveUpdate::Event(msg)));
        }
        let mut rect = None;
        let mut player = None;
        let mut clock = false;
        match &msg {
            Message::SetUserSlot { player_id, .. } => {
                if self.slot.replace(*player_id).is_some() || *player_id == u8::MAX {
                    return Err("invalid live player slot".into());
                }
            }
            Message::WorldInfo {
                width,
                height,
                spawn_x,
                spawn_y,
                world_id,
                ..
            } => {
                if self.slot.is_none()
                    || !(1..=8400).contains(width)
                    || !(1..=2400).contains(height)
                    || !(0..*width).contains(spawn_x)
                    || !(0..*height).contains(spawn_y)
                    || (!state.tiles.is_empty()
                        && (state.tiles.width() != *width as usize
                            || state.tiles.height() != *height as usize
                            || state.world_id != *world_id))
                {
                    return Err("invalid or changed live world".into());
                }
                clock = true;
            }
            Message::TimeSet { .. } => clock = true,
            Message::TileSection(section) => {
                let b = section.bounds();
                if b.width > 200
                    || b.height > 150
                    || b.intersection(state.tiles.bounds()) != Some(b)
                {
                    return Err("invalid live tile section".into());
                }
                self.spawn_received |= b.contains(state.spawn);
                rect = Some(b);
            }
            Message::PlayerActive { player_id, .. }
            | Message::PlayerLife { player_id, .. }
            | Message::PlayerUpdate { player_id, .. } => player = Some(*player_id),
            Message::CompleteConnectionAndSpawn if !self.spawn_received || joined => {
                return Err("invalid live spawn sequence".into());
            }
            _ => {}
        }
        for mut reply in client.apply_message(msg)? {
            if let Message::SpawnPlayer { trailing, .. } = &mut reply {
                // Respawn timer, PvE/PvP death counts and initial spawn context.
                trailing.extend_from_slice(&[0; 9]);
            }
            send_message(socket, reply)?;
        }
        // Section application clears dirty tracking itself. Other updates
        // (including liquid and individual tile edits) leave a dirty cell.
        rect = rect.or_else(|| client.state.tiles.dirty_bounds());
        client.state.tiles.clear_dirty();
        if client.state.chat_log.len() > crate::live_client::MAX_SYNC_CHAT_LOG {
            client.state.chat_log.remove(0);
        }

        let state = client.state();
        let update = if !joined {
            if !state.spawn_complete {
                return Ok(None);
            }
            LiveUpdate::Spawn(
                Box::new(client.clone()),
                self.slot.ok_or("missing live slot")?,
            )
        } else if let Some(bounds) = rect {
            let mut cells = Vec::with_capacity((bounds.width * bounds.height) as usize);
            for y in bounds.y..bounds.bottom() as i32 {
                let index = y as usize * state.tiles.width() + bounds.x as usize;
                cells.extend_from_slice(&state.tiles.cells()[index..index + bounds.width as usize]);
            }
            LiveUpdate::Tiles(bounds, cells, client.sync_state().tile_edits_applied)
        } else if let Some(id) = player {
            LiveUpdate::Player(client.player(id).unwrap().clone())
        } else if clock {
            LiveUpdate::Time(state.daytime, state.time, state.moon_phase)
        } else {
            return Ok(None);
        };
        Ok(Some(update))
    }
}

#[derive(Default)]
struct Input {
    desktop: RawDesktopInput,
    wheel: f64,
    contacts: BTreeMap<u64, Vec2>,
    // A tap can begin and end between ticks. Keep its initial sample until
    // one update has seen it, followed by an empty release frame.
    taps: BTreeMap<u64, Vec2>,
    mobile: bool,
    touch_active: bool,
    ui_contacts: BTreeMap<u64, (Vec2, Instant)>,
}

// The driver has a quick-heal input. Mana and buff potions use the
// simulation's validated consumable path, including when no catalog is loaded.
fn quick_mana(session: &mut GameSession) {
    let vitals = &session.player.vitals;
    if vitals.mana >= vitals.max_mana {
        return;
    }
    if let Some(id) = session
        .player
        .inventory
        .slots
        .iter()
        .flatten()
        .map(|stack| stack.item_id)
        .find(|id| matches!(id.get(), 110 | 189 | 500 | 2209))
    {
        session.use_consumable(id);
    }
}

fn quick_buff(session: &mut GameSession) {
    // Potion and buff IDs supported by tr_sim::item_behaviors. Avoid
    // refreshing an active buff or consuming duplicate stacks.
    const POTIONS: &[(u16, u16)] = &[
        (288, 1),
        (289, 2),
        (290, 3),
        (292, 5),
        (295, 8),
        (296, 9),
        (298, 11),
        (299, 12),
        (302, 15),
        (305, 18),
        (2345, 113),
        (2346, 114),
        (2347, 115),
        (2349, 117),
    ];
    for index in 0..session.player.inventory.slots.len() {
        let Some(item) = session.player.inventory.slots[index] else {
            continue;
        };
        let Some(&(_, buff)) = POTIONS.iter().find(|(id, _)| *id == item.item_id.get()) else {
            continue;
        };
        if !session.player.buffs.iter().any(|b| b.id.get() == buff) {
            session.use_consumable(item.item_id);
        }
    }
}

impl Input {
    fn keyboard(
        &mut self,
        physical: PhysicalKey,
        text: Option<&str>,
        down: bool,
        repeat: bool,
        game: &mut PlaySession,
    ) {
        if down && (game.ui.active_text_field.is_some() || game.ui.chat.open) {
            if game.ui.active_text_field.is_none() {
                game.ui.open_chat();
            }
            match physical {
                PhysicalKey::Code(KeyCode::Backspace) => game.ui.handle_backspace(),
                PhysicalKey::Code(
                    key @ (KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape),
                ) => {
                    if !repeat {
                        self.key(key, down, game);
                    }
                }
                _ => {
                    if let Some(text) = text {
                        for ch in text.chars() {
                            game.ui.handle_text_input(ch);
                        }
                    }
                }
            }
        } else if !repeat && let PhysicalKey::Code(code) = physical {
            self.key(code, down, game);
        }
    }

    fn key(&mut self, key: KeyCode, down: bool, game: &mut PlaySession) {
        use KeyCode::*;
        self.touch_active = false;
        // Back first dismisses focused fields, panels, maps and modals.
        // On an unobstructed screen Escape opens the inventory, or Pause
        // when the user has enabled auto-pause.
        if down
            && key == Escape
            && game.ui.screen() == AppScreen::InGame
            && game.ui.active_text_field.is_none()
            && !game.ui.modal()
            && !game.ui.panel_open()
            && !game.driver.ui.inventory.open
            && !game.driver.ui.settings.autopause
            && !matches!(
                game.driver.ui.map.mode,
                MapMode::Fullscreen | MapMode::Overlay
            )
            && game.driver.session.player.alive
        {
            game.driver.ui.toggle_inventory();
            return;
        }
        if down
            && (game.ui.screen() != AppScreen::InGame
                || game.ui.modal()
                || game.ui.active_text_field.is_some()
                || key == Escape
                || key == Pause)
        {
            let input = match key {
                ArrowUp => MenuInput::Up,
                ArrowDown => MenuInput::Down,
                Enter | NumpadEnter => MenuInput::Confirm,
                Escape | Pause => MenuInput::Back,
                _ => return,
            };
            game.ui.handle_menu_input(&mut game.driver, input);
            return;
        }
        let raw = &mut self.desktop;
        match key {
            KeyA => raw.move_left = down,
            KeyD => raw.move_right = down,
            KeyW => raw.move_up = down,
            KeyS => raw.move_down = down,
            Space => {
                raw.jump_held = down;
                raw.jump_just_pressed |= down;
            }
            _ if !down => {}
            KeyE => raw.toggle_inventory = true,
            KeyH => raw.quick_heal = true,
            KeyB => quick_buff(&mut game.driver.session),
            KeyJ => quick_mana(&mut game.driver.session),
            KeyM if game.driver.ui.settings.map_enabled => {
                let map = &mut game.driver.ui.map;
                map.set_mode(if map.mode == MapMode::Fullscreen {
                    MapMode::Minimap
                } else {
                    MapMode::Fullscreen
                });
            }
            Tab if game.driver.ui.settings.map_enabled => {
                let map = &mut game.driver.ui.map;
                map.set_mode(match map.mode {
                    MapMode::Hidden | MapMode::Fullscreen => MapMode::Minimap,
                    MapMode::Minimap => MapMode::Overlay,
                    MapMode::Overlay => MapMode::Hidden,
                });
            }
            Enter | NumpadEnter => {
                *raw = RawDesktopInput {
                    cursor_screen: raw.cursor_screen,
                    ..Default::default()
                };
                game.ui.open_chat();
            }
            _ => {
                const DIGITS: [KeyCode; 10] = [
                    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
                ];
                if let Some(i) = DIGITS.iter().position(|code| *code == key) {
                    raw.hotbar_key = Some(i as u8);
                }
            }
        }
    }

    fn mouse(&mut self, button: MouseButton, down: bool, game: &mut PlaySession) {
        self.touch_active = false;
        if down
            && matches!(button, MouseButton::Left | MouseButton::Right)
            // click prioritizes panels and delegates right-clicks in the
            // world to interact_world before driver secondary actions.
            && game.ui.click(
                &mut game.driver,
                self.desktop.cursor_screen,
                button == MouseButton::Right,
            )
        {
            self.desktop.primary_held = false;
            return;
        }
        match button {
            MouseButton::Left => {
                self.desktop.primary_held = down;
                self.desktop.primary_just_pressed |= down;
            }
            MouseButton::Right => self.desktop.secondary_just_pressed |= down,
            _ => {}
        }
    }

    fn scroll(&mut self, delta: MouseScrollDelta, game: &mut PlaySession) {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y),
            MouseScrollDelta::PixelDelta(pos) => pos.y / 40.,
        };
        let driver = &mut game.driver;
        if game.ui.scroll((self.wheel as i32).saturating_neg()) {
            self.wheel = self.wheel.fract();
            return;
        }
        if driver.ui.inventory.open && !driver.paused {
            driver
                .ui
                .inventory
                .scroll_recipes((self.wheel as i32).saturating_neg());
        } else if !driver.paused
            && !matches!(driver.ui.map.mode, MapMode::Overlay | MapMode::Fullscreen)
        {
            self.desktop.scroll_delta = self.desktop.scroll_delta.saturating_add(self.wheel as i32);
        }
        self.wheel = self.wheel.fract();
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, pos: Vec2, game: &mut PlaySession) {
        self.touch_active = true;
        let driver = &mut game.driver;
        if phase == TouchPhase::Started {
            let layout = driver.touch.layout();
            let control = game.ui.touch_enabled(true)
                && !game.ui.panel_open()
                && (layout.hit_test_button(pos).is_some() || layout.hit_test_stick(pos).is_some());
            if !control
                && !driver.ui.inventory.open
                && !matches!(driver.ui.map.mode, MapMode::Overlay | MapMode::Fullscreen)
                && game.ui.interact_world(driver, pos)
            {
                // Consume this gesture without also pressing a newly opened slot.
                return;
            }
            if driver.paused
                || !game.ui.touch_enabled(true)
                || game.ui.panel_open()
                || (!control
                    && (driver.ui.inventory.open
                        || matches!(driver.ui.map.mode, MapMode::Overlay | MapMode::Fullscreen)))
            {
                self.ui_contacts.insert(id, (pos, Instant::now()));
            }
        }
        // Keep a UI gesture captured until release, even across a stick.
        if let Some(&(start, time)) = self.ui_contacts.get(&id) {
            self.desktop.cursor_screen = pos;
            if matches!(phase, TouchPhase::Cancelled | TouchPhase::Ended) {
                self.ui_contacts.remove(&id);
                if phase == TouchPhase::Ended {
                    let pitch = (driver.viewport.height as f32 / 16.).clamp(12., 56.);
                    let delta = start - pos;
                    if delta.length_squared() < (pitch * 0.6).powi(2) {
                        game.ui
                            .click(driver, start, time.elapsed() >= Duration::from_millis(450));
                    } else if game.ui.screen() == AppScreen::Workshop {
                        game.ui.scroll((delta.y / (pitch * 2.)).round() as i32);
                    } else if driver.ui.inventory.open && !driver.paused {
                        driver
                            .ui
                            .inventory
                            .scroll_recipes((delta.x / pitch).round() as i32);
                    }
                }
            }
            return;
        }
        match phase {
            TouchPhase::Started => {
                self.contacts.insert(id, pos);
                self.taps.insert(id, pos);
            }
            TouchPhase::Moved => {
                if let Some(contact) = self.contacts.get_mut(&id) {
                    *contact = pos;
                }
            }
            TouchPhase::Ended => {
                self.contacts.remove(&id);
            }
            TouchPhase::Cancelled => {
                self.contacts.remove(&id);
                self.taps.remove(&id);
            }
        }
    }

    fn frame(&mut self, viewport: Rect) -> FrameControl {
        if self.mobile || !self.contacts.is_empty() || !self.taps.is_empty() {
            let mut samples = std::mem::take(&mut self.taps);
            samples.extend(&self.contacts);
            self.mobile = !samples.is_empty();
            return FrameControl::Mobile {
                touches: samples
                    .into_iter()
                    .map(|(id, position)| Touch { id, position })
                    .collect(),
                viewport,
            };
        }
        let raw = self.desktop;
        self.desktop = RawDesktopInput {
            move_left: raw.move_left,
            move_right: raw.move_right,
            move_up: raw.move_up,
            move_down: raw.move_down,
            jump_held: raw.jump_held,
            primary_held: raw.primary_held,
            cursor_screen: raw.cursor_screen,
            ..Default::default()
        };
        FrameControl::Desktop(raw)
    }
}

struct Display {
    surface: wgpu::Surface<'static>,
    window: Arc<Window>,
    device: wgpu::Device,
    config: wgpu::SurfaceConfiguration,
    renderer: WgpuRenderer,
    overlay: Option<RgbaImage>,
}

impl Display {
    async fn new(window: Arc<Window>, backends: wgpu::Backends) -> Result<Self, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|e| e.to_string())?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("2D renderer"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or("unsupported surface")?;
        // Sprite tints and light multipliers use display-space RGB, as does
        // the software compositor. Prefer a matching UNORM swapchain.
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
        {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        let info = adapter.get_info();
        eprintln!("GPU {:?} ({})", info.backend, info.name);
        let renderer = WgpuRenderer::new(device.clone(), queue, config.format);
        Ok(Self {
            surface,
            window,
            device,
            config,
            renderer,
            overlay: None,
        })
    }

    fn open(window: Arc<Window>) -> Result<Self, String> {
        if let Some(backends) = wgpu::Backends::from_env() {
            return pollster::block_on(Self::new(window, backends));
        }
        pollster::block_on(Self::new(window.clone(), wgpu::Backends::PRIMARY)).or_else(|primary| {
            pollster::block_on(Self::new(window, wgpu::Backends::GL))
                .map_err(|gl| format!("primary GPU backend failed ({primary}), GL failed ({gl})"))
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.config.width = size.width;
        self.config.height = size.height;
        if self.drawable() {
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn drawable(&self) -> bool {
        self.config.width > 0 && self.config.height > 0
    }

    fn present(
        &mut self,
        game: &mut PlaySession,
        mobile: bool,
        pointer: Vec2,
    ) -> Result<(), String> {
        let compiled = game
            .compile()
            .map_err(|e| format!("compiling scene: {e}"))?;
        let output = match self.surface.get_current_texture() {
            Ok(output) => output,
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(e) => return Err(format!("acquiring frame: {e}")),
        };
        let view = output.texture.create_view(&Default::default());
        self.renderer
            .present_compiled_frame(&view, &compiled, &mut game.compiler.atlas);
        let driver = &mut game.driver;
        let changed = game.ui.update(driver, mobile, pointer);
        if changed || self.overlay.is_none() {
            let v = driver.viewport;
            let overlay = self
                .overlay
                .get_or_insert_with(|| RgbaImage::new(v.width, v.height));
            if overlay.bounds() != v {
                *overlay = RgbaImage::new(v.width, v.height);
            } else {
                overlay.pixels.fill(0);
            }
            game.ui
                .render(overlay, &mut game.cache, driver)
                .map_err(|e| format!("drawing UI: {e}"))?;
            self.renderer.present_rgba_overlay(&view, overlay);
        } else {
            self.renderer.redraw_rgba_overlay(&view);
        }
        self.window.pre_present_notify();
        output.present();
        Ok(())
    }
}

enum GenerationUpdate {
    Progress(f32, String),
    Finished(io::Result<PathBuf>),
}

pub struct TerrariaApp {
    generation: Option<mpsc::Receiver<GenerationUpdate>>,
    config: PlayConfig,
    game: PlaySession,
    connection: Option<Connection>,
    display: Option<Display>,
    input: Input,
    last_step: Instant,
    audio: Option<LiveAudioOutput>,
    error: Option<String>,
}

impl TerrariaApp {
    pub fn new(config: PlayConfig) -> Result<Self, String> {
        let saves = profile(&config);
        Self::with_saves(config, saves)
    }

    fn with_saves(config: PlayConfig, saves: SaveManager) -> Result<Self, String> {
        let game = PlaySession::load(&config, saves)?;
        let connection = config
            .connect_host
            .as_ref()
            .filter(|_| game.ui.screen() != AppScreen::ContentOnboarding)
            .map(|host| Connection::start(host.clone(), String::new(), &game))
            .transpose()?;
        let now = Instant::now();
        Ok(Self {
            config,
            connection,
            generation: None,
            game,
            display: None,
            input: Input::default(),
            last_step: now,
            audio: None,
            error: None,
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Some(display) = &mut self.display {
            display.resize(size);
            if display.drawable() {
                self.game.resize(size);
                self.last_step = Instant::now();
                display.window.request_redraw();
            }
        }
    }

    fn release_input(&mut self) {
        self.input = Input::default();
        self.game.driver.touch.update(&[]);
        self.game.driver.ui.touch = self.game.driver.touch.clone();
    }

    fn entered_world(&mut self) {
        self.connection = None;
        self.release_input();
        self.last_step = Instant::now();
    }

    // Return true only when the window should close. Keeping winit out of
    // dispatch also lets the same path run without a display or audio device.
    fn handle_ui_requests(&mut self, request: PlayRequest) -> Result<bool, String> {
        let game = &mut self.game;
        let saves = &game.saves;
        match request {
            PlayRequest::NewSmallWorld => {
                let (session, header) = generated_session(WorldSize::Small);
                game.replace_world(session, header);
                self.entered_world();
            }
            PlayRequest::SaveAndQuit => {
                if (self.connection.is_none() || game.local_slot.is_some())
                    && let Err(error) = game.save(true)
                {
                    game.ui.set_screen(AppScreen::Pause);
                    game.driver.paused = true;
                    return Err(error);
                }
                game.driver.live_client = None;
                game.local_slot = None;
                game.local_world = None;
                game.player = None;
                game.ui.show_title(&mut game.driver, &game.header.name);
                game.ui.sync_saves(&game.saves);
                self.connection = None;
                self.release_input();
            }
            PlayRequest::Quit => return Ok(true),
            PlayRequest::LoadCharacterAndWorld {
                player_path,
                world_path,
            } => {
                game.load_pair(player_path, world_path)?;
                self.entered_world();
            }
            PlayRequest::CreateCharacter(req) => {
                let path = saves.create_character(&req).map_err(|e| e.to_string())?;
                game.ui.sync_saves(saves);
                let menu = &mut game.ui.menu;
                menu.selected_character = Some(
                    menu.characters
                        .iter()
                        .position(|c| Path::new(&c.path_hint) == path)
                        .ok_or("Created character could not be listed")?,
                );
                let next = if menu.multiplayer_mode == Some(MultiplayerMode::JoinViaIp) {
                    AppScreen::MultiplayerConnect
                } else {
                    AppScreen::WorldSelect
                };
                game.ui.set_screen(next);
                game.driver.paused = true;
            }
            PlayRequest::CreateWorld(req) => {
                game.ui.menu.world_gen.world_name.clone_from(&req.name);
                game.ui.menu.world_gen.seed.clone_from(&req.seed);
                game.ui.menu.world_gen.update(0., "", 0.);
                let saves = saves.clone();
                let (tx, rx) = mpsc::channel();
                thread::Builder::new()
                    .name("world-generation".into())
                    .spawn(move || {
                        let result = saves.create_world_with_progress(&req, |p, step| {
                            let _ = tx.send(GenerationUpdate::Progress(p, step.to_owned()));
                        });
                        let _ = tx.send(GenerationUpdate::Finished(result));
                    })
                    .map_err(|e| e.to_string())?;
                self.generation = Some(rx);
                game.ui.set_screen(AppScreen::WorldGenProgress);
                game.driver.paused = true;
            }
            PlayRequest::DeleteCharacter(path) => {
                let result = saves.delete_player(&path);
                game.ui.sync_saves(saves);
                result.map_err(|e| e.to_string())?;
            }
            PlayRequest::DeleteWorld(path) => {
                let result = saves.delete_world(&path);
                game.ui.sync_saves(saves);
                result.map_err(|e| e.to_string())?;
            }
            PlayRequest::Rename { save, name } => {
                let result = match save {
                    SaveTarget::Character(path) => saves.rename_player(Path::new(&path), &name),
                    SaveTarget::World(path) => saves.rename_world(Path::new(&path), &name),
                };
                game.ui.sync_saves(saves);
                result.map_err(|e| e.to_string())?;
            }
            PlayRequest::ToggleFavorite(path) => {
                let result = saves.toggle_favorite(&path);
                game.ui.sync_saves(saves);
                result.map_err(|e| e.to_string())?;
            }
            PlayRequest::CheckContent(path) => {
                let validation = save_manager::validate_content_dir(&path);
                game.ui.menu.onboarding.selected_path = Some(path.clone());
                if !validation.valid {
                    game.ui.set_screen(AppScreen::ContentOnboarding);
                    return Err(format!("Missing {}", validation.missing.join(", ")));
                }
                self.config.content_dir = path;
                game.cache = TextureCache::new(&self.config.content_dir);
                load_bindings(&mut game.driver, &self.config.content_dir);
                game.ui.show_title(&mut game.driver, &game.header.name);
                game.ui.sync_saves(saves);
            }
            PlayRequest::ConnectMultiplayer {
                host,
                port,
                password,
            } => {
                let address = if host.parse::<std::net::Ipv6Addr>().is_ok() {
                    format!("[{host}]:{port}")
                } else {
                    format!("{host}:{port}")
                };
                if let Some(path) = game.ui.selected_player_path() {
                    game.player = Some(load_player_file(path)?);
                }
                self.connection = Some(Connection::start(address, password, game)?);
                game.driver.live_client = None;
                game.local_slot = None;
                game.local_world = None;
                game.ui.set_screen(AppScreen::MultiplayerConnect);
                game.ui.menu.multiplayer_mode = Some(MultiplayerMode::JoinViaIp);
                game.ui.menu.multiplayer.host = host;
                game.ui.menu.multiplayer.port = port;
                game.ui.menu.multiplayer.status_message = "Connecting...".into();
                game.driver.paused = true;
                self.release_input();
            }
            PlayRequest::ToggleMod(index) => {
                let enabled = game
                    .mods
                    .toggle_mod_at(index)
                    .ok_or("Mod no longer available")?;
                let name = &game.mods.manager.mods[index].package.manifest.name;
                game.refresh_mods(format!(
                    "{name} {}",
                    if enabled { "enabled" } else { "disabled" }
                ));
            }
            PlayRequest::MoveModPriority { index, delta } => {
                if !game.mods.move_mod_priority(index, delta) {
                    return Err("Cannot move mod beyond the load order".into());
                }
                let target = index
                    .saturating_add_signed(delta as isize)
                    .min(game.mods.manager.mods.len() - 1);
                if game.ui.screen() == AppScreen::Workshop {
                    game.ui.menu.selection = target + 2;
                }
                let name = &game.mods.manager.mods[target].package.manifest.name;
                game.refresh_mods(format!("{name} moved to #{}", target + 1));
            }
            PlayRequest::ReloadMods => {
                let report = game.mods.reload();
                game.refresh_mods(format!("Mods reloaded ({} enabled)", report.mods_enabled));
            }
            PlayRequest::SendChat(text) => {
                let mut chat = Vec::new();
                let handled =
                    game.mods
                        .try_chat_command(&text, &mut game.driver.session, &mut chat);
                game.push_mod_chat(chat);
                if handled {
                    return Ok(false);
                }
                if let Some(client) = &mut game.driver.live_client {
                    client.send_chat_message(&text).map_err(|e| e.to_string())?;
                }
                game.ui.push_chat(text, Color::WHITE);
            }
            PlayRequest::ApplyAudioVolumes { master, music, sfx } => {
                let mut mixer = game.driver.mixer();
                mixer.set_master_volume(master);
                mixer.set_music_volume(music);
                mixer.set_sfx_volume(sfx);
            }
        }
        Ok(false)
    }

    fn poll_generation(&mut self) {
        let Some(updates) = &self.generation else {
            return;
        };
        let result = loop {
            match updates.try_recv() {
                Ok(GenerationUpdate::Progress(p, step)) => {
                    self.game.ui.menu.world_gen.update(p, step, 0.)
                }
                Ok(GenerationUpdate::Finished(result)) => break result.map_err(|e| e.to_string()),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    break Err("World generation stopped".into());
                }
            }
        };
        self.generation = None;
        let player_path = self.game.ui.selected_player_path();
        match result.and_then(|path| self.game.load_pair(player_path, path)) {
            Ok(()) => self.entered_world(),
            Err(error) => {
                self.game.ui.sync_saves(&self.game.saves);
                self.game.ui.menu.finish_generation(Err(error));
            }
        }
    }

    fn disconnect(&mut self, error: String) {
        self.connection = None;
        let game = &mut self.game;
        if game.local_slot.is_some()
            && let Err(save_error) = game.save(false)
        {
            game.driver.live_client = None;
            game.driver.paused = true;
            game.ui.set_screen(AppScreen::Pause);
            game.ui.menu.last_error = Some(format!("{error}. {save_error}"));
            self.release_input();
            return;
        }
        game.driver.live_client = None;
        game.local_slot = None;
        game.driver.paused = true;
        game.ui.set_screen(AppScreen::MultiplayerConnect);
        game.ui.menu.multiplayer_mode = Some(MultiplayerMode::JoinViaIp);
        game.ui.menu.finish_connection(Err(error));
        self.release_input();
    }

    fn redraw(&mut self) -> Result<(), String> {
        self.poll_generation();
        if let Some(connection) = &self.connection
            && let Err(error) = connection.receive(&mut self.game)
        {
            self.disconnect(error);
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_step).as_secs_f32();
        let driver = &mut self.game.driver;
        // OS redraws (especially a resize) can arrive before a simulation
        // tick. Do not consume a press until the driver can act on it.
        if self.connection.is_some() && driver.live_client.is_none() {
            self.last_step = now;
        } else if dt + driver.accumulator + STEP_TOLERANCE >= FIXED_DT {
            self.game.advance(dt, &mut self.input);
            self.last_step = now;
        }
        let driver = &mut self.game.driver;
        // The UI state has already applied toggle intents in step_frame.
        driver.ui.take_commands();
        if let Some(connection) = &self.connection
            && let Err(error) = connection.send(driver)
        {
            self.disconnect(error);
        }
        let Some(display) = self.display.as_mut().filter(|d| d.drawable()) else {
            return Ok(());
        };
        display.present(
            &mut self.game,
            cfg!(target_os = "android") || self.input.touch_active,
            self.input.desktop.cursor_screen,
        )
    }

    fn fail(&mut self, events: &ActiveEventLoop, message: String) {
        self.error = Some(message);
        events.exit();
    }
}

impl ApplicationHandler for TerrariaApp {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.display.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title(&self.config.title)
            .with_inner_size(PhysicalSize::new(self.config.width, self.config.height));
        let display = events
            .create_window(attributes)
            .map_err(|e| e.to_string())
            .and_then(|window| Display::open(Arc::new(window)));
        match display {
            Ok(display) => {
                let size = display.window.inner_size();
                self.audio = LiveAudioOutput::try_start(self.game.driver.audio.clone())
                    .map_err(|error| eprintln!("Audio unavailable, continuing silently: {error}"))
                    .ok();
                self.display = Some(display);
                self.resize(size);
            }
            Err(e) => self.fail(events, e),
        }
    }

    fn suspended(&mut self, _events: &ActiveEventLoop) {
        // Android invalidates the native window as soon as this callback returns.
        self.display = None;
        self.audio = None;
        self.release_input();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.display.as_ref().is_none_or(|d| d.window.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => events.exit(),
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::Focused(false) => self.release_input(),
            WindowEvent::KeyboardInput { event, .. } => self.input.keyboard(
                event.physical_key,
                event.text.as_deref(),
                event.state.is_pressed(),
                event.repeat,
                &mut self.game,
            ),
            WindowEvent::CursorMoved { position, .. } => {
                self.input.desktop.cursor_screen = Vec2::new(position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.input.mouse(button, state.is_pressed(), &mut self.game)
            }
            WindowEvent::MouseWheel { delta, .. } => self.input.scroll(delta, &mut self.game),
            WindowEvent::Touch(touch) => self.input.touch(
                touch.id,
                touch.phase,
                Vec2::new(touch.location.x as f32, touch.location.y as f32),
                &mut self.game,
            ),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw() {
                    self.fail(events, e);
                }
            }
            _ => {}
        }
        if let Some(request) = self.game.ui.take_request() {
            match self.handle_ui_requests(request) {
                Ok(true) => events.exit(),
                Ok(false) => {}
                Err(error) => {
                    if self.game.ui.screen() == AppScreen::WorldGenProgress {
                        self.game.ui.menu.finish_generation(Err(error));
                    } else {
                        self.game.ui.menu.last_error = Some(error);
                    }
                }
            }
        }
        // Backing out during a join must also cancel the pending worker.
        if self.connection.is_some()
            && self.game.local_slot.is_none()
            && !matches!(
                self.game.ui.screen(),
                AppScreen::MultiplayerConnect | AppScreen::InGame
            )
        {
            self.connection = None;
        }
    }

    fn exiting(&mut self, _events: &ActiveEventLoop) {
        // SaveAndQuit has already saved and returned the menu to Title.
        if self.error.is_none()
            && matches!(self.game.ui.screen(), AppScreen::InGame | AppScreen::Pause)
            && (self.connection.is_none() || self.game.driver.live_client.is_some())
            && let Err(error) = self.game.save(false)
        {
            self.error = Some(error);
        }
        self.connection = None;
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(display) = self.display.as_ref().filter(|d| d.drawable()) else {
            events.set_control_flow(ControlFlow::Wait);
            return;
        };
        // FIFO presentation follows the display refresh rate. Keep simulation
        // fixed at 60 Hz, including on high-refresh displays.
        display.window.request_redraw();
        events.set_control_flow(ControlFlow::Poll);
    }
}

fn run(event_loop: EventLoop<()>, config: PlayConfig) -> Result<(), String> {
    let mut app = TerrariaApp::new(config)?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop(config: PlayConfig) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    run(event_loop, config)
}

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub fn android_main(app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    let roots = [app.external_data_path(), app.internal_data_path()];
    let Some(root) = roots
        .iter()
        .flatten()
        .find(|p| save_manager::validate_content_dir(&p.join("Content")).valid)
        .or_else(|| roots.iter().flatten().next())
    else {
        eprintln!("No application storage directory");
        return;
    };
    let mut config = PlayConfig::new(root.join("Content"));
    for (name, slot) in [
        ("world.wld", &mut config.world_path),
        ("player.plr", &mut config.player_path),
        ("catalog.trcat", &mut config.catalog_path),
        ("recipes.trrec", &mut config.recipes_path),
    ] {
        let path = root.join(name);
        if path.is_file() {
            *slot = Some(path);
        }
    }
    config.start_in_menu = config.world_path.is_none();
    let result = EventLoop::builder()
        .with_android_app(app)
        .build()
        .map_err(|e| e.to_string())
        .and_then(|events| run(events, config));
    if let Err(e) = result {
        eprintln!("tr-app: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tr_format::player::Stats;
    use tr_protocol::multiplayer_sync::{
        CombatTextNumber, CombatTextString, NetModuleChat, NpcUpdate, SyncPacket,
    };
    use tr_protocol::packet::{NetworkText, TileSection};
    use tr_ui::menus::{CharacterCreateState, WorldCreateState};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("tr-gpu-shell-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            fs::create_dir(path.join("Images")).unwrap();
            fs::create_dir(path.join("Sounds")).unwrap();
            for file in [
                "Images/Tiles_0.xnb",
                "Images/Wall_1.xnb",
                "Images/Inventory_Back.xnb",
                "Sounds/test.xnb",
                "Wave Bank.xwb",
            ] {
                fs::write(path.join(file), []).unwrap();
            }
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Scratch {
        fn app(&self) -> TerrariaApp {
            let mut config = PlayConfig::new(self.0.clone());
            config.start_in_menu = true;
            TerrariaApp::with_saves(config, SaveManager::from_root(&self.0)).unwrap()
        }
    }

    #[test]
    fn create_character_favorite_rename_and_delete_refresh_lists() {
        let dir = Scratch::new("character");
        let mut app = dir.app();
        for name in ["Zed", "Ada"] {
            app.handle_ui_requests(PlayRequest::CreateCharacter(CharacterCreateState {
                name: name.into(),
                ..Default::default()
            }))
            .unwrap();
        }
        assert_eq!(app.game.ui.screen(), AppScreen::WorldSelect);
        let player = app.game.ui.selected_player_path().unwrap();
        assert_eq!(SaveManager::load_player(&player).unwrap().name, "Ada");
        app.handle_ui_requests(PlayRequest::ToggleFavorite(player.clone()))
            .unwrap();
        assert!(app.game.ui.menu.characters[0].favorite);
        assert!(dir.app().game.ui.menu.characters[0].favorite);
        app.handle_ui_requests(PlayRequest::Rename {
            save: SaveTarget::Character(player.to_string_lossy().into_owned()),
            name: "Bea".into(),
        })
        .unwrap();
        let renamed = &app.game.ui.menu.characters[0];
        assert_eq!(renamed.name, "Bea");
        app.handle_ui_requests(PlayRequest::DeleteCharacter(
            renamed.path_hint.clone().into(),
        ))
        .unwrap();
        assert_eq!(app.game.ui.menu.characters.len(), 1);
        assert_eq!(app.game.ui.menu.characters[0].name, "Zed");
    }

    #[test]
    fn create_world_save_and_quit_reload_and_delete() {
        let dir = Scratch::new("world");
        let mut app = dir.app();
        app.handle_ui_requests(PlayRequest::CreateCharacter(CharacterCreateState {
            name: "Hero".into(),
            ..Default::default()
        }))
        .unwrap();
        let player_path = app.game.ui.selected_player_path().unwrap();
        app.handle_ui_requests(PlayRequest::CreateWorld(WorldCreateState {
            name: "Test world".into(),
            seed: "123".into(),
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(app.game.ui.screen(), AppScreen::WorldGenProgress);
        let deadline = Instant::now() + Duration::from_secs(120);
        while app.generation.is_some() {
            app.poll_generation();
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            app.game.ui.screen(),
            AppScreen::InGame,
            "{:?}",
            app.game.ui.menu.last_error
        );
        assert!(!app.game.driver.paused);
        assert_eq!(app.game.ui.menu.worlds.len(), 1);
        assert_eq!(app.game.driver.session.world.width(), 4200);
        assert_eq!(app.game.player.as_ref().unwrap().0, player_path);
        let world_path = app.game.local_world.as_ref().unwrap().0.clone();
        app.game.driver.session.events.time = 345.;
        app.game.driver.session.player.vitals.life = 79;
        assert!(!app.handle_ui_requests(PlayRequest::SaveAndQuit).unwrap());
        assert_eq!(app.game.ui.screen(), AppScreen::MainMenu);
        assert!(app.game.driver.paused);
        assert_eq!(
            SaveManager::load_player(&player_path).unwrap().stats.life,
            79
        );
        assert_eq!(
            SaveManager::load_world(&world_path).unwrap().header.time,
            345.
        );
        app.handle_ui_requests(PlayRequest::ToggleFavorite(world_path.clone()))
            .unwrap();
        assert!(app.game.ui.menu.worlds[0].favorite);
        app.handle_ui_requests(PlayRequest::DeleteWorld(world_path.clone()))
            .unwrap();
        assert!(!world_path.exists());
        assert!(app.game.ui.menu.worlds.is_empty());
        assert!(app.handle_ui_requests(PlayRequest::Quit).unwrap());
    }

    #[test]
    fn missing_content_blocks_join_and_can_be_rechecked() {
        let dir = Scratch::new("onboarding");
        let mut config = PlayConfig::new(dir.0.join("missing"));
        config.connect_host = Some("127.0.0.1:7777".into());
        let mut app = TerrariaApp::with_saves(config, SaveManager::from_root(&dir.0)).unwrap();
        assert_eq!(app.game.ui.screen(), AppScreen::ContentOnboarding);
        assert!(app.game.driver.paused && app.connection.is_none());
        app.game.compile().unwrap();
        app.handle_ui_requests(PlayRequest::CheckContent(dir.0.clone()))
            .unwrap();
        assert_eq!(app.game.ui.screen(), AppScreen::MainMenu);
        assert_eq!(app.game.cache.content_dir(), dir.0);
    }

    #[test]
    fn full_catalog_uses_only_unreferenced_air_records_in_the_session_copy() {
        use tr_core::{ITEM_COUNT, ItemId};
        use tr_sim::catalog::ItemDef;
        let dir = Scratch::new("dense-catalog");
        let mut catalog = GameCatalog::starter_vanilla();
        let template = catalog.items[0];
        // The same definition at every ID except one distinct record.
        catalog.items = (0..ITEM_COUNT)
            .map(|i| ItemDef {
                id: ItemId::new(i as u16).unwrap(),
                damage: if i == 1 { 1024 } else { 0 },
                ..template
            })
            .collect();
        let mut config = PlayConfig::new(dir.0.clone());
        config.start_in_menu = true;
        let path = dir.0.join("catalog.trcat");
        fs::write(&path, catalog.to_bytes()).unwrap();
        config.catalog_path = Some(path.clone());
        let game = PlaySession::load(&config, SaveManager::from_root(&dir.0)).unwrap();
        assert_eq!(game.mods.report().items_injected, 5);
        let active = game.driver.session.catalog().unwrap();
        assert_eq!(active.items.len(), ITEM_COUNT);
        assert_eq!(active.items[1], catalog.items[1]);
        for stack in game.driver.session.player.inventory.slots.iter().flatten() {
            assert_eq!(active.item(stack.item_id), catalog.item(stack.item_id));
        }
        assert_eq!(game.base_catalog.as_ref(), Some(&catalog));
        assert_eq!(fs::read(path).unwrap(), catalog.to_bytes());
    }

    #[test]
    fn workshop_changes_persist_and_world_replacement_runs_enabled_hooks_in_order() {
        let dir = Scratch::new("workshop");
        let mut app = dir.app();
        let base = app.game.base_recipes.len();
        assert_eq!(app.game.driver.session.recipes.len(), base + 3);
        assert_eq!(app.game.ui.chat.messages.len(), 2);
        assert!(app.game.ui.chat.messages[0].text.contains("VeinMiner"));
        app.game.ui.set_screen(AppScreen::Workshop);
        app.handle_ui_requests(PlayRequest::MoveModPriority {
            index: 1,
            delta: -1,
        })
        .unwrap();
        assert!(
            app.game.ui.menu.workshop.packs()[0]
                .name
                .starts_with("Starlight")
        );
        app.handle_ui_requests(PlayRequest::ToggleMod(0)).unwrap();
        app.handle_ui_requests(PlayRequest::ReloadMods).unwrap();
        assert!(!app.game.ui.menu.workshop.packs()[0].enabled);
        assert_eq!(app.game.ui.workshop.wasm_active, 1);
        assert_eq!(app.game.driver.session.recipes.len(), base);
        assert!(
            app.game
                .ui
                .chat
                .messages
                .last()
                .unwrap()
                .text
                .contains("reloaded")
        );
        app.handle_ui_requests(PlayRequest::SendChat("/starlight".into()))
            .unwrap();
        assert_eq!(app.game.ui.chat.messages.last().unwrap().text, "/starlight");
        app.handle_ui_requests(PlayRequest::ToggleMod(0)).unwrap();
        let session =
            GameSession::from_tiles(WorldTiles::new(100, 80), IVec2::new(50, 32), 36, 48, 70);
        app.game.replace_world(session, app.game.header.clone());
        assert_eq!(app.game.driver.session.recipes.len(), base + 3);
        assert_eq!(app.game.ui.workshop.wasm_active, 2);
        let chat = &app.game.ui.chat.messages;
        assert_eq!(chat.len(), 2);
        assert!(chat[0].text.contains("Starlight"));
        assert!(chat[1].text.contains("VeinMiner"));
    }

    #[test]
    fn local_starlight_chat_grants_items_buff_and_colored_reply_then_fires_on_use() {
        let dir = Scratch::new("starlight");
        let mut app = dir.app();
        let game = &mut app.game;
        game.ui.set_screen(AppScreen::InGame);
        game.driver.paused = false;
        let before = game.ui.chat.messages.len();
        app.input.key(KeyCode::Enter, true, game);
        app.input.keyboard(
            PhysicalKey::Code(KeyCode::Slash),
            Some("/starlight"),
            true,
            false,
            game,
        );
        app.input.key(KeyCode::Enter, true, game);
        let request = game.ui.take_request().unwrap();
        assert_eq!(request, PlayRequest::SendChat("/starlight".into()));
        app.handle_ui_requests(request).unwrap();
        let game = &mut app.game;
        assert_eq!(game.ui.chat.messages.len(), before + 1);
        let reply = &game.ui.chat.messages[before];
        assert!(reply.text.contains("Starlight Greatsword"));
        assert_eq!(reply.color, Color::rgb(100, 255, 210));
        let player = &mut game.driver.session.player;
        let sword = game.mods.item_id(10_000).unwrap();
        assert_eq!(player.inventory.count_item(sword), 1);
        assert_eq!(
            player
                .inventory
                .count_item(game.mods.item_id(10_004).unwrap()),
            5
        );
        assert_eq!(
            player
                .buffs
                .remaining_ticks(tr_core::BuffId::new(5).unwrap()),
            Some(18_000)
        );
        let slot = player
            .inventory
            .slots
            .iter()
            .position(|s| s.is_some_and(|s| s.item_id == sword))
            .unwrap();
        player.inventory.select_hotbar(slot);
        app.input.desktop.primary_held = true;
        game.advance(3. * FIXED_DT, &mut app.input);
        assert_eq!(game.driver.session.tick, 3);
        assert_eq!(game.mods.sound_requests, [1]);
        assert_eq!(game.driver.session.projectiles.active_count(), 3);
    }

    #[test]
    fn mining_and_npc_death_dispatch_once_from_gameplay() {
        let dir = Scratch::new("mod-events");
        let mut app = dir.app();
        let game = &mut app.game;
        game.ui.set_screen(AppScreen::InGame);
        game.driver.paused = false;
        let ore = tr_core::TileId::new(7).unwrap();
        let pos = IVec2::new(53, 31);
        let neighbor = IVec2::new(54, 31);
        for p in [pos, neighbor] {
            game.driver.session.world.set_tile(p, ore);
        }
        app.input.desktop.cursor_screen = game
            .driver
            .camera
            .world_to_screen(Vec2::new(53.5 * 16., 31.5 * 16.));
        app.input.desktop.primary_just_pressed = true;
        game.advance(FIXED_DT, &mut app.input);
        assert_eq!(game.driver.session.world.get(pos).unwrap().active, None);
        assert_eq!(
            game.driver.session.world.get(neighbor).unwrap().active,
            None
        );

        let session = &mut game.driver.session;
        let mut npc = Npc::new(
            vanilla_template(NpcId::new(4).unwrap()),
            player_center(session),
        );
        npc.life = 1;
        npc.defense = 0;
        npc.width = 16.;
        npc.height = 16.;
        session.npcs.spawn(npc).unwrap();
        session.player.inventory.select_hotbar(2);
        app.input.desktop.secondary_just_pressed = true;
        game.advance(3. * FIXED_DT, &mut app.input);
        assert_eq!(
            game.ui
                .chat
                .messages
                .iter()
                .filter(|l| l.text.contains("blessing dropped"))
                .count(),
            1
        );
    }

    #[test]
    fn wasm_observes_each_catch_up_tick_and_none_while_paused() {
        use tr_mod::wasm_vm::{
            CodeBuilder,
            ValType::{I32, I64},
            WasmBuilder,
        };
        let dir = Scratch::new("mod-ticks");
        let mut app = dir.app();
        let path = app.game.saves.mods_dir().join("counter");
        fs::create_dir(&path).unwrap();
        let mut wasm = WasmBuilder::new();
        let get_tick = wasm.add_type([], [I64]);
        let tick = wasm.add_import_func("tr_mod", "tr_world_tick", get_tick);
        let give_item = wasm.add_type([I32, I32], []);
        let give = wasm.add_import_func("tr_mod", "tr_give_item", give_item);
        let hook = wasm.add_type([], []);
        wasm.add_func(
            hook,
            [],
            CodeBuilder::new()
                .i32_const(75)
                .call(tick)
                .i32_wrap_i64()
                .call(give),
            "on_tick",
        );
        fs::write(
            path.join("mod.json"),
            r#"{"id":"counter","wasm_entry":"counter.wasm"}"#,
        )
        .unwrap();
        fs::write(path.join("counter.wasm"), wasm.finish()).unwrap();
        app.handle_ui_requests(PlayRequest::ReloadMods).unwrap();
        let game = &mut app.game;
        assert_eq!(game.ui.workshop.wasm_active, 3);
        game.advance(3. * FIXED_DT, &mut app.input);
        assert_eq!(game.driver.session.tick, 0);
        game.ui.set_screen(AppScreen::InGame);
        game.driver.paused = false;
        game.advance(3.5 * FIXED_DT, &mut app.input);
        let stars = tr_core::ItemId::new(75).unwrap();
        assert_eq!(
            game.driver.session.player.inventory.count_item(stars),
            1 + 2 + 3
        );
        game.advance(0.5 * FIXED_DT, &mut app.input);
        assert_eq!(game.driver.session.player.inventory.count_item(stars), 10);
    }

    #[test]
    fn send_chat_text_focus_hotkeys_and_audio_gains() {
        use KeyCode::*;
        let dir = Scratch::new("chat");
        let mut app = dir.app();
        let welcome = app.game.ui.chat.messages.len();
        app.handle_ui_requests(PlayRequest::SendChat("hello".into()))
            .unwrap();
        assert_eq!(app.game.ui.chat.messages[welcome].text, "hello");
        app.handle_ui_requests(PlayRequest::ApplyAudioVolumes {
            master: 0.8,
            music: 0.25,
            sfx: 0.4,
        })
        .unwrap();
        let game = &mut app.game;
        {
            let mixer = game.driver.mixer();
            assert_eq!(
                (
                    mixer.master_volume(),
                    mixer.music_volume(),
                    mixer.sfx_volume()
                ),
                (0.8, 0.25, 0.4)
            );
        }
        game.ui.set_screen(AppScreen::InGame);
        game.driver.paused = false;
        let input = &mut app.input;
        input.key(Enter, true, game);
        input.keyboard(PhysicalKey::Code(KeyM), Some("m星x"), true, false, game);
        input.keyboard(
            PhysicalKey::Code(Backspace),
            Some("\u{8}"),
            true,
            true,
            game,
        );
        input.keyboard(PhysicalKey::Code(Enter), Some("\r"), true, false, game);
        assert_eq!(game.ui.chat.messages[welcome + 1].text, "m星");
        assert!(!game.ui.chat.open);
        assert_ne!(game.driver.ui.map.mode, MapMode::Fullscreen);
        input.key(KeyM, true, game);
        assert_eq!(game.driver.ui.map.mode, MapMode::Fullscreen);
        input.key(Escape, true, game);
        assert_eq!(game.driver.ui.map.mode, MapMode::Minimap);
        input.key(Escape, true, game);
        assert!(game.driver.ui.inventory.open);
        input.key(Escape, true, game);
        assert!(!game.driver.ui.inventory.open);
        game.driver.ui.settings.autopause = true;
        input.key(Escape, true, game);
        assert_eq!(game.ui.screen(), AppScreen::Pause);
        input.key(Escape, true, game);
        assert_eq!(game.ui.screen(), AppScreen::InGame);
        input.key(Tab, true, game);
        assert_eq!(game.driver.ui.map.mode, MapMode::Overlay);
        let session = &mut game.driver.session;
        session.player.vitals.mana = 0;
        for (i, id) in [110, 292, 289].into_iter().enumerate() {
            session.player.inventory.slots[i] =
                Some(ItemStack::new(tr_core::ItemId::new(id).unwrap(), 2, 30));
        }
        input.key(KeyJ, true, game);
        input.key(KeyB, true, game);
        input.key(KeyB, true, game);
        assert!(game.driver.session.player.vitals.mana > 0);
        assert_eq!(game.driver.session.player.buffs.len(), 3);
        assert_eq!(
            game.driver.session.player.inventory.slots[1].unwrap().stack,
            1
        );
        input.key(KeyH, true, game);
        assert!(input.desktop.quick_heal);
    }

    #[test]
    fn menu_chest_and_encrypted_saves_use_original_paths() {
        use KeyCode::*;
        let dir = Scratch::new("menu");
        let mut config = PlayConfig::new(dir.0.clone());
        let world_path = dir.0.join("World.v1.wld");
        let player_path = dir.0.join("Hero.plr");
        let mut world = generated_template(
            &WorldHeader {
                name: "Cabin".into(),
                width: 100,
                height: 80,
                spawn: [50, 32],
                surface: 36.,
                rock_layer: 48.,
                ..Default::default()
            },
            None,
        );
        world.chests.push(Chest {
            name: "Test".into(),
            x: 52,
            y: 31,
            slots: vec![ChestSlot {
                item_id: 8,
                stack: 3,
                prefix: 0,
            }],
        });
        let original = world.encode().unwrap();
        fs::write(&world_path, &original).unwrap();
        let player = PlayerFile {
            name: "Hero".into(),
            stats: Stats {
                life: 82,
                max_life: 100,
                mana: 20,
                max_mana: 20,
                ..Default::default()
            },
            raw_tail: vec![9, 8, 7],
            ..Default::default()
        };
        fs::write(&player_path, player.encode().unwrap()).unwrap();
        config.world_path = Some(world_path.clone());
        config.player_path = Some(player_path.clone());
        config.start_in_menu = true;
        let mut game = PlaySession::load(&config, profile(&config)).unwrap();
        assert_eq!(game.ui.screen(), AppScreen::MainMenu);
        assert!(game.driver.paused);
        let mut input = Input::default();
        for key in [ArrowDown, ArrowUp, Enter, Enter, Enter] {
            input.key(key, true, &mut game);
        }
        let Some(PlayRequest::LoadCharacterAndWorld {
            player_path: chosen,
            world_path: world,
        }) = game.ui.take_request()
        else {
            panic!("missing load request")
        };
        game.load_pair(chosen, world).unwrap();
        assert!(!game.driver.paused);
        assert_eq!(game.driver.session.player.vitals.life, 82);
        let target = game
            .driver
            .camera
            .world_to_screen(Vec2::new(53. * 16., 32. * 16.));
        input.desktop.cursor_screen = target;
        input.mouse(MouseButton::Right, true, &mut game);
        assert!(game.ui.panel_open());
        assert!(!input.desktop.secondary_just_pressed);
        input.key(Escape, true, &mut game);
        assert!(!game.ui.panel_open());
        input.touch(1, TouchPhase::Started, target, &mut game);
        input.touch(1, TouchPhase::Ended, target, &mut game);
        assert!(game.ui.panel_open());
        game.ui.update(&mut game.driver, true, target);
        input.desktop.cursor_screen = Vec2::new(42., 456.);
        input.mouse(MouseButton::Left, true, &mut game);
        assert!(game.driver.session.chests[0].items[0].is_none());
        for key in [Escape, Pause, ArrowDown, Enter] {
            input.key(key, true, &mut game);
        }
        assert_eq!(game.ui.take_request(), Some(PlayRequest::SaveAndQuit));
        game.driver.session.events.time = 123.;
        game.save(true).unwrap();
        let saved = save_manager::load_world(&world_path).unwrap();
        assert_eq!(saved.header.time, 123.);
        assert_eq!(saved.chests[0].slots, [ChestSlot::default()]);
        assert_eq!(fs::read(dir.0.join("World.v1.wld.bak")).unwrap(), original);
        let saved_player = save_manager::load_player(&player_path).unwrap();
        assert_eq!(saved_player.inventory[0].stack, 3);
        assert_eq!(saved_player.raw_tail, player.raw_tail);

        let (session, header) = generated_session(WorldSize::Custom {
            width: 256,
            height: 128,
        });
        game.replace_world(session, header);
        assert!(!game.driver.paused);
        assert_eq!(game.driver.tick_count, 0);
        assert_eq!(game.driver.ui.map.world_width, 256);
        game.save(false).unwrap();
        assert_eq!(save_manager::load_world(&world_path).unwrap(), saved);
    }

    fn read_packet(stream: &mut TcpStream) -> Message {
        let mut length = [0; 2];
        stream.read_exact(&mut length).unwrap();
        let mut frame = length.to_vec();
        frame.resize(u16::from_le_bytes(length).into(), 0);
        stream.read_exact(&mut frame[2..]).unwrap();
        Message::decode(decode_frame(&frame).unwrap().unwrap().0).unwrap()
    }

    #[test]
    fn live_worker_keeps_sending_while_a_frame_is_fragmented() {
        let dir = Scratch::new("live");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut config = PlayConfig::new(dir.0.clone());
        config.connect_host = Some(listener.local_addr().unwrap().to_string());
        let mut app = TerrariaApp::with_saves(config, SaveManager::from_root(&dir.0)).unwrap();
        let (mut first, _) = listener.accept().unwrap();
        first
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        assert!(matches!(
            read_packet(&mut first),
            Message::ConnectRequest { .. }
        ));
        app.handle_ui_requests(PlayRequest::ConnectMultiplayer {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            password: "test".into(),
        })
        .unwrap();
        assert_eq!(first.read(&mut [0]).unwrap(), 0);
        let connection = app.connection.as_ref().unwrap();
        let (mut server, _) = listener.accept().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        assert_eq!(
            read_packet(&mut server),
            Message::ConnectRequest {
                version: CONNECT_VERSION.into()
            }
        );
        send_message(
            &mut server,
            Message::Raw {
                id: MessageId::new(37).unwrap(),
                payload: vec![],
            },
        )
        .unwrap();
        assert_eq!(
            read_packet(&mut server),
            Message::Raw {
                id: MessageId::new(38).unwrap(),
                payload: b"\x04test".to_vec()
            }
        );
        // A single stored DEFLATE block with one empty tile at spawn.
        let section =
            TileSection::decode(&[1, 13, 0, 242, 255, 50, 0, 0, 0, 32, 0, 0, 0, 1, 0, 1, 0, 0])
                .unwrap();
        for message in [
            Message::SetUserSlot {
                player_id: 7,
                flags: 1,
            },
            Message::WorldInfo {
                time: 120,
                time_flags: 1,
                moon_phase: 1,
                width: 120,
                height: 80,
                spawn_x: 50,
                spawn_y: 32,
                world_surface: 36,
                rock_layer: 48,
                world_id: 42,
                world_name: "Server".into(),
                game_mode: 0,
                trailing: vec![],
            },
            Message::TileSection(section),
            Message::CompleteConnectionAndSpawn,
        ] {
            send_message(&mut server, message).unwrap();
        }
        for id in [4, 16, 42, 6, 8, 12] {
            assert_eq!(read_packet(&mut server).id().get(), id);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.game.local_slot.is_none() {
            connection.receive(&mut app.game).unwrap();
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert_eq!(app.game.ui.screen(), AppScreen::InGame);
        assert!(!app.game.driver.paused);
        assert_eq!(app.game.header.name, "Server");
        assert_eq!(app.game.driver.session.world.width(), 120);
        let edit = Message::TileManipulation {
            action: 1,
            x: 51,
            y: 33,
            tile_type: 1,
            style: 0,
            trailing: vec![],
        };
        let mut frame = Vec::new();
        encode_frame(edit.id(), &edit.encode().unwrap(), &mut frame).unwrap();
        server.write_all(&frame[..1]).unwrap();
        connection.send(&mut app.game.driver).unwrap();
        assert!(matches!(
            read_packet(&mut server),
            Message::PlayerUpdate {
                player_id: 7,
                selected_item: 0,
                ..
            }
        ));
        let welcome = app.game.ui.chat.messages.len();
        app.handle_ui_requests(PlayRequest::SendChat("Hi".into()))
            .unwrap();
        let connection = app.connection.as_ref().unwrap();
        connection.send(&mut app.game.driver).unwrap();
        let chat = read_packet(&mut server);
        assert_eq!(
            SyncPacket::decode(chat.id().get(), &chat.encode().unwrap()).unwrap(),
            Some(SyncPacket::NetModuleChat(NetModuleChat::ClientToServer {
                command: "Say".into(),
                text: "Hi".into()
            }))
        );
        server.write_all(&frame[1..]).unwrap();
        let color = Color::rgb(12, 34, 56);
        let npc = NpcUpdate {
            npc_slot: 13,
            pos_x: 128.,
            pos_y: 160.,
            vel_x: 1.,
            vel_y: 0.,
            target: 7,
            flags1: 0,
            flags2: 0,
            ai: [0.; 4],
            npc_net_id: 22,
            life: Some(21),
            release_owner: None,
        };
        for packet in [
            SyncPacket::NetModuleChat(NetModuleChat::ServerToClient {
                author_player_id: 2,
                text: NetworkText::literal("Welcome"),
                color,
            }),
            SyncPacket::CombatTextNumber(CombatTextNumber {
                pos_x: 70.,
                pos_y: 80.,
                color,
                value: 42,
            }),
            SyncPacket::CombatTextString(CombatTextString {
                pos_x: 100.,
                pos_y: 120.,
                color,
                text: "Notice".into(),
            }),
            SyncPacket::NpcUpdate(npc.clone()),
        ] {
            server.write_all(&packet.encode_frame()).unwrap();
        }
        send_message(
            &mut server,
            Message::PlayerActive {
                player_id: 2,
                active: true,
            },
        )
        .unwrap();
        loop {
            connection.receive(&mut app.game).unwrap();
            if app
                .game
                .driver
                .live_client
                .as_ref()
                .unwrap()
                .player(2)
                .is_some_and(|p| p.active)
            {
                break;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert_eq!(
            app.game
                .driver
                .session
                .world
                .get(IVec2::new(51, 33))
                .unwrap()
                .active
                .unwrap()
                .get(),
            1
        );
        assert_eq!(
            app.game
                .driver
                .live_client
                .as_ref()
                .unwrap()
                .sync_state()
                .tile_edits_applied,
            1
        );
        let chat = &app.game.ui.chat.messages[welcome..];
        assert_eq!(chat.len(), 3);
        assert_eq!(chat[0].text, "Hi");
        assert_eq!(chat[1].text, "Welcome");
        assert_eq!(chat[1].color, color);
        assert_eq!(chat[2].text, "Notice");
        let session = &app.game.driver.session;
        assert_eq!(session.combat_text.active_count(), 1);
        assert_eq!(session.npcs.slots[13].life, 21);
        assert_eq!(session.npcs.slots[13].npc_id.get(), 22);
        server
            .write_all(
                &SyncPacket::NpcUpdate(NpcUpdate {
                    life: Some(0),
                    ..npc
                })
                .encode_frame(),
            )
            .unwrap();
        while app.game.driver.session.npcs.slots[13].active {
            connection.receive(&mut app.game).unwrap();
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        drop(app);
        assert_eq!(server.read(&mut [0]).unwrap(), 0);
    }
}
