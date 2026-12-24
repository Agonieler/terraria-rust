//! Desktop entry point for headless previews and optional GPU play.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use tr_app::live_client::{LiveClient, LiveClientConfig};
use tr_app::{renderer::render_world, texture_cache::TextureCache, world_bridge::WorldSnapshot};
use tr_core::{IVec2, Rect, Vec2};
use tr_format::world::{World, WorldHeader};
use tr_protocol::{
    frame::{decode_frame, encode_frame},
    packet::{CONNECT_VERSION, PacketMessage as Message},
};
use tr_render::{Camera2D, TILE_SIZE_PX, software::encode_png};
use tr_sim::catalog::GameCatalog;
use tr_sim::tiles::{WorldTiles, coating};

const USAGE: &str = "tr-app play --content-dir <Content> [--menu] [--world <wld> | --connect <host:port>] [--player <plr>] [--catalog <trcat>] [--recipes <trrec>] [--width 1280] [--height 720] [--zoom 2.0] (requires --features gpu)
tr-app render-world --content-dir <Content> --world <wld> --out <png> [--width 1280] [--height 720] [--x <tile_x>] [--y <tile_y>] [--zoom 2.0]
tr-app live-render --host <host:port> --content-dir <Content> --out <png> [--name <player>] [--width 1280] [--height 720] [--x <tile_x>] [--y <tile_y>] [--zoom 2.0] [--timeout-ms 15000]
tr-app play-demo --content-dir <Content> --world <wld> --out <png> [--catalog <trcat>] [--recipes <trrec>] [--ticks 30] [--width 1280] [--height 720] [--zoom 2.0]
tr-app ui-demo --content-dir <Content> --world <wld> --catalog <trcat> --recipes <trrec> --out <png> [--mobile] [--width 1280] [--height 720] [--zoom 2.0]
tr-app menu-demo --content-dir <Content> --world <wld> --out <png> [--mode title|shop|chest] [--width 1280] [--height 720]
tr-app screen-audit --content <Content> --world <wld> --out-dir <dir> [--catalog <trcat>] [--recipes <trrec>]
tr-app mod-verify [--world <wld>] [--catalog <trcat>] [--recipes <trrec>]
tr-app test-audio --content-dir <Content> --out <wav> [--sfx <rel_xnb>] [--music-index <idx>] [--seconds 2.0]";

type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
enum Demo {
    Play { ticks: u32 },
    Ui { mobile: bool },
    Menu(MenuMode),
    Audit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuMode {
    Title,
    Shop,
    Chest,
}

enum Source {
    Save(PathBuf),
    ModVerify {
        world: Option<PathBuf>,
        catalog: Option<PathBuf>,
        recipes: Option<PathBuf>,
    },
    Demo {
        world: PathBuf,
        catalog: Option<PathBuf>,
        recipes: Option<PathBuf>,
        mode: Demo,
    },
    Live {
        host: String,
        config: LiveClientConfig,
        timeout: Duration,
    },
}

// Recompute the remaining budget on partial reads, including fragmented frames.
struct Connection {
    socket: TcpStream,
    deadline: Instant,
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "live sync timed out"))
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.socket
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.socket.read(buf)
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket
            .set_write_timeout(Some(remaining(self.deadline)?))?;
        self.socket.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn send(stream: &mut impl Write, message: Message) -> AppResult<()> {
    let mut frame = Vec::new();
    encode_frame(message.id(), &message.encode()?, &mut frame)?;
    stream.write_all(&frame)?;
    Ok(())
}

fn receive(stream: &mut impl Read) -> AppResult<Message> {
    let mut header = [0; 2];
    stream.read_exact(&mut header)?;
    let mut frame = header.to_vec();
    frame.resize(usize::from(u16::from_le_bytes(header)).max(2), 0);
    stream.read_exact(&mut frame[2..])?;
    let (packet, _) = decode_frame(&frame)?.ok_or("incomplete server packet")?;
    Ok(Message::decode(packet)?)
}

struct LiveSnapshot {
    world: WorldSnapshot,
    packets: usize,
    sections: usize,
}

fn fetch_world(
    host: &str,
    config: LiveClientConfig,
    timeout: Duration,
    center: [Option<i32>; 2],
) -> AppResult<LiveSnapshot> {
    let data = fs::read(".local/prepared/catalog.trcat")
        .map_err(|e| format!("live tile framing requires .local/prepared/catalog.trcat: {e}"))?;
    let catalog = GameCatalog::from_bytes(&data).map_err(|e| e.to_string())?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or("timeout too large")?;
    let mut last = io::Error::other("no server address resolved");
    for address in host.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, remaining(deadline)?) {
            Ok(socket) => {
                socket.set_nodelay(true)?;
                let mut stream = Connection { socket, deadline };
                let result = sync_world(&mut stream, config, center, &catalog);
                let _ = stream.socket.shutdown(Shutdown::Both);
                return result.map_err(|e| {
                    if e.downcast_ref::<io::Error>().is_some_and(|e| {
                        matches!(
                            e.kind(),
                            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                        )
                    }) {
                        "live sync timed out".into()
                    } else {
                        e
                    }
                });
            }
            Err(e) => last = e,
        }
    }
    Err(last.into())
}

fn sync_world(
    stream: &mut (impl Read + Write),
    config: LiveClientConfig,
    center: [Option<i32>; 2],
    catalog: &GameCatalog,
) -> AppResult<LiveSnapshot> {
    let mut client = LiveClient::new(config);
    let mut header = WorldHeader::default();
    let mut has_slot = false;
    let mut expected = None;
    let mut spawn_received = false;
    let mut center_received = false;
    let mut target = IVec2::new(0, 0);
    send(
        stream,
        Message::ConnectRequest {
            version: CONNECT_VERSION.into(),
        },
    )?;
    loop {
        let message = receive(stream)?;
        // LiveClient owns the handshake. Retain extra renderer metadata from
        // WorldInfo before passing the packet to the state machine.
        match &message {
            Message::SetUserSlot { player_id, .. } => {
                if has_slot || *player_id == u8::MAX {
                    return Err("invalid player slot".into());
                }
                has_slot = true;
            }
            Message::WorldInfo {
                width,
                height,
                spawn_x,
                spawn_y,
                time,
                time_flags,
                moon_phase,
                game_mode,
                world_id,
                ..
            } => {
                if !has_slot
                    || !(1..=8400).contains(width)
                    || !(1..=2400).contains(height)
                    || !(0..*width).contains(spawn_x)
                    || !(0..*height).contains(spawn_y)
                {
                    return Err("invalid live world dimensions or spawn".into());
                }
                let state = client.state();
                if !state.tiles.is_empty()
                    && (state.tiles.width() != *width as usize
                        || state.tiles.height() != *height as usize
                        || state.world_id != *world_id
                        || state.spawn != IVec2::new((*spawn_x).into(), (*spawn_y).into()))
                {
                    return Err("world changed during live transfer".into());
                }
                target = IVec2::new(
                    center[0].unwrap_or((*spawn_x).into()),
                    center[1].unwrap_or((*spawn_y).into()),
                );
                if !(0..i32::from(*width)).contains(&target.x)
                    || !(0..i32::from(*height)).contains(&target.y)
                {
                    return Err("camera center outside live world".into());
                }
                header.time = f64::from(*time);
                header.daytime = time_flags & 1 != 0;
                header.blood_moon = time_flags & 2 != 0;
                header.eclipse = time_flags & 4 != 0;
                header.moon_phase = i32::from(*moon_phase);
                header.game_mode = i32::from(*game_mode);
            }
            Message::Status { status_max, .. } if expected.is_none() => {
                expected = Some(usize::try_from(*status_max)?);
            }
            Message::TileSection(section) => {
                let bounds = section.bounds();
                if bounds.intersection(client.state().tiles.bounds()) != Some(bounds)
                    || bounds.width > 200
                    || bounds.height > 150
                {
                    return Err("invalid live tile section bounds".into());
                }
                spawn_received |= bounds.contains(client.state().spawn);
                center_received |= bounds.contains(target);
                live_tiles::populate(section, &mut client.state.tiles, catalog)?;
            }
            Message::CompleteConnectionAndSpawn => {
                if !spawn_received
                    || expected.is_some_and(|n| client.state().sections_received != n)
                {
                    return Err("incomplete live spawn area".into());
                }
                if !center_received {
                    return Err("camera center was not streamed by server".into());
                }
            }
            _ => {}
        }
        for mut reply in client.apply_message(message)? {
            if let Message::RequestTileData { x, y } = &mut reply {
                if center != [None, None] {
                    (*x, *y) = (target.x, target.y);
                }
            }
            send(stream, reply)?;
        }
        if client.state().spawn_complete {
            break;
        }
    }
    let state = client.into_state();
    header.name = state.world_name;
    header.id = state.world_id;
    header.width = state.tiles.width() as i32;
    header.height = state.tiles.height() as i32;
    header.right = header.width * 16;
    header.bottom = header.height * 16;
    header.spawn = [state.spawn.x, state.spawn.y];
    header.surface = f64::from(state.surface_y);
    header.rock_layer = f64::from(state.rock_y);
    Ok(LiveSnapshot {
        packets: state.packets_received,
        sections: state.sections_received,
        world: WorldSnapshot {
            header,
            tiles: state.tiles,
        },
    })
}

fn visible_tiles(world: &WorldTiles, camera: Camera2D) -> usize {
    let Some(rect) = camera.visible_tile_bounds(0).intersection(world.bounds()) else {
        return 0;
    };
    (rect.y..rect.bottom() as i32)
        .flat_map(|y| (rect.x..rect.right() as i32).map(move |x| IVec2::new(x, y)))
        .filter(|&p| {
            world
                .get(p)
                .is_some_and(|cell| cell.active.is_some() && !cell.has_coating(coating::INVISIBLE))
        })
        .count()
}

