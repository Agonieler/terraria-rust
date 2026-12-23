//! Shared winit event loop. Only the window and its GPU resources live for
//! one resume interval. A suspended application retains its session and cache.

use crate::{
    audio_output::{LiveAudioOutput, load_bindings},
    entity_renderer::{EntityScene, PlayerVisual},
    game_driver::{FIXED_DT, FrameControl, GameDriver, RawDesktopInput},
    gpu_scene::GpuSceneCompiler,
    live_client::{LiveClient, LiveClientConfig, RemotePlayer},
    play_ui::{PlayRequest, PlayUi, touch_layout},
    save_bridge::{apply_session_to_world, player_to_session, session_to_player, world_to_session},
    save_manager::{self, ProfilePaths},
    texture_cache::TextureCache,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tr_core::{IVec2, NpcId, Rect, TILE_COUNT, Vec2};
use tr_format::{
    player::{EquippedItem, PlayerFile},
    world::{Chest, ChestSlot, Footer, SECTIONS, TileRun, World, WorldHeader},
};
use tr_protocol::{
    frame::{decode_frame, encode_frame},
    packet::{CONNECT_VERSION, PacketMessage as Message},
};
use tr_render::{atlas::CompiledFrame, gpu::WgpuRenderer, software::RgbaImage};
use tr_sim::{
    catalog::GameCatalog,
    events::MoonPhase,
    inventory::ItemStack,
    npc::{Npc, vanilla_template},
    recipes::VanillaRecipeBook,
    session::{ChestData, GameSession},
    tiles::{TileCell, WorldTiles},
    worldgen::{EvilKind, WorldGenConfig, WorldSize, generate_world},
};
use tr_ui::{
    MapMode, Touch,
    menus::{AppScreen, MenuInput},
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

struct PlaySession {
    driver: GameDriver,
    header: WorldHeader,
    cache: TextureCache,
    compiler: GpuSceneCompiler,
    ui: PlayUi,
    local_world: Option<(PathBuf, World)>,
    player: Option<(PathBuf, PlayerFile)>,
    local_slot: Option<u8>,
    #[cfg(target_os = "android")]
    profile_root: PathBuf,
}

impl PlaySession {
    fn load(config: &PlayConfig) -> Result<Self, String> {
        config.validate()?;
        if !config.content_dir.join("Images").is_dir() {
            return Err(format!(
                "missing Images directory under {}",
                config.content_dir.display()
            ));
        }
        // Live TileSection framing needs the release-specific importance table.
        let prepared = Path::new(".local/prepared/catalog.trcat");
        let catalog = config
            .catalog_path
            .as_deref()
            .or_else(|| (config.connect_host.is_some() && prepared.is_file()).then_some(prepared))
            .map(|path| {
                GameCatalog::from_bytes(&read(path)?)
                    .map_err(|e| format!("{}: {e}", path.display()))
            })
            .transpose()?;
        let local_world = config
            .world_path
            .as_ref()
            .map(|path| {
                save_manager::load_world(path)
                    .map(|world| (path.clone(), world))
                    .map_err(|e| format!("{}: {e}", path.display()))
            })
            .transpose()?;
        let (mut session, header) = if let Some((_, world)) = &local_world {
            let mut session = world_to_session(world, catalog)?;
            if !session.world.in_bounds(session.player.spawn) {
                return Err("spawn outside world".into());
            }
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
                    session.npcs.spawn(Npc::new(template, Vec2::new(x, y)));
                }
            }
            (session, world.header.clone())
        } else if let Some(host) = &config.connect_host {
            // No local world generation or simulation during the handshake.
            let mut session =
                GameSession::from_tiles(WorldTiles::new(100, 80), IVec2::new(50, 32), 36, 48, 70);
            session.catalog = catalog;
            (
                session,
                WorldHeader {
                    name: host.clone(),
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
        let player = if let Some(path) = &config.player_path
            && path
                .try_exists()
                .map_err(|e| format!("{}: {e}", path.display()))?
        {
            let file =
                save_manager::load_player(path).map_err(|e| format!("{}: {e}", path.display()))?;
            session.player = player_to_session(&file, session.player.spawn);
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
        load_bindings(&mut driver, &config.content_dir);
        let mut ui = PlayUi::new(&driver.session);
        if config.start_in_menu {
            ui.show_title(&mut driver, &header.name);
        }
        Ok(Self {
            ui,
            player,
            local_world,
            local_slot: None,
            #[cfg(target_os = "android")]
            profile_root: config
                .content_dir
                .parent()
                .unwrap_or(Path::new("."))
                .to_owned(),
            driver,
            header,
            compiler: GpuSceneCompiler::new(),
            cache: TextureCache::new(&config.content_dir),
        })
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
            #[cfg(not(target_os = "android"))]
            let profile = ProfilePaths::default_platform();
            #[cfg(target_os = "android")]
            let profile = ProfilePaths::from_root(self.profile_root.clone());
            let path = profile
                .save_world_atomic(&world, &format!("New world-{}", self.header.seed))
                .map_err(|e| format!("saving generated world: {e}"))?;
            eprintln!("Saved {}", path.display());
        }
        if let Some((path, template)) = &self.player {
            let mut file = session_to_player(&session.player, template);
            let bag = &session.player.inventory;
            for (slot, item) in file
                .active_loadout
                .worn
                .iter_mut()
                .zip(bag.armor.iter().chain(&bag.accessories))
            {
                *slot = item.map_or_else(EquippedItem::default, |item| EquippedItem {
                    item_id: item.item_id.get().into(),
                    prefix: item.prefix.map_or(0, |id| id.get()),
                    favorite: item.favorited,
                });
            }
            // PlayerFile::encode encrypts the serialized template exactly once.
            replace_save(path, file.encode())?;
        }
        Ok(())
    }

    fn replace_world(&mut self, mut session: GameSession, header: WorldHeader) {
        let old = &mut self.driver;
        session.catalog = old.session.catalog.take();
        session.recipes = std::mem::take(&mut old.session.recipes);
        if let Some((_, file)) = &self.player {
            session.player = player_to_session(file, session.player.spawn);
        }
        let mut driver = GameDriver::with_viewport(session, old.viewport);
        driver.set_zoom(old.camera.zoom);
        driver.audio = old.audio.clone();
        driver.set_audio_bindings(*old.audio_bindings());
        driver.touch.set_layout(touch_layout(driver.viewport));
        driver.ui.touch = driver.touch.clone();
        self.ui.reset_world(&driver.session);
        self.driver = driver;
        self.header = header;
        self.compiler = GpuSceneCompiler::new();
        self.local_world = None;
        self.local_slot = None;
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

// The worker owns TCP, framing and section decompression. Transfer one full
// copy at spawn, then only the changed rectangles and player slots.
enum LiveUpdate {
    Spawn(Box<LiveClient>, u8),
    Tiles(Rect, Vec<TileCell>),
    Player(RemotePlayer),
    Time(bool, i32, u8),
}

struct Connection {
    updates: mpsc::Receiver<Result<LiveUpdate, String>>,
    outgoing: mpsc::SyncSender<Vec<Message>>,
}

impl Connection {
    fn start(host: String, game: &PlaySession) -> Result<Self, String> {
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
                if let Err(error) = live_loop(&host, client, &send, packets) {
                    let _ = send.send(Err(format!("{host}: {error}")));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { updates, outgoing })
    }

    fn send(&self, driver: &mut GameDriver) -> Result<(), String> {
        let mut packets = driver.drain_outgoing_packets();
        if packets.is_empty() {
            return Ok(());
        }
        for packet in &mut packets {
            if let Message::PlayerUpdate { selected_item, .. } = packet {
                // The wire value is a slot index. The driver supplies an item ID.
                *selected_item = driver.session.player.inventory.selected_hotbar as u8;
            }
        }
        self.outgoing
            .try_send(packets)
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
                    let title = game.ui.screen() != AppScreen::InGame;
                    game.replace_world(session, header);
                    game.local_slot = Some(slot);
                    game.driver.attach_live_client(*client);
                    if title {
                        game.ui.show_title(&mut game.driver, &game.header.name);
                    }
                    eprintln!("Joined {} as player {slot}", game.header.name);
                }
                LiveUpdate::Tiles(bounds, cells) => {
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
    client: LiveClient,
    updates: &mpsc::SyncSender<Result<LiveUpdate, String>>,
    outgoing: mpsc::Receiver<Vec<Message>>,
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
                    for packet in batch {
                        send_message(&mut socket, packet)?;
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
        client.state.chat_log.clear();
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
            LiveUpdate::Tiles(bounds, cells)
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

impl Input {
    fn key(&mut self, key: KeyCode, down: bool, game: &mut PlaySession) {
        use KeyCode::*;
        self.touch_active = false;
        if down && (game.ui.screen() != AppScreen::InGame || key == Escape) {
            let input = match key {
                ArrowUp => MenuInput::Up,
                ArrowDown => MenuInput::Down,
                Enter | NumpadEnter => MenuInput::Confirm,
                Escape => MenuInput::Back,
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
            KeyM => raw.toggle_map = true,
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

    fn scroll(&mut self, delta: MouseScrollDelta, driver: &mut GameDriver) {
        self.wheel += match delta {
            MouseScrollDelta::LineDelta(_, y) => f64::from(y),
            MouseScrollDelta::PixelDelta(pos) => pos.y / 40.,
        };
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
        if driver.paused
            || driver.ui.inventory.open
            || driver.ui.map.is_visible()
            || game.ui.touch_enabled(mobile)
        {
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
        }
        self.window.pre_present_notify();
        output.present();
        Ok(())
    }
}

pub struct TerrariaApp {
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
        let game = PlaySession::load(&config)?;
        let connection = config
            .connect_host
            .as_ref()
            .map(|host| Connection::start(host.clone(), &game))
            .transpose()?;
        let now = Instant::now();
        Ok(Self {
            config,
            connection,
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

    fn handle_request(&mut self, events: &ActiveEventLoop) {
        match self.game.ui.take_request() {
            Some(PlayRequest::NewSmallWorld) => {
                self.connection = None;
                self.release_input();
                let (session, header) = generated_session(WorldSize::Small);
                self.game.replace_world(session, header);
                self.last_step = Instant::now();
            }
            Some(PlayRequest::SaveAndQuit) => {
                // A pending connection has no world or player progress to save.
                if self.connection.is_some() && self.game.local_slot.is_none() {
                    events.exit();
                } else if let Err(error) = self.game.save(true) {
                    // Keep the session available through Play World for retry.
                    eprintln!("Save failed: {error}");
                } else {
                    events.exit();
                }
            }
            Some(PlayRequest::Quit) => events.exit(),
            None => {}
        }
    }

    fn redraw(&mut self) -> Result<(), String> {
        let Some(display) = self.display.as_mut().filter(|d| d.drawable()) else {
            return Ok(());
        };
        if let Some(connection) = &self.connection {
            connection.receive(&mut self.game)?;
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_step).as_secs_f32();
        let driver = &mut self.game.driver;
        // OS redraws (especially a resize) can arrive before a simulation
        // tick. Do not consume a press until the driver can act on it.
        if self.connection.is_some() && driver.live_client.is_none() {
            self.last_step = now;
        } else if dt + driver.accumulator >= FIXED_DT {
            driver.step_frame(dt, self.input.frame(driver.viewport));
            self.last_step = now;
        }
        if let Some(connection) = &self.connection {
            connection.send(driver)?;
        }
        // The UI state has already applied toggle intents in step_frame.
        driver.ui.take_commands();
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
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.input
                        .key(code, event.state.is_pressed(), &mut self.game);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.desktop.cursor_screen = Vec2::new(position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.input.mouse(button, state.is_pressed(), &mut self.game)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.input.scroll(delta, &mut self.game.driver)
            }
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
        self.handle_request(events);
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

    let Some(root) = [app.external_data_path(), app.internal_data_path()]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("Content/Images").is_dir())
    else {
        eprintln!("Missing Content/Images in app-private external or internal storage");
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
    use tr_protocol::packet::TileSection;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("tr-gpu-shell-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            fs::create_dir(path.join("Images")).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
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
        let mut game = PlaySession::load(&config).unwrap();
        assert_eq!(game.ui.screen(), AppScreen::Title);
        assert!(game.driver.paused);
        let mut input = Input::default();
        for key in [ArrowDown, ArrowUp, Enter, Enter] {
            input.key(key, true, &mut game);
        }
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
        input.desktop.cursor_screen = Vec2::new(48., 350.);
        input.mouse(MouseButton::Left, true, &mut game);
        assert!(game.driver.session.chests[0].items[0].is_none());
        for key in [Escape, Escape, ArrowDown, Enter] {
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
        let mut app = TerrariaApp::new(config).unwrap();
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
        server.write_all(&frame[1..]).unwrap();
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
        drop(app);
        assert_eq!(server.read(&mut [0]).unwrap(), 0);
    }
}