struct Options {
    content: PathBuf,
    source: Source,
    out: PathBuf,
    width: u32,
    height: u32,
    x: Option<i32>,
    y: Option<i32>,
    zoom: f32,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let command = args.next().ok_or(USAGE)?;
        let mut demo = match command.to_str() {
            Some("render-world" | "live-render" | "mod-verify") => None,
            Some("play-demo") => Some(Demo::Play { ticks: 30 }),
            Some("menu-demo") => Some(Demo::Menu(MenuMode::Title)),
            Some("ui-demo") => Some(Demo::Ui { mobile: false }),
            Some("screen-audit") => Some(Demo::Audit),
            _ => return Err(USAGE.into()),
        };
        let live = command == "live-render";
        let verify = command == "mod-verify";
        let audit = matches!(demo, Some(Demo::Audit));
        let (content_flag, out_flag) = if audit {
            ("--content", "--out-dir")
        } else {
            ("--content-dir", "--out")
        };
        let (mut catalog, mut recipes) = (None, None);
        let mut host = None;
        let mut config = LiveClientConfig::default();
        let mut timeout_ms = 15000u64;
        let mut world = None;
        let mut content = verify.then(PathBuf::new);
        let mut out = verify.then(PathBuf::new);
        let (mut width, mut height, mut zoom) = (1280, 720, 2.0f32);
        let (mut x, mut y) = (None, None);
        while let Some(key) = args.next() {
            let key = key.to_str().ok_or("invalid option")?;
            if let Some(Demo::Ui { mobile }) = &mut demo
                && key == "--mobile"
            {
                *mobile = true;
                continue;
            }
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {key}"))?;
            let invalid = |_| format!("invalid value for {key}");
            match key {
                "--world" if !live => world = Some(PathBuf::from(value)),
                "--catalog" if verify || demo.is_some() => catalog = Some(value.into()),
                "--recipes" if verify || demo.is_some() => recipes = Some(value.into()),
                _ if verify => return Err(format!("unknown option {key}")),
                _ if key == content_flag => content = Some(value.into()),
                "--mode" if matches!(demo, Some(Demo::Menu(_))) => {
                    demo = Some(Demo::Menu(match value.to_str() {
                        Some("title") => MenuMode::Title,
                        Some("shop") => MenuMode::Shop,
                        Some("chest") => MenuMode::Chest,
                        _ => return Err("expected --mode title, shop or chest".into()),
                    }));
                }
                "--ticks" if matches!(demo, Some(Demo::Play { .. })) => {
                    demo = Some(Demo::Play {
                        ticks: value.to_string_lossy().parse().map_err(invalid)?,
                    });
                }
                "--host" if live => host = Some(value.into_string().map_err(|_| "invalid host")?),
                "--name" if live => {
                    config.player_name = value.into_string().map_err(|_| "invalid name")?
                }
                "--timeout-ms" if live => {
                    timeout_ms = value.to_string_lossy().parse().map_err(invalid)?
                }
                _ if key == out_flag => out = Some(value.into()),
                "--width" if !audit => width = value.to_string_lossy().parse().map_err(invalid)?,
                "--height" if !audit => {
                    height = value.to_string_lossy().parse().map_err(invalid)?
                }
                "--x" if demo.is_none() => {
                    x = Some(value.to_string_lossy().parse().map_err(invalid)?)
                }
                "--y" if demo.is_none() => {
                    y = Some(value.to_string_lossy().parse().map_err(invalid)?)
                }
                "--zoom" if !audit => {
                    zoom = value
                        .to_string_lossy()
                        .parse()
                        .map_err(|_| "invalid zoom")?
                }
                _ => return Err(format!("unknown option {key}")),
            }
        }
        if width == 0 || height == 0 || !zoom.is_finite() || zoom <= 0. {
            return Err("width, height and zoom must be finite and positive".into());
        }
        Ok(Self {
            content: content.ok_or_else(|| format!("missing {content_flag}"))?,
            source: if verify {
                Source::ModVerify {
                    world,
                    catalog,
                    recipes,
                }
            } else if live {
                if timeout_ms == 0 {
                    return Err("timeout must be positive".into());
                }
                if config.player_name.trim().is_empty() {
                    return Err("empty player name".into());
                }
                Source::Live {
                    host: host.filter(|h| !h.is_empty()).ok_or("missing --host")?,
                    config,
                    timeout: Duration::from_millis(timeout_ms),
                }
            } else if let Some(mode) = demo {
                if matches!(mode, Demo::Ui { .. }) {
                    catalog.as_ref().ok_or("missing --catalog")?;
                    recipes.as_ref().ok_or("missing --recipes")?;
                }
                Source::Demo {
                    world: world.ok_or("missing --world")?,
                    catalog,
                    recipes,
                    mode,
                }
            } else {
                Source::Save(world.ok_or("missing --world")?)
            },
            out: out.ok_or_else(|| format!("missing {out_flag}"))?,
            width,
            height,
            x,
            y,
            zoom,
        })
    }

    fn run(self) -> AppResult<()> {
        let start = Instant::now();
        let (snapshot, live) = match self.source {
            Source::ModVerify {
                world,
                catalog,
                recipes,
            } => return mod_verify::run(world.as_deref(), catalog.as_deref(), recipes.as_deref()),
            Source::Demo {
                ref world,
                ref catalog,
                ref recipes,
                mode,
            } => {
                return demo::run(&self, world, catalog.as_deref(), recipes.as_deref(), mode);
            }
            Source::Save(path) => (
                WorldSnapshot::from_world(&World::decode(&fs::read(path)?)?)?,
                None,
            ),
            Source::Live {
                host,
                config,
                timeout,
            } => {
                let live = fetch_world(&host, config, timeout, [self.x, self.y])?;
                (live.world, Some((live.packets, live.sections)))
            }
        };
        let h = &snapshot.header;
        let x = self.x.unwrap_or(h.spawn[0]);
        let y = self.y.unwrap_or(h.spawn[1]);
        let camera = Camera2D::new(
            Vec2::new(x as f32 * TILE_SIZE_PX, y as f32 * TILE_SIZE_PX),
            self.zoom,
            Rect::new(0, 0, self.width, self.height),
        );
        let mut cache = TextureCache::new(self.content);
        let render_start = Instant::now();
        let image = render_world(&snapshot.tiles, h, camera, &mut cache)?;
        let elapsed = render_start.elapsed();
        fs::write(&self.out, encode_png(&image))?;
        if let Some((packets, sections)) = live {
            println!(
                "{} at ({x}, {y}), {}x{} @ {}x -> {}",
                h.name,
                self.width,
                self.height,
                self.zoom,
                self.out.display()
            );
            println!(
                "{packets} packets received, {sections} sections, {} tiles rendered, elapsed {} ms",
                visible_tiles(&snapshot.tiles, camera),
                start.elapsed().as_millis()
            );
            return Ok(());
        }
        let (tiles, walls) = cache.counts();
        println!(
            "{} (seed {}, rock {}) at ({x}, {y}), {}x{} @ {}x -> {}",
            h.name,
            h.seed,
            h.rock_layer,
            self.width,
            self.height,
            self.zoom,
            self.out.display()
        );
        println!(
            "Decoded {tiles} tile and {walls} wall textures. Render {elapsed:.2?}, total {:.2?}",
            start.elapsed()
        );
        Ok(())
    }
}

mod demo {
    use super::*;
    use std::path::Path;
    use tr_app::entity_renderer::{EntityScene, render_entity_scene};
    use tr_app::save_bridge::world_to_session;
    use tr_core::{ItemId, NpcId, TileId};
    use tr_sim::inventory::ItemStack;
    use tr_sim::npc::{Npc, vanilla_template};
    use tr_sim::recipes::VanillaRecipeBook;
    use tr_sim::session::{GameSession, SessionInput};
    use tr_sim::tiles::Slope;

    pub(super) fn load_catalog(path: &Path) -> AppResult<GameCatalog> {
        let catalog = GameCatalog::from_bytes(&fs::read(path)?)?;
        let counts = [
            catalog.tiles.len(),
            catalog.walls.len(),
            catalog.items.len(),
            catalog.npcs.len(),
            catalog.projectiles.len(),
            catalog.buffs.len(),
        ];
        if counts
            != [
                tr_core::TILE_COUNT,
                tr_core::WALL_COUNT,
                tr_core::ITEM_COUNT,
                tr_core::NPC_COUNT,
                tr_core::PROJECTILE_COUNT,
                tr_core::BUFF_COUNT,
            ]
        {
            return Err(format!(
                "incomplete release {} catalog {counts:?}",
                tr_core::CUR_RELEASE
            )
            .into());
        }
        let [tiles, walls, items, npcs, projectiles, buffs] = counts;
        println!(
            "Catalog loaded ({tiles} tiles, {walls} walls, {items} items, {npcs} NPCs, {projectiles} projectiles, {buffs} buffs)"
        );
        Ok(catalog)
    }

    fn solid(id: TileId, catalog: Option<&GameCatalog>) -> bool {
        if let Some(tile) = catalog.and_then(|c| c.tile(id)) {
            return tile.solid || tile.solid_top;
        }
        // Common plants, trunks, saplings, vines and decorative piles.
        !matches!(id.get(), 3..=5 | 20 | 24 | 27 | 32 | 52 | 61 | 62 | 73 | 74 |
            82..=84 | 110 | 113 | 115 | 165 | 184..=187 | 201 | 205 | 227 | 233 |
            314 | 323 | 583..=589 | 596 | 616 | 634)
    }

    // Find two adjacent columns at the same height, with room for the
    // entire player body. Return the center of the supporting edge.
    pub(super) fn ground(session: &GameSession, target: IVec2) -> AppResult<Vec2> {
        let surface = |x, y| {
            let cell = session.world.get(IVec2::new(x, y))?;
            if cell.actuated || !solid(cell.active?, session.catalog()) {
                return None;
            }
            Some(cell.slope)
        };
        for x in [
            target.x,
            target.x - 1,
            target.x + 1,
            target.x - 2,
            target.x + 2,
        ] {
            for y in target.y - 16..=target.y + 64 {
                let Some(slope @ (Slope::Full | Slope::HalfBrick)) = surface(x, y) else {
                    continue;
                };
                if surface(x - 1, y) == Some(slope)
                    && (y - 3..y)
                        .all(|row| surface(x, row).is_none() && surface(x - 1, row).is_none())
                {
                    let extra = if slope == Slope::HalfBrick { 8. } else { 0. };
                    return Ok(Vec2::new(
                        x as f32 * TILE_SIZE_PX,
                        y as f32 * TILE_SIZE_PX + extra,
                    ));
                }
            }
        }
        Err(format!("no flat ground near ({}, {})", target.x, target.y).into())
    }

    const HOTBAR: [(u16, u16); 10] = [
        (3507, 1),
        (3509, 1),
        (3508, 1),
        (8, 20),
        (39, 1),
        (28, 3),
        (2, 40),
        (3, 25),
        (9, 30),
        (23, 8),
    ];

    fn populate(session: &mut GameSession) -> AppResult<()> {
        let spawn = session.player.spawn;
        if !session.world.bounds().contains(spawn) {
            return Err("spawn outside world".into());
        }
        let target = |offset| IVec2::new(spawn.x + 1 + offset, spawn.y);
        let feet = ground(session, target(0))?;
        let body = &mut session.player.body;
        body.position = feet - Vec2::new(body.width * 0.5, body.height);
        body.on_ground = true;
        stock_hotbar(session)?;

        for (id, offset, width, height) in
            [(22, -5, 18., 40.), (46, -13, 18., 20.), (1, 10, 24., 18.)]
        {
            let mut template = vanilla_template(NpcId::new(id)?);
            template.width = width;
            template.height = height;
            if id == 46 {
                template.friendly = true;
                template.life = 5;
                template.damage = 0;
            }
            let pos = ground(session, target(offset))? - Vec2::new(width * 0.5, height);
            let mut npc = Npc::new(template, pos);
            npc.on_ground = true;
            npc.direction = if offset < 0 { 1 } else { -1 };
            session.npcs.spawn(npc).ok_or("NPC pool full")?;
        }
        for (id, offset) in [(9, 5), (23, 7)] {
            let pos = ground(session, target(offset))? - Vec2::new(6., 24.);
            let stack = ItemStack::new(ItemId::new(id)?, 1, 9999);
            if !session.dropped_items.spawn(pos, Vec2::ZERO, stack) {
                return Err("item pool full".into());
            }
        }
        Ok(())
    }

    pub(super) fn stock_hotbar(session: &mut GameSession) -> AppResult<()> {
        for (slot, (id, count)) in HOTBAR.into_iter().enumerate() {
            let id = ItemId::new(id)?;
            let limit = session
                .catalog()
                .and_then(|c| c.item(id))
                .map_or(if count == 1 { 1 } else { 9999 }, |item| item.max_stack);
            session.player.inventory.slots[slot] = Some(ItemStack::new(id, count, limit));
        }
        session.player.inventory.select_hotbar(1);
        Ok(())
    }

    // Progression supplies are only for the UI showcase. Keep the play-demo
    // loadout and normal world saves untouched.
    pub(super) fn stock_inventory(session: &mut GameSession) -> AppResult<()> {
        let items = [
            (11, 36),
            (12, 48),
            (13, 20),
            (14, 32),
            (19, 10),
            (20, 8),
            (21, 16),
            (22, 24),
            (86, 15),
            (75, 10),
            (177, 6),
            (178, 7),
            (179, 5),
            (180, 3),
            (181, 4),
            (182, 2),
            (999, 3),
            (31, 16),
            (150, 22),
            (183, 36),
            (166, 12),
            (167, 4),
            (168, 16),
            (282, 30),
            (965, 40),
            (36, 1),
            (33, 1),
            (35, 1),
            (48, 1),
            (49, 1),
            (50, 1),
            (84, 1),
            (96, 1),
            (98, 1),
            (120, 1),
            (122, 1),
            (190, 1),
            (188, 5),
            (189, 4),
            (1661, 3),
            (71, 66),
            (72, 27),
            (73, 14),
            (74, 2),
            (40, 250),
            (41, 99),
            (97, 150),
            (47, 53),
        ];
        let stack = |id, count: u16| -> AppResult<_> {
            let id = ItemId::new(id)?;
            let limit = session
                .catalog()
                .and_then(|c| c.item(id))
                .map_or(if count == 1 { 1 } else { 9999 }, |item| item.max_stack);
            Ok(Some(ItemStack::new(id, count.min(limit), limit)))
        };
        let supplies = items
            .into_iter()
            .map(|(id, count)| stack(id, count))
            .collect::<AppResult<Vec<_>>>()?;
        let equipment = [89, 80, 76, 54, 53, 158, 159, 187].map(|id| stack(id, 1));
        let inv = &mut session.player.inventory;
        inv.slots[HOTBAR.len()..].copy_from_slice(&supplies);
        for (slot, item) in inv
            .armor
            .iter_mut()
            .chain(&mut inv.accessories)
            .zip(equipment)
        {
            *slot = item?;
        }
        Ok(())
    }

    fn advance(session: &mut GameSession, ticks: u32) {
        // The NPC and dropped-item pools treat every active cell as a
        // collider. Exclude local non-solid decorations during physics
        // and restore them before presenting the original terrain.
        let spawn = session.player.spawn;
        let mut decorations = Vec::new();
        for y in spawn.y - 24..=spawn.y + 64 {
            for x in spawn.x - 16..=spawn.x + 16 {
                let pos = IVec2::new(x, y);
                if let Some(cell) = session.world.get(pos)
                    && !cell.actuated
                    && cell.active.is_some_and(|id| !solid(id, session.catalog()))
                {
                    session.world.get_mut(pos).unwrap().actuated = true;
                    decorations.push(pos);
                }
            }
        }
        for _ in 0..ticks {
            session.step(SessionInput::default());
        }
        for pos in decorations {
            session.world.get_mut(pos).unwrap().actuated = false;
        }
    }

    // Add a nearby interaction to the in-memory preview only. The regular
    // play UI performs the same reach checks, pricing and drawing as in play.
    fn menu_target(session: &mut GameSession, mode: MenuMode) -> AppResult<Option<Vec2>> {
        use tr_sim::session::ChestData;
        let spawn = session.player.spawn;
        match mode {
            MenuMode::Title => Ok(None),
            MenuMode::Shop => {
                // The Merchant stocks the Mining Helmet at night.
                session.events.day_time = false;
                session.events.time = 4500.;
                let mut merchant = Npc::new(
                    vanilla_template(NpcId::new(17)?),
                    session.player.body.position + Vec2::new(48., 0.),
                );
                merchant.direction = -1;
                let center = merchant.center();
                session.npcs.spawn(merchant).ok_or("NPC pool full")?;
                Ok(Some(center))
            }
            MenuMode::Chest => {
                let pos = IVec2::new(
                    spawn.x + 3,
                    (session.player.body.position.y / 16.) as i32 + 1,
                );
                let mut chest = ChestData::new(pos, "Expedition supplies");
                for (slot, (id, count)) in chest.items.iter_mut().zip([
                    (8, 99),
                    (965, 125),
                    (28, 12),
                    (166, 15),
                    (167, 5),
                    (282, 16),
                    (9, 240),
                    (3, 140),
                    (23, 32),
                    (75, 4),
                    (19, 8),
                    (20, 14),
                    (21, 20),
                    (22, 12),
                    (177, 10),
                    (178, 4),
                    (179, 8),
                    (180, 5),
                    (181, 11),
                    (182, 3),
                    (35, 1),
                    (36, 1),
                    (50, 1),
                    (53, 1),
                ]) {
                    *slot = Some(ItemStack::new(
                        ItemId::new(id)?,
                        count,
                        if count == 1 { 1 } else { 9999 },
                    ));
                }
                session.chests.insert(0, chest);
                Ok(Some(Vec2::new(
                    (pos.x + 1) as f32 * 16.,
                    (pos.y + 1) as f32 * 16.,
                )))
            }
        }
    }

    pub(super) fn load_recipes(session: &mut GameSession, path: &Path) -> AppResult<()> {
        let book = VanillaRecipeBook::decode_binary(&fs::read(path)?)?;
        session.load_vanilla_recipe_book(&book);
        let recipes = session.recipes.len();
        let groups = session.recipes.groups().len();
        if recipes == 0 || recipes != book.recipes().len() || groups != book.groups().len() {
            return Err("incomplete recipe registry".into());
        }
        println!("Loaded {recipes} recipes in {groups} groups");
        Ok(())
    }

    pub(super) fn run(
        opts: &Options,
        world: &Path,
        catalog: Option<&Path>,
        recipes: Option<&Path>,
        mode: Demo,
    ) -> AppResult<()> {
        let catalog = catalog.map(load_catalog).transpose()?;
        let world = World::decode(&fs::read(world)?)?;
        let mut session = world_to_session(&world, catalog)?;
        let mut header = world.header;
        if let Some(path) = recipes {
            load_recipes(&mut session, path)?;
        }
        let ticks = match mode {
            Demo::Audit => return audit::run(opts, session, header),
            Demo::Play { ticks } => ticks,
            Demo::Ui { .. } | Demo::Menu(_) => 30,
        };
        populate(&mut session)?;
        if matches!(
            mode,
            Demo::Ui { .. } | Demo::Menu(MenuMode::Shop | MenuMode::Chest)
        ) {
            stock_inventory(&mut session)?;
        }
        advance(&mut session, ticks);
        let target = match mode {
            Demo::Menu(mode) => menu_target(&mut session, mode)?,
            _ => None,
        };
        header.time = session.events.time;
        header.daytime = session.events.day_time;
        header.blood_moon = session.events.blood_moon;
        header.eclipse = session.events.solar_eclipse;
        header.moon_phase = i32::from(session.events.moon_phase.index());
        let mut scene = EntityScene::from_session(&session);
        if matches!(mode, Demo::Ui { .. } | Demo::Menu(_)) {
            // The expanded bag replaces the compact hotbar.
            scene.hud = None;
        }
        let feet = session.player.body.position + Vec2::new(10., 42.);
        let camera = Camera2D::new(
            feet - Vec2::new(0., 48.),
            opts.zoom,
            Rect::new(0, 0, opts.width, opts.height),
        );
        let mut cache = TextureCache::new(&opts.content);
        let mut image = render_world(&session.world, &header, camera, &mut cache)?;
        render_entity_scene(&mut image, &camera, &mut cache, &scene)?;
        let tick = session.tick;
        if !matches!(mode, Demo::Play { .. }) {
            use tr_app::{
                game_driver::GameDriver,
                play_ui::{PlayUi, touch_layout},
            };
            let mut ui = PlayUi::new(&session);
            let mut driver = GameDriver::with_viewport(session, camera.viewport);
            driver.camera = camera;
            driver.touch.set_layout(touch_layout(camera.viewport));
            match mode {
                Demo::Ui { .. } => {
                    driver.ui.inventory.open = true;
                    driver.ui.map.set_mode(tr_ui::MapMode::Minimap);
                }
                Demo::Menu(MenuMode::Title) => ui.show_title(&mut driver, &header.name),
                Demo::Menu(_) => {
                    let pos = camera.world_to_screen(target.ok_or("missing demo target")?);
                    if !ui.interact_world(&mut driver, pos) {
                        return Err("demo target is outside interaction range".into());
                    }
                }
                Demo::Play { .. } | Demo::Audit => unreachable!(),
            }
            ui.update(
                &mut driver,
                matches!(mode, Demo::Ui { mobile: true }),
                Vec2::ZERO,
            );
            ui.render(&mut image, &mut cache, &driver)?;
            if matches!(mode, Demo::Ui { .. }) {
                println!(
                    "{} craftable recipes at spawn",
                    driver.ui.inventory.recipe_count
                );
            }
        }
        fs::write(&opts.out, encode_png(&image))?;
        println!(
            "{} (seed {}, release {}), tick {}, player feet ({}, {}), {} NPCs, {} drops, {}x{} @ {}x -> {}",
            header.name,
            header.seed,
            tr_core::CUR_RELEASE,
            tick,
            feet.x,
            feet.y,
            scene.npcs.len(),
            scene.dropped_items.len(),
            opts.width,
            opts.height,
            opts.zoom,
            opts.out.display()
        );
        Ok(())
    }
}

mod mod_verify {
    use super::*;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tr_app::{mod_bridge::ActiveModHost, save_bridge::world_to_session};
    use tr_core::{BuffId, ItemId, TileId};
    use tr_mod::{
        builtin_mods::{STARLIGHT_MOD_ID, VEINMINER_MOD_ID},
        loader::ModSource,
    };
    use tr_sim::session::GameSession;

    pub(super) fn load_mods() -> AppResult<ActiveModHost> {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!("tr-mods-{}-{nonce}", std::process::id()));
        let mut dir = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.create(&root)?;
        let mods_dir = root.join("Mods");
        let mods = ActiveModHost::load_from_dir(&mods_dir);
        // Discovery also has in-memory fallbacks. Require both installed archives.
        let installed = [STARLIGHT_MOD_ID, VEINMINER_MOD_ID].iter().all(|&id| {
            let path = mods_dir.join(format!("{id}.trmod"));
            path.is_file()
                && mods.manager.mods.iter().any(|m| {
                    m.package.manifest.id == id
                        && matches!(&m.package.source, ModSource::Archive(p) if *p == path)
                })
        });
        // Packages and the VM are now in memory. Neither caller persists settings.
        fs::remove_dir_all(root)?;
        let report = mods.report();
        if !installed
            || !report.errors.is_empty()
            || (
                report.mods_discovered,
                report.mods_enabled,
                report.wasm_active,
            ) != (2, 2, 2)
        {
            return Err(format!("mod archive discovery failed: {report:?}").into());
        }
        Ok(mods)
    }

    // Release 329 fills the entire bounded ItemId range. In this disposable
    // session only, reuse slots whose definitions match air apart from the ID.
    fn reserve_test_slots(session: &mut GameSession) -> AppResult<()> {
        let catalog = session.catalog.as_mut().ok_or("missing session catalog")?;
        let air = *catalog.item(ItemId::MIN).ok_or("missing air definition")?;
        let mut used = std::collections::BTreeSet::from([ItemId::MIN]);
        used.extend(
            session
                .player
                .inventory
                .slots
                .iter()
                .flatten()
                .map(|s| s.item_id),
        );
        for chest in &session.chests {
            used.extend(chest.items.iter().flatten().map(|s| s.item_id));
        }
        used.extend(catalog.tiles.iter().filter_map(|t| t.drop_item));
        used.extend(catalog.walls.iter().filter_map(|w| w.drop_item));
        for recipe in session.recipes.recipes() {
            used.insert(recipe.output_item);
            used.extend(recipe.ingredients.iter().map(|i| i.item_id));
        }
        for group in session.recipes.groups() {
            used.extend(&group.accepted_items);
        }
        let slots: Vec<_> = catalog
            .items
            .iter()
            .filter(|item| {
                !used.contains(&item.id)
                    && **item == tr_sim::catalog::ItemDef { id: item.id, ..air }
            })
            .map(|item| item.id)
            .take(5)
            .collect();
        if slots.len() != 5 {
            return Err(
                "full catalog has fewer than five unreferenced air-equivalent slots".into(),
            );
        }
        println!(
            "INFO full catalog: reusing air-equivalent IDs {slots:?} in verification session only"
        );
        catalog.items.retain(|item| !slots.contains(&item.id));
        Ok(())
    }

    fn inject(mods: &ActiveModHost, session: &mut GameSession) -> AppResult<(ItemId, ItemId)> {
        let before = session.recipes.len();
        let mut added = mods.apply_to_session(session);
        if added == (0, 0, 0)
            && session
                .catalog()
                .is_some_and(|c| c.items.len() == tr_core::ITEM_COUNT)
            && mods
                .report()
                .errors
                .iter()
                .any(|e| e.contains("no available item ID"))
        {
            reserve_test_slots(session)?;
            added = mods.apply_to_session(session);
        }
        let report = mods.report();
        if !report.errors.is_empty() || added != (5, 3, 0) {
            return Err(format!("mod injection failed: {report:?}").into());
        }
        let catalog = session.catalog().ok_or("missing session catalog")?;
        let resolve = |key: &str| {
            mods.manager
                .registry
                .item_id(STARLIGHT_MOD_ID, key)
                .and_then(|raw| mods.item_id(raw))
                .filter(|&id| catalog.item(id).is_some())
                .ok_or_else(|| format!("missing catalog item {key}"))
        };
        let sword = resolve("starlight_greatsword")?;
        let elixir = resolve("starlight_elixir")?;
        resolve("astral_longbow")?;
        resolve("celestial_boots")?;
        let outputs = [sword, resolve("nebula_pickaxe")?, elixir];
        if !session
            .recipes
            .recipes()
            .iter()
            .skip(before)
            .map(|r| r.output_item)
            .eq(outputs)
        {
            return Err("incorrect Starlight recipe outputs".into());
        }
        Ok((sword, elixir))
    }

    fn verify_mining(mods: &mut ActiveModHost, session: &mut GameSession) -> AppResult<()> {
        let copper = TileId::new(7)?;
        let dirt = TileId::new(0)?;
        let center = IVec2::new(2, 2);
        let patch = (1..=3).flat_map(|x| (1..=3).map(move |y| IVec2::new(x, y)));
        let on_cross = |p: IVec2| p.x == center.x || p.y == center.y;
        for p in patch.clone() {
            session
                .world
                .set_tile(p, if on_cross(p) { copper } else { dirt });
        }
        if !session.world.clear_tile(center) {
            return Err("could not mine test tile".into());
        }
        mods.on_tile_mined(copper.get(), center.x, center.y, session, &mut Vec::new());
        for p in patch {
            let cell = session.world.get(p).ok_or("mining patch outside world")?;
            if cell.active != (!on_cross(p)).then_some(dirt) {
                return Err(format!("VeinMiner left {:?} at {p:?}", cell.active).into());
            }
        }
        // A second pass puts dirt in reach to rule out unconditional clearing.
        let adjacent = IVec2::new(1, 2);
        session.world.set_tile(adjacent, dirt);
        mods.on_tile_mined(copper.get(), center.x, center.y, session, &mut Vec::new());
        if session.world.get(adjacent).and_then(|c| c.active) != Some(dirt) {
            return Err("VeinMiner cleared adjacent dirt".into());
        }
        Ok(())
    }

    fn verify(
        world: Option<&Path>,
        catalog: Option<&Path>,
        recipes: Option<&Path>,
        mut pass: impl FnMut(&str),
    ) -> AppResult<()> {
        let mut mods = load_mods()?;
        pass("discovery archives=starlight-arsenal.trmod,qol-veinminer.trmod wasm_active=2");

        let catalog = catalog
            .map(demo::load_catalog)
            .transpose()?
            .unwrap_or_else(GameCatalog::starter_vanilla);
        let items = catalog.items.len();
        let mut session = if let Some(path) = world {
            let world = World::decode(&fs::read(path)?)?;
            world_to_session(&world, Some(catalog))?
        } else {
            GameSession::from_tiles(WorldTiles::new(64, 64), IVec2::new(12, 12), 16, 32, 56)
                .with_catalog(catalog)
        };
        if let Some(path) = recipes {
            demo::load_recipes(&mut session, path)?;
            if session.recipes.len() != 3603 {
                return Err(format!("expected 3603 recipes, got {}", session.recipes.len()).into());
            }
        }
        let recipes = session.recipes.len();
        let (sword, elixir) = inject(&mods, &mut session)?;
        pass(&format!(
            "injection base_items={items} base_recipes={recipes} items_injected=5 recipes_injected=3"
        ));

        let mut chat = Vec::new();
        mods.on_world_load(&mut session, &mut chat);
        for name in ["Starlight Arsenal", "QoL VeinMiner"] {
            let welcome = format!("{name} v1.0.0 active (Native Wasm)!");
            if !chat.iter().any(|(text, _)| text.starts_with(&welcome)) {
                return Err(format!("missing {name} welcome in {chat:?}").into());
            }
        }
        pass("on_world_load welcome=starlight-arsenal,qol-veinminer");

        chat.clear();
        if !mods.try_chat_command("/starlight", &mut session, &mut chat)
            || session.player.inventory.count_item(sword) != 1
            || session.player.inventory.count_item(elixir) != 5
            || session.player.buffs.remaining_ticks(BuffId::new(5)?) != Some(18_000)
        {
            return Err("/starlight did not grant the expected gear and Ironskin".into());
        }
        pass("/starlight greatsword=1 elixirs=5 ironskin_ticks=18000");

        let pos = Vec2::new(2. * TILE_SIZE_PX, 2. * TILE_SIZE_PX);
        mods.on_player_use_item(sword.get(), pos.x, pos.y, &mut session, &mut chat);
        if session.projectiles.active_count() != 2
            || session
                .projectiles
                .iter()
                .filter(|p| p.active)
                .any(|p| p.proj_id.get() != 12 || p.position != pos)
        {
            return Err("Starlight Greatsword did not fire two stars".into());
        }
        pass("on_player_use_item projectile_id=12 active_stars=2");

        verify_mining(&mut mods, &mut session)?;
        pass("on_tile_mined copper_cleared=4 dirt_preserved=true");

        chat.clear();
        mods.on_npc_killed(4, pos.x, pos.y, &mut session, &mut chat);
        if !session.dropped_items.items.iter().any(|drop| {
            drop.active
                && drop.position == pos
                && drop.stack.item_id == elixir
                && drop.stack.stack == 2
        }) || !chat
            .iter()
            .any(|(text, _)| text == "Starlight blessing dropped from boss!")
        {
            return Err(format!("missing Eye of Cthulhu bonus drop or chat: {chat:?}").into());
        }
        pass("on_npc_killed npc_id=4 elixirs=2 chat=true");

        chat.clear();
        let handled = mods.try_chat_command("/mods", &mut session, &mut chat);
        let report = mods.report();
        if !handled
            || report.wasm_active != 2
            || !report.errors.is_empty()
            || !chat.iter().any(|(text, _)| {
                text == "Native Wasm Mod Engine: 2 active mods (starlight-arsenal, qol-veinminer)"
            })
        {
            return Err(format!("incorrect /mods status: {chat:?} {report:?}").into());
        }
        pass("/mods runtime=native_wasm active=2");
        Ok(())
    }

    pub(super) fn run(
        world: Option<&Path>,
        catalog: Option<&Path>,
        recipes: Option<&Path>,
    ) -> AppResult<()> {
        let mut passed = 0;
        let result = verify(world, catalog, recipes, |details| {
            println!("PASS {details}");
            passed += 1;
        });
        println!(
            "SUMMARY passed={passed} failed={}",
            u8::from(result.is_err())
        );
        result
    }

    #[test]
    fn full_catalog_reuses_only_unreferenced_air_equivalents() {
        use tr_sim::{catalog::ItemDef, inventory::ItemStack, session::ChestData};

        let mut catalog = GameCatalog::starter_vanilla();
        let template = catalog.items[0];
        catalog.items = (0..tr_core::ITEM_COUNT)
            .map(|index| ItemDef {
                id: ItemId::from_index(index).unwrap(),
                damage: if index == 0 || (500..=505).contains(&index) {
                    0
                } else {
                    1
                },
                ..template
            })
            .collect();
        let mut session =
            GameSession::from_tiles(WorldTiles::new(64, 64), IVec2::new(12, 12), 16, 32, 56)
                .with_catalog(catalog.clone());
        let mut chest = ChestData::new(IVec2::new(4, 4), "reserved");
        chest.items[0] = Some(ItemStack::new(ItemId::new(500).unwrap(), 1, 1));
        session.chests.push(chest);

        inject(&load_mods().unwrap(), &mut session).unwrap();
        let after = session.catalog().unwrap();
        assert_eq!(after.items.len(), tr_core::ITEM_COUNT);
        let changed: Vec<_> = catalog
            .items
            .iter()
            .filter(|item| after.item(item.id) != Some(*item))
            .map(|item| item.id.get())
            .collect();
        assert_eq!(changed, [501, 502, 503, 504, 505]);
    }
}

// Deterministic presentation fixtures. The input world and prepared tables
// are read once. Only the in-memory session is staged for these screenshots.
mod audit {
    use super::*;
    use std::path::Path;
    use tr_app::{
        entity_renderer::{EntityScene, NpcVisual, ProjectileVisual, render_entity_scene},
        font_renderer::VanillaFont,
        game_driver::{GameDriver, player_center},
        gpu_scene::GpuSceneCompiler,
        play_ui::{PlayUi, touch_layout},
        ui_renderer::{
            BossBarView, ChatBoxView, DeathOverlayView, EquipmentPanelView, EventBarView,
            FullUiScene, HudOverlayView, QuickButtonsView, ReforgePanelView, render_full_ui,
        },
        ui_screens::{ScreenRenderContext, render_screen},
        vfx_renderer::{ParticleSystem, VfxCamera, render_all_vfx},
    };
    use tr_core::{Color, ItemId, NpcId, PrefixId, TileId};
    use tr_render::software::RgbaImage;
    use tr_sim::{
        inventory::ItemStack,
        npc::{Npc, vanilla_template},
        npc_dialogue::{prefix_stats, reforge_cost_copper},
        particles::{CombatTextKind, ParticleRng},
        session::GameSession,
        tiles::{LiquidKind, TileCell},
    };
    use tr_ui::{
        MapMode,
        achievements_ui::AchievementsUiState,
        bestiary_ui::BestiaryUiState,
        hud::InfoAccessoryRow,
        journey_ui::{DuplicationCategory, DuplicationEntry, JourneyPowersUiState, JourneyTab},
        menus::{
            AppScreen, CharacterSummary, ChatLine, Difficulty, EquipmentTab, MenuController,
            MultiplayerMode, PreviewAnimation, WorldEvil, WorldSize,
        },
        settings::{Settings, SettingsTab},
        tooltip::{DamageClass, PrefixModifierLine, TooltipItemInfo, build_item_tooltip},
    };

    const DESKTOP: Rect = Rect::new(0, 0, 1280, 720);
    const MOBILE: Rect = Rect::new(0, 0, 960, 540);
    const TICK: u64 = 48;
    const EYE: u16 = 4;
    const BLADE: u16 = 757;

    fn save(dir: &Path, file: &str, image: &RgbaImage) -> AppResult<()> {
        let path = dir.join(file);
        fs::write(&path, encode_png(image))
            .map_err(|e| format!("writing {}: {e}", path.display()))?;
        println!("{}x{} -> {}", image.width, image.height, path.display());
        Ok(())
    }

    struct Screens {
        menu: MenuController,
        settings: Settings,
        achievements: AchievementsUiState,
        bestiary: BestiaryUiState,
        journey: JourneyPowersUiState,
    }

    impl Screens {
        fn samples(session: &GameSession) -> AppResult<Self> {
            let mut menu = MenuController::with_content_available(true);
            for (name, difficulty, life, mana) in [
                ("Juniper", Difficulty::Classic, 500, 200),
                ("Flint", Difficulty::Mediumcore, 340, 160),
                ("Wren", Difficulty::Journey, 180, 80),
            ] {
                menu.characters.push(CharacterSummary {
                    max_life: life,
                    max_mana: mana,
                    favorite: difficulty == Difficulty::Classic,
                    cloud: difficulty == Difficulty::Journey,
                    ..CharacterSummary::new(name, difficulty)
                });
            }
            let create = &mut menu.character_create;
            create.name = "Iris".into();
            create.set_hair_style(12);
            create.set_clothing_style(2);
            create.hair_color = Color::rgb(157, 68, 192);
            create.shirt_color = Color::rgb(45, 185, 174);
            create.preview_animation = PreviewAnimation::Walk;

            for (name, seed, size, difficulty, evil) in [
                (
                    "Lantern Grove",
                    "12345",
                    WorldSize::Medium,
                    Difficulty::Classic,
                    WorldEvil::Corruption,
                ),
                (
                    "Scarlet Reach",
                    "24680",
                    WorldSize::Large,
                    Difficulty::Expert,
                    WorldEvil::Crimson,
                ),
                (
                    "Willow Cove",
                    "13579",
                    WorldSize::Small,
                    Difficulty::Journey,
                    WorldEvil::Corruption,
                ),
            ] {
                let form = &mut menu.world_create;
                form.name = name.into();
                form.seed = seed.into();
                form.set_size(size);
                form.difficulty = difficulty;
                form.set_evil(evil);
                let mut summary = form.to_summary()?;
                summary.hardmode = difficulty == Difficulty::Expert;
                summary.favorite = difficulty == Difficulty::Classic;
                menu.worlds.push(summary);
            }
            menu.world_create.name = "Emerald Vale".into();
            menu.world_create.difficulty = Difficulty::Classic;
            menu.world_create.set_size(WorldSize::Medium);
            menu.world_gen
                .world_name
                .clone_from(&menu.world_create.name);
            menu.world_gen
                .update(0.64, "Growing lush jungle and living trees...", 0.38);
            menu.multiplayer_mode = Some(MultiplayerMode::JoinViaIp);
            menu.multiplayer.status_message = "Ready to connect to 127.0.0.1:7777".into();
            menu.settings_tab = SettingsTab::Volume;
            let mut settings = Settings::new();
            settings.audio.set_music_volume(0.68);
            settings.audio.set_sound_volume(0.86);
            settings.audio.set_ambient_volume(0.42);

            let mut achievements = AchievementsUiState::new();
            for def in AchievementsUiState::catalog().iter().take(52) {
                achievements.unlock(def.id);
            }
            achievements.add_progress("GELATIN_WORLD_TOUR", 15);
            achievements.selected_id = Some("GELATIN_WORLD_TOUR");
            achievements.scroll_offset = 50;

            let mut bestiary = BestiaryUiState::new_with_vanilla_core();
            for entry in &mut bestiary.entries {
                entry.kills = if entry.is_boss { 3 } else { 54 };
            }
            bestiary.selected_npc_id = Some(EYE);
            let mut journey = JourneyPowersUiState::new();
            journey.set_enabled_in_world(true);
            journey.set_active_tab(JourneyTab::Duplication);
            for item in session.player.inventory.slots.iter().flatten() {
                journey.unlocked_items.push(DuplicationEntry::new(
                    item.item_id.get(),
                    format!("Item {}", item.item_id.get()),
                    item.max_stack,
                    DuplicationCategory::Misc,
                ));
            }
            Ok(Self {
                menu,
                settings,
                achievements,
                bestiary,
                journey,
            })
        }

        fn paint(&self, background: &RgbaImage, cache: &mut TextureCache) -> RgbaImage {
            let mut image = background.clone();
            render_screen(
                &mut image,
                cache,
                &ScreenRenderContext {
                    menu: &self.menu,
                    settings: &self.settings,
                    achievements: &self.achievements,
                    bestiary: &self.bestiary,
                    journey: &self.journey,
                    pointer: Vec2::ZERO,
                    tick: TICK,
                },
            );
            image
        }

        fn menus(
            &mut self,
            dir: &Path,
            background: &RgbaImage,
            cache: &mut TextureCache,
        ) -> AppResult<()> {
            use AppScreen::*;
            for (screen, file) in [
                (MainMenu, "01_title_menu.png"),
                (CharacterSelect, "02_character_select.png"),
                (CharacterCreate, "03_character_create.png"),
                (WorldSelect, "04_world_select.png"),
                (WorldCreate, "05_world_create.png"),
                (WorldGenProgress, "06_worldgen_progress.png"),
                (MultiplayerConnect, "07_multiplayer_menu.png"),
                (Settings, "08_settings_menu.png"),
                (Achievements, "09_achievements_screen.png"),
            ] {
                self.menu.screen = screen;
                save(dir, file, &self.paint(background, cache))?;
            }
            self.menu.screen = InGame;
            Ok(())
        }
    }

    fn equip(session: &mut GameSession) -> AppResult<()> {
        demo::stock_hotbar(session)?;
        demo::stock_inventory(session)?;
        let inv = &mut session.player.inventory;
        let gear = |id| -> AppResult<_> { Ok(Some(ItemStack::new(ItemId::new(id)?, 1, 1))) };
        let mut blade = ItemStack::new(ItemId::new(BLADE)?, 1, 1);
        blade.prefix = Some(PrefixId::new(81)?);
        inv.slots[0] = Some(blade);
        inv.select_hotbar(0);
        inv.accessories[0] = gear(492)?;
        for (slot, id) in inv.vanity_armor.iter_mut().zip([92, 83, 79]) {
            *slot = gear(id)?;
        }
        for (slot, id) in inv.dye.iter_mut().zip(1007..1013) {
            *slot = gear(id)?;
        }
        Ok(())
    }

    fn blade_info(session: &GameSession) -> AppResult<TooltipItemInfo> {
        let blade = session.player.inventory.slots[0].ok_or("missing sample sword")?;
        let prefix = blade
            .prefix
            .and_then(prefix_stats)
            .ok_or("missing Legendary prefix")?;
        let def = session.catalog().and_then(|c| c.item(blade.item_id));
        let percent = |mult: f32| ((mult - 1.) * 100.).round() as i16;
        let modifiers = [
            (percent(prefix.damage_mult), "damage"),
            (percent(prefix.speed_mult), "speed"),
            (prefix.crit_bonus, "critical strike chance"),
            (percent(prefix.size_mult), "size"),
            (percent(prefix.knockback_mult), "knockback"),
        ];
        Ok(TooltipItemInfo {
            item_id: blade.item_id.get(),
            name: "Terra Blade".into(),
            prefix_name: Some(prefix.name.into()),
            stack: 1,
            rarity: def.map_or(8, |d| d.rare).saturating_add(2).min(11),
            damage: (def.map_or(85, |d| d.damage) as f32 * prefix.damage_mult).round() as i32,
            damage_class: DamageClass::Melee,
            crit_chance: 4 + i32::from(def.map_or(0, |d| d.crit)) + i32::from(prefix.crit_bonus),
            use_time: (f32::from(def.map_or(18, |d| d.use_time)) / prefix.speed_mult).round()
                as u16,
            knockback: def.map_or(6.5, |d| d.knockback) * prefix.knockback_mult,
            value_copper: (def.map_or(1_000_000, |d| d.value) as f32 * prefix.value_mult).round()
                as u64,
            prefix_modifiers: modifiers
                .into_iter()
                .map(|(n, label)| PrefixModifierLine {
                    text: format!("{n:+}% {label}"),
                    positive: n > 0,
                })
                .collect(),
            ..Default::default()
        })
    }

    fn effects(
        image: &mut RgbaImage,
        cache: &mut TextureCache,
        camera: Camera2D,
        particles: &mut ParticleSystem,
    ) {
        // Advance the seeded bursts through their fade-in before capturing.
        for _ in 0..9 {
            particles.dust.step();
        }
        render_all_vfx(
            image,
            cache,
            &VfxCamera {
                origin_world: camera.screen_to_world(Vec2::ZERO),
                zoom: camera.zoom,
                viewport_width: image.width,
                viewport_height: image.height,
            },
            particles,
        );
    }

    fn battle(
        dir: &Path,
        driver: &mut GameDriver,
        ui: &mut PlayUi,
        header: &WorldHeader,
        cache: &mut TextureCache,
        mobile: bool,
    ) -> AppResult<()> {
        let viewport = if mobile { MOBILE } else { DESKTOP };
        driver.set_viewport(viewport);
        driver.touch.set_layout(touch_layout(viewport));
        let center = player_center(&driver.session);
        // The minimap occupies a larger fraction of the mobile viewport.
        let camera = Camera2D::new(
            center + Vec2::new(if mobile { 86. } else { 14. }, -42.),
            if mobile { 1.5 } else { 2. },
            viewport,
        );
        driver.camera = camera;
        ui.update(driver, mobile, Vec2::ZERO);
        let mut image = render_world(&driver.session.world, header, camera, cache)?;
        let mut entities = EntityScene::from_session(&driver.session);
        // Draw only the compact hotbar here. The full HUD owns both resource meters.
        if let Some(hotbar) = &mut entities.hud {
            hotbar.max_life = 0;
            hotbar.max_mana = 0;
        }
        entities.live.tick = TICK;
        entities.live.flying = true;
        let player = &mut entities.players[0];
        player.light = [1.; 3];
        player.facing_right = true;
        player.position.y -= 18.;
        let boss = center + Vec2::new(110., -100.);
        entities.npcs.push(NpcVisual {
            npc_id: EYE,
            position: boss - Vec2::new(55., 55.),
            size: Vec2::new(110., 110.),
            facing_right: false,
            frame: 1,
            frame_count: 6,
            tint: Color::WHITE,
            hp_ratio: None,
            light: [1.; 3],
        });
        entities.live.npc_angles.push(0.92);
        let mut particles = ParticleSystem::new();
        let mut rng = ParticleRng::new(TICK);
        for offset in [
            Vec2::new(30., -43.),
            Vec2::new(52., -59.),
            Vec2::new(74., -75.),
        ] {
            let position = center + offset;
            entities.projectiles.push(ProjectileVisual {
                projectile_id: 15,
                position,
                light: [1.; 3],
            });
            particles.dust.spawn_torch_sparks(position, &mut rng);
        }
        particles
            .combat_text
            .spawn(CombatTextKind::CritEnemy, 196, boss - Vec2::new(44., 54.));
        render_entity_scene(&mut image, &camera, cache, &entities)?;
        effects(&mut image, cache, camera, &mut particles);

        let rows = [
            (0, "Time", "12:00 PM"),
            (3, "Enemies", "6 nearby"),
            (5, "Damage", "294 DPS"),
        ]
        .map(|(icon_id, label, value)| InfoAccessoryRow {
            icon_id,
            label: label.into(),
            value: value.into(),
        });
        let lines = [
            ("A goblin army has arrived!", Color::rgb(201, 149, 255)),
            ("Eye of Cthulhu has awoken!", Color::rgb(255, 151, 196)),
        ]
        .map(|(text, color)| ChatLine {
            text: text.into(),
            color,
            ttl_ticks: 480,
        });
        let hud = HudOverlayView {
            life: 417,
            max_life: 460,
            mana: 168,
            max_mana: 200,
            life_fruit: 12,
            selected_item_name: "Legendary Terra Blade",
            buffs: if mobile {
                &[]
            } else {
                &[(1, 3600), (2, 10560), (3, 4920), (5, 7200), (26, 19080)]
            },
            boss_bar: Some(BossBarView {
                name: "Eye of Cthulhu",
                head_id: 0,
                health: 1792,
                max_health: 2800,
            }),
            event_bar: (!mobile).then_some(EventBarView {
                title: "Goblin Army",
                progress: 0.47,
                ..Default::default()
            }),
            info_rows: if mobile { &[] } else { &rows },
            ..Default::default()
        };
        let play = ui.scene(driver);
        let scene = FullUiScene {
            hud: Some(hud),
            minimap: play.minimap,
            touch_layout: play.touch_layout,
            chat: (!mobile).then_some(ChatBoxView {
                lines: &lines,
                ..Default::default()
            }),
            ..Default::default()
        };
        render_full_ui(&mut image, cache, &scene)?;
        if mobile {
            return save(dir, "17_mobile_touch_hud.png", &image);
        }
        save(dir, "10_gameplay_hud_boss.png", &image)?;
        render_full_ui(
            &mut image,
            cache,
            &FullUiScene {
                death: Some(DeathOverlayView {
                    message: "You were slain...",
                    coins_dropped_copper: 34_286,
                    respawn_seconds: 12,
                }),
                ..Default::default()
            },
        )?;
        save(dir, "16_death_screen.png", &image)
    }

    fn inventory(
        dir: &Path,
        driver: &GameDriver,
        ui: &PlayUi,
        background: &RgbaImage,
        cache: &mut TextureCache,
    ) -> AppResult<()> {
        let inv = &driver.session.player.inventory;
        let tooltip = build_item_tooltip(&blade_info(&driver.session)?, TICK);
        let play = ui.scene(driver);
        let vanity: Vec<_> = inv
            .vanity_armor
            .iter()
            .chain(&inv.vanity_accessories)
            .copied()
            .collect();
        let equipment = EquipmentPanelView {
            defense: 16,
            armor: &inv.armor,
            accessories: &inv.accessories,
            vanity: &vanity,
            dye: &inv.dye,
            housing_npcs: &[
                (1, "Guide", true),
                (2, "Merchant", true),
                (3, "Nurse", true),
                (5, "Dryad", true),
                (9, "Goblin Tinkerer", true),
            ],
            ..Default::default()
        };
        for (tab, file) in [
            (EquipmentTab::Armor, "11_inventory_crafting_tooltip.png"),
            (EquipmentTab::Housing, "12_housing_and_equipment.png"),
        ] {
            let mut image = background.clone();
            let mut scene = FullUiScene {
                inventory: play.inventory,
                crafting: play.crafting,
                minimap: play.minimap,
                equipment: Some(EquipmentPanelView { tab, ..equipment }),
                quick_buttons: Some(QuickButtonsView {
                    journey: true,
                    trash: inv.trash_slot,
                }),
                tooltip: (tab == EquipmentTab::Armor).then_some(&tooltip),
                ..Default::default()
            };
            if let Some(bag) = &mut scene.inventory {
                bag.hovered_slot = scene.tooltip.map(|_| inv.selected_hotbar);
                bag.cursor_screen = Vec2::new(555., 125.);
            }
            render_full_ui(&mut image, cache, &scene)?;
            save(dir, file, &image)?;
        }
        Ok(())
    }

    fn shop(
        dir: &Path,
        driver: &mut GameDriver,
        ui: &mut PlayUi,
        terrain: &RgbaImage,
        cache: &mut TextureCache,
    ) -> AppResult<()> {
        let mut template = vanilla_template(NpcId::new(107)?);
        template.friendly = true;
        template.width = 18.;
        template.height = 40.;
        let mut goblin = Npc::new(
            template,
            driver.session.player.body.position + Vec2::new(56., 2.),
        );
        goblin.on_ground = true;
        goblin.direction = -1;
        let pointer = driver.camera.world_to_screen(goblin.center());
        driver.session.npcs.spawn(goblin).ok_or("NPC pool full")?;
        if !ui.interact_world(driver, pointer) {
            return Err("could not open the Goblin Tinkerer shop".into());
        }
        ui.update(driver, false, pointer);
        let mut image = terrain.clone();
        let mut entities = EntityScene::from_session(&driver.session);
        entities.hud = None;
        entities.players[0].light = [1.; 3];
        for npc in &mut entities.npcs {
            npc.light = [1.; 3];
        }
        render_entity_scene(&mut image, &driver.camera, cache, &entities)?;
        let blade = driver.session.player.inventory.slots[0].ok_or("missing reforge item")?;
        let value = driver
            .session
            .catalog()
            .and_then(|c| c.item(blade.item_id))
            .map_or(1_000_000, |d| d.value.max(0) as u32);
        let play = ui.scene(driver);
        let scene = FullUiScene {
            inventory: play.inventory,
            shop: play.shop,
            minimap: play.minimap,
            reforge: Some(ReforgePanelView {
                item: Some(blade),
                cost_copper: u64::from(reforge_cost_copper(value, blade.prefix, 1.)),
                prefix_preview: "Legendary Terra Blade",
            }),
            ..Default::default()
        };
        if scene.shop.is_none_or(|s| s.items.is_empty()) {
            return Err("Goblin Tinkerer shop has no stock".into());
        }
        render_full_ui(&mut image, cache, &scene)?;
        save(dir, "13_npc_shop_reforge.png", &image)
    }

    fn cavern(
        dir: &Path,
        session: &mut GameSession,
        header: &WorldHeader,
        cache: &mut TextureCache,
    ) -> AppResult<()> {
        // Keep the save's rock and walls around a small, reproducible lighting
        // test chamber. Two stone basins isolate the liquids from the torch.
        let x = session
            .player
            .spawn
            .x
            .clamp(15, (header.width - 16).max(15));
        let y = (session.rock_y + session.underworld_y) / 2;
        let stone = TileId::new(1)?;
        let torch = TileId::new(4)?;
        for dx in -15i32..=15 {
            let distance = dx.abs();
            let depth = match distance {
                5 | 13 => 1,
                6 | 12 => 2,
                7..=11 => 3,
                _ => 0,
            };
            let roof = -9 + distance * distance / 32;
            for dy in roof..=depth + 1 {
                let cell = session
                    .world
                    .get_mut(IVec2::new(x + dx, y + dy))
                    .ok_or("insufficient room for lighting preview")?;
                *cell = TileCell {
                    wall: cell.wall,
                    ..Default::default()
                };
                if dy > depth || (depth == 0 && dy >= 0) {
                    cell.active = Some(stone);
                } else if dy >= 0 {
                    cell.liquid_kind = if dx < 0 {
                        LiquidKind::Lava
                    } else {
                        LiquidKind::Shimmer
                    };
                    cell.liquid_amount = if dy == 0 { 155 } else { 255 };
                } else if dy == -1 && dx == -2 {
                    cell.active = Some(torch);
                }
            }
        }
        let feet = Vec2::new(x as f32 * TILE_SIZE_PX, y as f32 * TILE_SIZE_PX);
        let camera = Camera2D::new(feet - Vec2::new(0., 40.), 2., DESKTOP);
        let mut entities = EntityScene::from_session(session);
        entities.hud = None;
        entities.npcs.clear();
        entities.players[0].position = feet - Vec2::new(10., 42.);
        entities.players[0].held_item = Some(8);
        entities.players[0].light = [1., 0.84, 0.61];
        let mut particles = ParticleSystem::new();
        let mut rng = ParticleRng::new(TICK);
        particles
            .dust
            .spawn_torch_sparks(feet - Vec2::new(24., 14.), &mut rng);
        for i in 6..=12 {
            particles.dust.spawn_shimmer_sparkles(
                feet + Vec2::new(i as f32 * TILE_SIZE_PX, 0.),
                3,
                &mut rng,
            );
        }
        // Exercise GPU scene compilation with the same snapshot. The PNG
        // remains software-rendered so the audit needs no window or device.
        let frame = GpuSceneCompiler::new().compile_frame(
            &session.world,
            header,
            camera,
            DESKTOP,
            cache,
            Some(&entities),
        )?;
        println!("Cavern ({x}, {y}), {} GPU quads", frame.quad_count());
        let mut image = render_world(&session.world, header, camera, cache)?;
        render_entity_scene(&mut image, &camera, cache, &entities)?;
        effects(&mut image, cache, camera, &mut particles);
        save(dir, "18_cavern_torch_lighting.png", &image)
    }

    pub(super) fn run(
        opts: &Options,
        mut session: GameSession,
        mut header: WorldHeader,
    ) -> AppResult<()> {
        let dir = &opts.out;
        let mut cache = TextureCache::new(&opts.content);
        cache.ui("Logo")?;
        for font in [
            VanillaFont::MouseText,
            VanillaFont::ItemStack,
            VanillaFont::DeathText,
            VanillaFont::CombatText,
            VanillaFont::CombatCrit,
        ] {
            cache
                .font_cache()
                .get(font)
                .ok_or_else(|| format!("cannot load {font:?} SpriteFont"))?;
        }
        fs::create_dir_all(dir)?;
        println!(
            "Screen audit for {} (seed {}, release {})",
            header.name,
            header.seed,
            tr_core::CUR_RELEASE
        );
        let spawn = session.player.spawn;
        if !session.world.bounds().contains(spawn) {
            return Err("spawn outside world".into());
        }
        // A valid spawn need not have a flat two-tile ledge. In that case
        // retain the spawn position supplied by world_to_session.
        if let Ok(feet) = demo::ground(&session, IVec2::new(spawn.x + 1, spawn.y)) {
            session.player.body.position = feet - Vec2::new(10., 42.);
        }
        equip(&mut session)?;
        header.daytime = true;
        header.time = 27000.;
        session.events.day_time = true;
        session.events.time = header.time;
        let center = player_center(&session);
        let mut screens = Screens::samples(&session)?;
        let menu_camera = Camera2D::new(center - Vec2::new(0., 115.), 2., DESKTOP);
        let mut backdrop = render_world(&session.world, &header, menu_camera, &mut cache)?;
        screens.menus(dir, &backdrop, &mut cache)?;

        let mut ui = PlayUi::new(&session);
        let mut driver = GameDriver::with_viewport(session, DESKTOP);
        driver.ui.map.set_mode(MapMode::Minimap);
        battle(dir, &mut driver, &mut ui, &header, &mut cache, false)?;
        battle(dir, &mut driver, &mut ui, &header, &mut cache, true)?;

        driver.set_viewport(DESKTOP);
        // Keep the player and vendor between the action column and the map.
        driver.camera = Camera2D::new(center - Vec2::new(108., 32.), 2., DESKTOP);
        driver.ui.inventory.open = true;
        ui.update(&mut driver, false, Vec2::ZERO);
        let terrain = render_world(&driver.session.world, &header, driver.camera, &mut cache)?;
        let mut background = terrain.clone();
        let mut entities = EntityScene::from_session(&driver.session);
        entities.hud = None;
        entities.players[0].light = [1.; 3];
        render_entity_scene(&mut background, &driver.camera, &mut cache, &entities)?;
        inventory(dir, &driver, &ui, &background, &mut cache)?;
        shop(dir, &mut driver, &mut ui, &terrain, &mut cache)?;
        screens.bestiary.open = true;
        save(
            dir,
            "14_bestiary_panel.png",
            &screens.paint(&background, &mut cache),
        )?;
        screens.bestiary.open = false;
        screens.journey.open();
        save(
            dir,
            "15_journey_powers.png",
            &screens.paint(&background, &mut cache),
        )?;
        cavern(dir, &mut driver.session, &header, &mut cache)?;

        ui.set_screen(AppScreen::Workshop);
        ui.sync_mods(&mod_verify::load_mods()?);
        ui.render(&mut backdrop, &mut cache, &driver)?;
        save(dir, "19_mods_workshop.png", &backdrop)
    }
}

const MIX_RATE: u32 = 44_100;

struct AudioOptions {
    content: PathBuf,
    out: PathBuf,
    sfx: Option<PathBuf>,
    music_index: usize,
    frames: usize,
}

impl AudioOptions {
    fn parse(mut args: impl Iterator<Item = OsString>) -> AppResult<Self> {
        use std::path::Component;

        let (mut content, mut out, mut sfx) = (None, None, None);
        let (mut music_index, mut seconds) = (0, 2.0f64);
        while let Some(flag) = args.next() {
            let key = flag.to_str().ok_or("invalid option")?;
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {key}"))?;
            match key {
                "--content-dir" => content = Some(value.into()),
                "--out" => out = Some(value.into()),
                "--sfx" => {
                    let path = PathBuf::from(value);
                    let path = path.strip_prefix("Sounds").unwrap_or(&path);
                    if path.as_os_str().is_empty()
                        || !path
                            .components()
                            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
                    {
                        return Err("--sfx must be a relative path under Sounds".into());
                    }
                    sfx = Some(path.to_owned());
                }
                "--music-index" => {
                    music_index = value
                        .to_string_lossy()
                        .parse()
                        .map_err(|_| "invalid --music-index")?
                }
                "--seconds" => {
                    seconds = value
                        .to_string_lossy()
                        .parse()
                        .map_err(|_| "invalid --seconds")?
                }
                _ => return Err(format!("unknown option {key}").into()),
            }
        }
        let frames = (seconds * f64::from(MIX_RATE)).round();
        if !(1.0..=f64::from((u32::MAX - 36) / 4)).contains(&frames) {
            return Err(
                "--seconds must produce a positive frame count that fits a stereo RIFF file".into(),
            );
        }
        Ok(Self {
            content: content.ok_or("missing --content-dir")?,
            out: out.ok_or("missing --out")?,
            sfx,
            music_index,
            frames: frames as usize,
        })
    }

    fn run(self) -> AppResult<()> {
        use tr_app::audio::{AudioClip, AudioMixer, PlayParams, encode_wav_pcm16};
        use tr_assets::{xnb, xwb};

        let sounds = self.content.join("Sounds");
        let path = match self.sfx {
            Some(name) => sounds.join(name),
            None if sounds.join("Dig_0.xnb").try_exists()? => sounds.join("Dig_0.xnb"),
            None => sounds.join("Item_1.xnb"),
        };
        let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let xnb::Asset::Sound(sound) = xnb::decode(&data)?.asset else {
            return Err("expected a SoundEffect XNB".into());
        };
        let sfx = AudioClip::from_sound_effect(&sound)?;
        println!(
            "SFX {} (format tag {}, {}-bit, {} Hz, {} ch, {} frames)",
            path.display(),
            sound.format.tag,
            sound.format.bits_per_sample,
            sfx.sample_rate,
            sfx.channels,
            sfx.frames()
        );

        let music = {
            let bytes = fs::read(self.content.join("Wave Bank.xwb"))?;
            let bank = xwb::decode(&bytes)?;
            let entry = bank.entries.get(self.music_index).ok_or_else(|| {
                format!(
                    "music index {} outside bank of {} entries",
                    self.music_index,
                    bank.entries.len()
                )
            })?;
            let clip = AudioClip::from_xwb_entry(entry)?;
            println!(
                "Music #{} ({:?}, {}-bit, {} Hz, {} ch, {} frames)",
                self.music_index,
                entry.format.codec,
                entry.format.bits_per_sample,
                clip.sample_rate,
                clip.channels,
                clip.frames()
            );
            clip
        };
        if music.frames() == 0 {
            return Err("empty music track".into());
        }
        let mut mixer = AudioMixer::with_sample_rate(MIX_RATE);
        let effect = mixer.register_clip(sfx);
        let track = mixer.register_clip(music);
        mixer.set_music_volume(0.5);
        mixer.set_music_track(Some(track), 0.);
        if !mixer.play_sfx(effect, PlayParams::default()) {
            return Err("cannot play sound effect".into());
        }
        let mut samples = vec![0; self.frames * 2];
        mixer.mix_frames(&mut samples);
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        if peak == 0 {
            return Err("silent mix".into());
        }
        let wav = encode_wav_pcm16(MIX_RATE, 2, &samples);
        fs::write(&self.out, &wav)?;
        println!(
            "{} frames at {MIX_RATE} Hz stereo PCM16, peak {peak} ({:.1}%), {} bytes -> {}",
            self.frames,
            f32::from(peak) / 327.68,
            wav.len(),
            self.out.display()
        );
        Ok(())
    }
}

#[cfg(all(feature = "gpu", not(target_os = "android")))]
fn play_config(
    mut args: impl Iterator<Item = OsString>,
) -> AppResult<tr_app::gpu_shell::PlayConfig> {
    let mut config = tr_app::gpu_shell::PlayConfig::new(PathBuf::new());
    while let Some(flag) = args.next() {
        let key = flag.to_str().ok_or("invalid option")?;
        if key == "--menu" {
            config.start_in_menu = true;
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {key}"))?;
        match key {
            "--content-dir" => config.content_dir = value.into(),
            "--world" => config.world_path = Some(value.into()),
            "--player" => config.player_path = Some(value.into()),
            "--connect" => {
                config.connect_host = Some(value.into_string().map_err(|_| "invalid host")?)
            }
            "--catalog" => config.catalog_path = Some(value.into()),
            "--recipes" => config.recipes_path = Some(value.into()),
            "--width" => {
                config.width = value
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "invalid width")?
            }
            "--height" => {
                config.height = value
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "invalid height")?
            }
            "--zoom" => {
                config.zoom = value
                    .to_string_lossy()
                    .parse()
                    .map_err(|_| "invalid zoom")?
            }
            _ => return Err(format!("unknown option {key}").into()),
        }
    }
    config.validate()?;
    Ok(config)
}

fn play(args: impl Iterator<Item = OsString>) -> AppResult<()> {
    #[cfg(all(feature = "gpu", not(target_os = "android")))]
    return tr_app::gpu_shell::run_desktop(play_config(args)?).map_err(Into::into);

    #[cfg(any(not(feature = "gpu"), target_os = "android"))]
    {
        let _ = args;
        Err("rebuild for desktop with cargo run -p tr-app --features gpu -- play --content-dir <Content>".into())
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let result = if args.first().is_some_and(|cmd| cmd == "play") {
        play(args.into_iter().skip(1))
    } else if args.first().is_some_and(|cmd| cmd == "test-audio") {
        AudioOptions::parse(args.into_iter().skip(1)).and_then(AudioOptions::run)
    } else {
        Options::parse(args.into_iter())
            .map_err(Into::into)
            .and_then(Options::run)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tr-app: {e}");
            ExitCode::FAILURE
        }
    }
}

// TileSection currently validates raw DEFLATE and exposes only the rectangle.
// Expand the validated stream with a fixed output limit for the desktop adapter.
mod live_tiles {
    use super::*;
    use tr_app::world_bridge::{WALL_ILLUMINANT, WALL_INVISIBLE};
    use tr_core::{TileId, WallId};
    use tr_protocol::packet::{BinaryReader, TileSection};
    use tr_sim::tiles::{LiquidKind, Slope, TileCell};

    struct Bits<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl Bits<'_> {
        fn read(&mut self, n: usize) -> AppResult<usize> {
            let mut value = 0;
            for i in 0..n {
                let byte = self.bytes.get(self.pos / 8).ok_or("short DEFLATE stream")?;
                value |= usize::from(byte >> (self.pos % 8) & 1) << i;
                self.pos += 1;
            }
            Ok(value)
        }
    }

    // Canonical Huffman codes grouped by length, in symbol order.
    struct Codes([Vec<usize>; 16]);

    impl Codes {
        fn new(lengths: &[usize]) -> Self {
            let mut by_len: [Vec<usize>; 16] = Default::default();
            for (symbol, &len) in lengths.iter().enumerate() {
                by_len[len].push(symbol);
            }
            Self(by_len)
        }

        fn next(&self, bits: &mut Bits<'_>) -> AppResult<usize> {
            let mut index = 0;
            for symbols in &self.0[1..] {
                index = index * 2 + bits.read(1)?;
                if let Some(&symbol) = symbols.get(index) {
                    return Ok(symbol);
                }
                index -= symbols.len();
            }
            Err("invalid DEFLATE code".into())
        }

        fn tables(bits: &mut Bits<'_>, kind: usize) -> AppResult<(Self, Self)> {
            if kind == 1 {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                return Ok((Self::new(&lengths), Self::new(&[5; 32])));
            }
            let literals = bits.read(5)? + 257;
            let distances = bits.read(5)? + 1;
            let n = bits.read(4)? + 4;
            let mut code_lengths = [0; 19];
            let order = [
                16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
            ];
            for &i in &order[..n] {
                code_lengths[i] = bits.read(3)?;
            }
            let codes = Self::new(&code_lengths);
            let mut lengths = Vec::with_capacity(literals + distances);
            while lengths.len() < literals + distances {
                let (value, count) = match codes.next(bits)? {
                    16 => (
                        *lengths.last().ok_or("missing code length")?,
                        bits.read(2)? + 3,
                    ),
                    17 => (0, bits.read(3)? + 3),
                    18 => (0, bits.read(7)? + 11),
                    length => (length, 1),
                };
                lengths.resize(lengths.len() + count, value);
            }
            Ok((
                Self::new(&lengths[..literals]),
                Self::new(&lengths[literals..]),
            ))
        }
    }

    fn inflate(section: &TileSection) -> AppResult<Vec<u8>> {
        // At most 200 x 150 cells with up to 18 bytes each, plus entity data.
        const LIMIT: usize = 1024 * 1024;
        let mut bits = Bits {
            bytes: section.compressed(),
            pos: 0,
        };
        let mut out = Vec::new();
        loop {
            let last = bits.read(1)?;
            let kind = bits.read(2)?;
            if kind == 0 {
                bits.pos = bits.pos.next_multiple_of(8);
                let len = bits.read(16)?;
                bits.read(16)?;
                let start = bits.pos / 8;
                out.extend_from_slice(&bits.bytes[start..start + len]);
                bits.pos += len * 8;
            } else {
                let (literals, distances) = Codes::tables(&mut bits, kind)?;
                loop {
                    let symbol = literals.next(&mut bits)?;
                    match symbol {
                        0..=255 => out.push(symbol as u8),
                        256 => break,
                        _ => {
                            let len = match symbol {
                                257..=264 => symbol - 254,
                                285 => 258,
                                _ => {
                                    let extra = (symbol - 261) / 4;
                                    3 + ((4 + (symbol - 265) % 4) << extra) + bits.read(extra)?
                                }
                            };
                            let code = distances.next(&mut bits)?;
                            let distance = if code < 4 {
                                code + 1
                            } else {
                                let extra = code / 2 - 1;
                                1 + ((2 + code % 2) << extra) + bits.read(extra)?
                            };
                            for _ in 0..len {
                                out.push(out[out.len() - distance]);
                            }
                        }
                    }
                    if out.len() > LIMIT {
                        return Err("oversized live tile section".into());
                    }
                }
            }
            if out.len() > LIMIT {
                return Err("oversized live tile section".into());
            }
            if last != 0 {
                return Ok(out);
            }
        }
    }

    fn read_run(
        reader: &mut BinaryReader<'_>,
        catalog: &GameCatalog,
    ) -> AppResult<(TileCell, u32)> {
        let mut flags = [0; 4];
        for byte in &mut flags {
            *byte = reader.read_u8()?;
            if *byte & 1 == 0 {
                break;
            }
        }
        let [a, b, c, d] = flags;
        let mut cell = TileCell {
            slope: match (b >> 4) & 7 {
                1 => Slope::HalfBrick,
                2 => Slope::BottomLeft,
                3 => Slope::BottomRight,
                4 => Slope::TopLeft,
                5 => Slope::TopRight,
                _ => Slope::Full,
            },
            actuator: c & 2 != 0,
            actuated: c & 4 != 0,
            wires: [b & 2 != 0, b & 4 != 0, b & 8 != 0, c & 32 != 0],
            coatings: (u8::from(d & 2 != 0) * coating::INVISIBLE)
                | (u8::from(d & 4 != 0) * WALL_INVISIBLE)
                | (u8::from(d & 8 != 0) * coating::ILLUMINANT)
                | (u8::from(d & 16 != 0) * WALL_ILLUMINANT),
            ..TileCell::empty()
        };
        if a & 2 != 0 {
            let raw = if a & 32 != 0 {
                reader.read_u16()?
            } else {
                reader.read_u8()?.into()
            };
            let id = TileId::new(raw).map_err(|_| "invalid live tile ID")?;
            cell.active = Some(id);
            (cell.frame_x, cell.frame_y) = if catalog
                .tile(id)
                .ok_or("missing tile definition")?
                .frame_important
            {
                (reader.read_i16()?, reader.read_i16()?)
            } else {
                (-1, -1)
            };
            if c & 8 != 0 {
                cell.tile_paint = reader.read_u8()?;
            }
        }
        let mut wall = 0u16;
        if a & 4 != 0 {
            wall = reader.read_u8()?.into();
            if c & 16 != 0 {
                cell.wall_paint = reader.read_u8()?;
            }
        }
        if a & 24 != 0 {
            cell.liquid_amount = reader.read_u8()?;
            cell.liquid_kind = match a & 24 {
                _ if c & 128 != 0 => LiquidKind::Shimmer,
                8 => LiquidKind::Water,
                16 => LiquidKind::Lava,
                _ => LiquidKind::Honey,
            };
        }
        if c & 64 != 0 {
            wall |= u16::from(reader.read_u8()?) << 8;
        }
        if wall != 0 {
            cell.wall = Some(WallId::new(wall).map_err(|_| "invalid live wall ID")?);
        }
        let repeats = match a >> 6 {
            1 => u32::from(reader.read_u8()?),
            2 => u32::from(reader.read_u16()?),
            _ => 0,
        };
        Ok((cell, repeats + 1))
    }

    pub(super) fn populate(
        section: &TileSection,
        tiles: &mut WorldTiles,
        catalog: &GameCatalog,
    ) -> AppResult<()> {
        let bounds = section.bounds();
        let bytes = inflate(section)?;
        let mut reader = BinaryReader::new(&bytes[12..]);
        let area = bounds.width * bounds.height;
        let mut pos = 0;
        // Network runs advance across rows and can wrap through several rows.
        // The trailing chest, sign and entity lists are irrelevant to terrain.
        while pos < area {
            let (cell, len) = read_run(&mut reader, catalog)?;
            if len > area - pos {
                return Err("live tile run exceeds section".into());
            }
            for offset in pos..pos + len {
                let x = bounds.x + (offset % bounds.width) as i32;
                let y = bounds.y + (offset / bounds.width) as i32;
                *tiles
                    .get_mut(IVec2::new(x, y))
                    .ok_or("tile outside world")? = cell;
            }
            pos += len;
        }
        tiles.clear_dirty();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(flags: &str) -> Result<Options, String> {
        let args =
            format!("render-world --world demo.wld --content-dir Content --out demo.png {flags}");
        Options::parse(args.split_whitespace().map(OsString::from))
    }

    #[test]
    fn mod_verify_accepts_independent_fixture_paths() {
        let parse_cmd = |cmd: &str| Options::parse(cmd.split_whitespace().map(OsString::from));
        for command in [
            "mod-verify",
            "mod-verify --world sample.wld",
            "mod-verify --catalog catalog.trcat",
            "mod-verify --recipes recipes.trrec",
            "mod-verify --world sample.wld --catalog catalog.trcat --recipes recipes.trrec",
        ] {
            let Source::ModVerify {
                world,
                catalog,
                recipes,
            } = parse_cmd(command).unwrap().source
            else {
                panic!("expected mod verification");
            };
            assert_eq!(
                world,
                command
                    .contains("--world")
                    .then(|| PathBuf::from("sample.wld"))
            );
            assert_eq!(
                catalog,
                command
                    .contains("--catalog")
                    .then(|| PathBuf::from("catalog.trcat"))
            );
            assert_eq!(
                recipes,
                command
                    .contains("--recipes")
                    .then(|| PathBuf::from("recipes.trrec"))
            );
        }
        for bad in [
            "--world",
            "--catalog",
            "--recipes",
            "--out shot.png",
            "--width 42",
            "--content-dir Content",
        ] {
            assert!(parse_cmd(&format!("mod-verify {bad}")).is_err(), "{bad}");
        }
    }

    #[test]
    fn mod_verify_runs_without_game_data() {
        Options::parse([OsString::from("mod-verify")].into_iter())
            .unwrap()
            .run()
            .unwrap();
    }

    #[test]
    fn screen_audit_accepts_scoped_paths_and_optional_tables() {
        let parse_cmd = |cmd: &str| Options::parse(cmd.split_whitespace().map(OsString::from));
        let base = "screen-audit --content Content --world sample.wld --out-dir shots";
        for suffix in [
            "",
            " --catalog catalog.trcat",
            " --recipes recipes.trrec",
            " --catalog catalog.trcat --recipes recipes.trrec",
        ] {
            let opts = parse_cmd(&format!("{base}{suffix}")).unwrap();
            assert_eq!(opts.content, PathBuf::from("Content"));
            assert_eq!(opts.out, PathBuf::from("shots"));
            assert_eq!((opts.width, opts.height), (1280, 720));
            let Source::Demo {
                world,
                catalog,
                recipes,
                mode: Demo::Audit,
            } = opts.source
            else {
                panic!("expected screen audit");
            };
            assert_eq!(world, PathBuf::from("sample.wld"));
            assert_eq!(
                catalog,
                suffix
                    .contains("--catalog")
                    .then(|| PathBuf::from("catalog.trcat"))
            );
            assert_eq!(
                recipes,
                suffix
                    .contains("--recipes")
                    .then(|| PathBuf::from("recipes.trrec"))
            );
        }
        for bad in [
            "screen-audit --content c --world w",
            "screen-audit --world w --out-dir o",
            "screen-audit --content c --out-dir o",
            "screen-audit --content c --world w --out o",
            "screen-audit --content c --world w --out-dir o --mobile",
            "screen-audit --content c --world w --out-dir o --width 42",
            "play-demo --content c --world w --out-dir o",
        ] {
            assert!(parse_cmd(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn menu_modes_are_scoped_and_default_to_title() {
        let parse_cmd = |cmd: &str| Options::parse(cmd.split_whitespace().map(OsString::from));
        for (suffix, expected) in [
            ("", MenuMode::Title),
            (" --mode shop", MenuMode::Shop),
            (" --mode chest", MenuMode::Chest),
        ] {
            let opts = parse_cmd(&format!(
                "menu-demo --world w --content-dir c --out o{suffix}"
            ))
            .unwrap();
            assert!(
                matches!(opts.source, Source::Demo { mode: Demo::Menu(m), .. } if m == expected)
            );
        }
        assert!(parse_cmd("menu-demo --world w --content-dir c --out o --mode invalid").is_err());
        assert!(parse_cmd("play-demo --world w --content-dir c --out o --mode title").is_err());
    }

    #[cfg(all(feature = "gpu", not(target_os = "android")))]
    #[test]
    fn menu_and_connection_play_options() {
        let config = play_config(
            "--menu --content-dir c --player p.plr --connect localhost:7777"
                .split_whitespace()
                .map(OsString::from),
        )
        .unwrap();
        assert!(config.start_in_menu);
        assert_eq!(config.player_path, Some("p.plr".into()));
        assert_eq!(config.connect_host.as_deref(), Some("localhost:7777"));
        for flags in [
            "--connect host",
            "--world w --connect host:7777",
            "--connect host:0",
        ] {
            assert!(
                play_config(
                    format!("--content-dir c {flags}")
                        .split_whitespace()
                        .map(OsString::from)
                )
                .is_err()
            );
        }
    }

    #[test]
    fn defaults_and_independent_camera_overrides() {
        let opts = parse("").unwrap();
        assert_eq!((opts.width, opts.height, opts.zoom), (1280, 720, 2.));
        assert_eq!((opts.x, opts.y), (None, None));
        let opts = parse("--y 400 --zoom 1.5").unwrap();
        assert_eq!((opts.x, opts.y, opts.zoom), (None, Some(400), 1.5));
        for invalid in [
            "--width 0",
            "--height -1",
            "--zoom NaN",
            "--zoom 0",
            "--x",
            "--other 1",
        ] {
            assert!(parse(invalid).is_err());
        }
    }
    #[test]
    fn live_options_are_scoped_to_their_command() {
        let live = |args: &str| {
            let command = format!("live-render --content-dir Content --out demo.png {args}");
            Options::parse(command.split_whitespace().map(OsString::from))
        };
        let options = live("--host localhost:7777").unwrap();
        let Source::Live {
            config, timeout, ..
        } = options.source
        else {
            panic!()
        };
        assert_eq!(config.player_name, LiveClientConfig::default().player_name);
        assert_eq!(timeout, Duration::from_secs(15));
        assert_eq!(
            (options.width, options.height, options.zoom),
            (1280, 720, 2.0)
        );
        let options =
            live("--host [::1]:7777 --timeout-ms 47 --name Ada --x 55 --zoom 1.5").unwrap();
        let Source::Live {
            host,
            config,
            timeout,
        } = options.source
        else {
            panic!()
        };
        assert_eq!(
            (host.as_str(), config.player_name.as_str(), timeout),
            ("[::1]:7777", "Ada", Duration::from_millis(47))
        );
        assert_eq!((options.x, options.y, options.zoom), (Some(55), None, 1.5));
        assert!(live("").is_err());
        for flags in [
            "--timeout-ms 0",
            "--timeout-ms -1",
            "--world demo.wld",
            "--name",
            "--zoom NaN",
        ] {
            assert!(live(&format!("--host localhost:7777 {flags}")).is_err());
        }
        assert!(parse("--host localhost:7777").is_err());
        assert_eq!(
            remaining(Instant::now()).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }

    #[derive(Default)]
    struct Replay {
        input: io::Cursor<Vec<u8>>,
        output: Vec<u8>,
    }

    impl Read for Replay {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(2);
            self.input.read(&mut buf[..n])
        }
    }

    impl Write for Replay {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn replay(body: Option<&[u8]>) -> Replay {
        let mut stream = Replay::default();
        let input = stream.input.get_mut();
        for packet in [
            Message::SetUserSlot {
                player_id: 3,
                flags: 0,
            },
            Message::WorldInfo {
                time: 1234,
                time_flags: 3,
                moon_phase: 6,
                width: 4,
                height: 2,
                spawn_x: 1,
                spawn_y: 1,
                world_surface: 1,
                rock_layer: 2,
                world_id: 43,
                world_name: "Synthetic".into(),
                game_mode: 1,
                trailing: Vec::new(),
            },
        ] {
            send(input, packet).unwrap();
        }
        if let Some(body) = body {
            // Final stored DEFLATE block with a 4x2 rectangle at the origin.
            let len = (12 + body.len()) as u16;
            let mut bytes = vec![1];
            bytes.extend(len.to_le_bytes());
            bytes.extend((!len).to_le_bytes());
            bytes.extend([0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 2, 0]);
            bytes.extend(body);
            let section = tr_protocol::packet::TileSection::decode(&bytes).unwrap();
            send(input, Message::TileSection(section)).unwrap();
        }
        send(input, Message::CompleteConnectionAndSpawn).unwrap();
        stream
    }

    #[test]
    fn live_sync_preserves_clock_expands_row_runs_and_replies_to_spawn() {
        let mut stream = replay(Some(&[64, 2, 66, 0, 4]));
        let result = sync_world(
            &mut stream,
            LiveClientConfig::default(),
            [Some(3), None],
            &GameCatalog::starter_vanilla(),
        )
        .unwrap();
        assert_eq!((result.packets, result.sections), (4, 1));
        let h = result.world.header;
        assert_eq!((h.name.as_str(), h.id, h.spawn), ("Synthetic", 43, [1, 1]));
        assert_eq!((h.width, h.height, h.surface, h.rock_layer), (4, 2, 1., 2.));
        assert!(h.daytime && h.blood_moon && !h.eclipse);
        assert_eq!((h.time, h.moon_phase, h.game_mode), (1234., 6, 1));
        let tiles = result.world.tiles;
        assert!(tiles.get(IVec2::new(2, 0)).unwrap().active.is_none());
        for p in [IVec2::new(3, 0), IVec2::new(0, 1), IVec2::new(3, 1)] {
            let cell = tiles.get(p).unwrap();
            assert_eq!(cell.active.unwrap().get(), 0);
            assert_eq!((cell.frame_x, cell.frame_y), (-1, -1));
        }
        let mut replies = stream.output.as_slice();
        let mut messages = Vec::new();
        while !replies.is_empty() {
            messages.push(receive(&mut replies).unwrap());
        }
        assert!(messages.contains(&Message::RequestTileData { x: 3, y: 1 }));
        assert!(matches!(
            messages.last(),
            Some(Message::SpawnPlayer {
                player_id: 3,
                spawn_x: 1,
                spawn_y: 1,
                ..
            })
        ));
    }

    #[test]
    fn live_sync_rejects_missing_short_and_overlong_sections() {
        for body in [None, Some(&[66u8][..]), Some(&[64, 8][..])] {
            assert!(
                sync_world(
                    &mut replay(body),
                    LiveClientConfig::default(),
                    [None, None],
                    &GameCatalog::starter_vanilla()
                )
                .is_err()
            );
        }
    }
}
