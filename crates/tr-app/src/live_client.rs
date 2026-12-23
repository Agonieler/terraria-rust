//! Live TCP multiplayer client syncing release-329 TerrariaServer TileSections into WorldTiles.

use std::io::{self, ErrorKind, Read, Write};

use tr_core::{IVec2, Rect, TILE_COUNT, TileId, Vec2, WallId};
use tr_protocol::frame::{MIN_FRAME_LEN, decode_frame, encode_frame};
use tr_protocol::packet::{BinaryReader, CONNECT_VERSION, NetworkText, PacketMessage, TileSection};
use tr_sim::catalog::GameCatalog;
use tr_sim::tiles::{LiquidKind, Slope, TileCell, WorldTiles, coating};

use crate::world_bridge::{WALL_ILLUMINANT, WALL_INVISIBLE};

/// Client character settings used for the opening handshake replies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveClientConfig {
    pub player_name: String,
    pub skin_variant: u8,
    pub hair: u8,
    pub max_life: i16,
    pub max_mana: i16,
}

impl Default for LiveClientConfig {
    fn default() -> Self {
        Self {
            player_name: "Player".into(),
            skin_variant: 0,
            hair: 0,
            max_life: 100,
            max_mana: 20,
        }
    }
}

/// One synchronized remote player slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemotePlayer {
    pub id: u8,
    pub active: bool,
    pub name: String,
    pub position: Vec2,
    pub velocity: Vec2,
    pub life: i16,
    pub max_life: i16,
}

/// One synchronized remote NPC slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteNpc {
    pub id: i16,
    pub active: bool,
    pub npc_type: i16,
    pub position: Vec2,
    pub velocity: Vec2,
    pub life: i16,
    pub max_life: i16,
}

/// One synchronized dropped item slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteItem {
    pub id: i16,
    pub position: Vec2,
    pub velocity: Vec2,
    pub stack: i16,
    pub prefix: u8,
    pub item_type: i16,
    pub owner: Option<u8>,
}

/// One synchronized projectile slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteProjectile {
    pub id: i16,
    pub active: bool,
    pub projectile_type: i16,
    pub owner: u8,
    pub position: Vec2,
    pub velocity: Vec2,
}

/// World state accumulated while receiving release-329 packets.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveWorldState {
    pub world_name: String,
    pub world_id: i32,
    pub spawn: IVec2,
    pub surface_y: i32,
    pub rock_y: i32,
    pub tiles: WorldTiles,
    pub players: Vec<RemotePlayer>,
    pub npcs: Vec<RemoteNpc>,
    pub items: Vec<RemoteItem>,
    pub projectiles: Vec<RemoteProjectile>,
    pub chat_log: Vec<String>,
    pub time: i32,
    pub daytime: bool,
    pub moon_phase: u8,
    pub tile_edits_applied: u64,
    pub sections_received: usize,
    pub spawn_complete: bool,
    pub packets_received: usize,
}

impl Default for LiveWorldState {
    fn default() -> Self {
        Self {
            world_name: String::new(),
            world_id: 0,
            spawn: IVec2::new(0, 0),
            surface_y: 0,
            rock_y: 0,
            tiles: WorldTiles::new(0, 0),
            players: Vec::new(),
            npcs: Vec::new(),
            items: Vec::new(),
            projectiles: Vec::new(),
            chat_log: Vec::new(),
            time: 0,
            daytime: false,
            moon_phase: 0,
            tile_edits_applied: 0,
            sections_received: 0,
            spawn_complete: false,
            packets_received: 0,
        }
    }
}

/// Deterministic release-329 multiplayer handshake and world-sync state machine.
#[derive(Clone, Debug)]
pub struct LiveClient {
    config: LiveClientConfig,
    pub state: LiveWorldState,
    /// Per-tile framing importance table used to decode `TileSection` records.
    pub frame_important: Vec<bool>,
    player_id: Option<u8>,
    requested_tiles: bool,
}

impl LiveClient {
    /// Create a client for `config` with an empty world snapshot.
    pub fn new(config: LiveClientConfig) -> Self {
        Self {
            config,
            state: LiveWorldState::default(),
            frame_important: frame_important_table(&GameCatalog::starter_vanilla()),
            player_id: None,
            requested_tiles: false,
        }
    }

    /// Current accumulated world snapshot.
    pub fn state(&self) -> &LiveWorldState {
        &self.state
    }

    /// Alias for [`Self::state`].
    pub fn world(&self) -> &LiveWorldState {
        &self.state
    }

    /// Consume the client and return its accumulated world snapshot.
    pub fn into_state(self) -> LiveWorldState {
        self.state
    }

    /// Look up a synchronized player slot by ID.
    pub fn player(&self, id: u8) -> Option<&RemotePlayer> {
        self.state.players.iter().find(|player| player.id == id)
    }

    /// Replace the tile framing table from a catalog.
    pub fn set_catalog(&mut self, catalog: &GameCatalog) {
        self.frame_important = frame_important_table(catalog);
    }

    /// Build a player movement update for this client's assigned slot.
    pub fn build_player_update(
        &self,
        pos: Vec2,
        vel: Vec2,
        selected_item: u8,
        control_bits: u8,
    ) -> Option<PacketMessage> {
        let player_id = self.player_id?;
        Some(PacketMessage::PlayerUpdate {
            player_id,
            control: control_bits,
            misc: 4,
            extra_flags: [0; 2],
            selected_item,
            position: pos,
            velocity: Some(vel),
            trailing: Vec::new(),
        })
    }

    /// Build a tile or wall edit action message.
    pub fn build_tile_edit(
        &self,
        action: u8,
        x: i16,
        y: i16,
        value: i16,
        style: u8,
    ) -> PacketMessage {
        PacketMessage::TileManipulation {
            action,
            x,
            y,
            tile_type: value,
            style,
            trailing: Vec::new(),
        }
    }

    /// Build a request for the tile section containing a tile coordinate.
    pub fn build_request_section(&self, tile_x: i32, tile_y: i32) -> PacketMessage {
        PacketMessage::RequestTileData {
            x: tile_x,
            y: tile_y,
        }
    }

    /// Drive the TCP framing loop until the spawn handshake completes.
    pub fn connect_and_sync(
        stream: &mut (impl Read + Write),
        config: LiveClientConfig,
        max_packets: usize,
    ) -> io::Result<LiveWorldState> {
        let mut client = Self::new(config);
        let connect = PacketMessage::ConnectRequest {
            version: CONNECT_VERSION.into(),
        };
        write_message(stream, &connect)?;
        for _ in 0..max_packets {
            let replies = client
                .apply_message(read_message(stream)?)
                .map_err(io::Error::other)?;
            for reply in replies {
                write_message(stream, &reply)?;
            }
            if client.state.spawn_complete {
                return Ok(client.into_state());
            }
        }
        Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("packet limit {max_packets} reached before CompleteConnectionAndSpawn"),
        ))
    }

    /// Apply one received packet and return the replies to send in order.
    pub fn apply_message(&mut self, msg: PacketMessage) -> Result<Vec<PacketMessage>, String> {
        self.state.packets_received += 1;
        let mut replies = Vec::new();
        match msg {
            PacketMessage::Disconnect { reason } => {
                return Err(format!(
                    "server disconnected: {}",
                    disconnect_reason(&reason)
                ));
            }
            PacketMessage::SetUserSlot { player_id, .. } => {
                self.player_id = Some(player_id);
                let name = self.config.player_name.clone();
                let max_life = self.config.max_life;
                let player = self.player_mut(player_id);
                player.name.clone_from(&name);
                player.life = max_life;
                player.max_life = max_life;
                replies.push(PacketMessage::PlayerInfo {
                    player_id,
                    skin_variant: self.config.skin_variant,
                    hair: self.config.hair,
                    voice_variant: 0,
                    voice_pitch: 0.0,
                    name: name.clone(),
                    hair_dye: 0,
                    visibility: [0; 3],
                    colors: [[0; 3]; 7],
                    flags: [0; 3],
                });
                replies.push(PacketMessage::PlayerLife {
                    player_id,
                    life: max_life,
                    max_life,
                    trailing: Vec::new(),
                });
                replies.push(PacketMessage::PlayerMana {
                    player_id,
                    mana: self.config.max_mana,
                    max_mana: self.config.max_mana,
                    trailing: Vec::new(),
                });
                replies.push(PacketMessage::RequestWorldData);
            }
            PacketMessage::WorldInfo {
                time,
                time_flags,
                moon_phase,
                width,
                height,
                spawn_x,
                spawn_y,
                world_surface,
                rock_layer,
                world_id,
                world_name,
                ..
            } => {
                if width <= 0 || height <= 0 {
                    return Err(format!("invalid world dimensions {width}x{height}"));
                }
                let (width, height) = (width as usize, height as usize);
                let same_world = self.state.tiles.width() == width
                    && self.state.tiles.height() == height
                    && !self.state.tiles.is_empty();
                if !same_world {
                    self.state.tiles = WorldTiles::new(width, height);
                }
                self.state.world_name = world_name;
                self.state.world_id = world_id;
                self.state.spawn = IVec2::new(i32::from(spawn_x), i32::from(spawn_y));
                self.state.surface_y = i32::from(world_surface);
                self.state.rock_y = i32::from(rock_layer);
                self.state.time = time;
                self.state.daytime = time_flags & 1 != 0;
                self.state.moon_phase = moon_phase;
                if !self.requested_tiles {
                    self.requested_tiles = true;
                    replies.push(PacketMessage::RequestTileData { x: -1, y: -1 });
                }
            }
            PacketMessage::TileSection(section) => {
                self.apply_section(&section)?;
                self.state.sections_received += 1;
            }
            PacketMessage::PlayerUpdate {
                player_id,
                position,
                velocity,
                ..
            } => {
                let player = self.player_mut(player_id);
                player.position = position;
                if let Some(velocity) = velocity {
                    player.velocity = velocity;
                }
            }
            PacketMessage::PlayerActive { player_id, active } => {
                self.player_mut(player_id).active = active;
            }
            PacketMessage::PlayerLife {
                player_id,
                life,
                max_life,
                ..
            } => {
                let player = self.player_mut(player_id);
                player.life = life;
                player.max_life = max_life;
            }
            PacketMessage::TileManipulation {
                action,
                x,
                y,
                tile_type,
                style,
                ..
            } => {
                self.apply_tile_edit(action, x, y, tile_type, style);
            }
            PacketMessage::TimeSet { day_time, time, .. } => {
                self.state.daytime = day_time;
                self.state.time = time;
            }
            PacketMessage::ItemDrop {
                item_index,
                position,
                velocity,
                stack,
                prefix,
                item_type,
                ..
            } => {
                self.upsert_item(item_index, |item| {
                    item.position = position;
                    item.velocity = velocity;
                    item.stack = stack;
                    item.prefix = prefix;
                    item.item_type = item_type;
                });
            }
            PacketMessage::ItemOwner { item_index, owner } => {
                self.upsert_item(item_index, |item| {
                    item.owner = (owner != u8::MAX).then_some(owner);
                });
            }
            PacketMessage::Status { text, .. } => {
                let line = network_text_string(&text);
                if !line.is_empty() {
                    self.state.chat_log.push(line);
                }
            }
            PacketMessage::NetModule { data, .. } => {
                if let Ok(text) = String::from_utf8(data) {
                    let line = text.trim_end_matches('\0');
                    if !line.is_empty() {
                        self.state.chat_log.push(line.to_owned());
                    }
                }
            }
            PacketMessage::Raw { id, payload } => {
                self.apply_raw_message(id.get(), &payload);
            }
            PacketMessage::CompleteConnectionAndSpawn => {
                self.state.spawn_complete = true;
                let player_id = self.player_id.unwrap_or(0);
                let spawn_x = i16::try_from(self.state.spawn.x)
                    .map_err(|_| format!("spawn x {} out of range", self.state.spawn.x))?;
                let spawn_y = i16::try_from(self.state.spawn.y)
                    .map_err(|_| format!("spawn y {} out of range", self.state.spawn.y))?;
                replies.push(PacketMessage::SpawnPlayer {
                    player_id,
                    spawn_x,
                    spawn_y,
                    trailing: Vec::new(),
                });
            }
            _ => {}
        }
        Ok(replies)
    }

    fn player_mut(&mut self, id: u8) -> &mut RemotePlayer {
        let index = self.state.players.partition_point(|player| player.id < id);
        if self.state.players.get(index).is_some_and(|p| p.id == id) {
            return &mut self.state.players[index];
        }
        self.state.players.insert(
            index,
            RemotePlayer {
                id,
                ..RemotePlayer::default()
            },
        );
        &mut self.state.players[index]
    }

    fn apply_section(&mut self, section: &TileSection) -> Result<(), String> {
        let bounds = section.bounds();
        let right = usize::try_from(bounds.right())
            .map_err(|_| format!("tile section right edge {} out of range", bounds.right()))?;
        let bottom = usize::try_from(bounds.bottom())
            .map_err(|_| format!("tile section bottom edge {} out of range", bounds.bottom()))?;
        if right == 0 || bottom == 0 {
            return Err("tile section has empty bounds".into());
        }
        self.ensure_tiles_cover(bounds, right, bottom);
        let bytes = inflate_section(section.compressed())?;
        if bytes.len() < 12 {
            return Err("tile section stream is shorter than its header".into());
        }
        let width = usize::try_from(bounds.width)
            .map_err(|_| format!("tile section width {} out of range", bounds.width))?;
        let height = usize::try_from(bounds.height)
            .map_err(|_| format!("tile section height {} out of range", bounds.height))?;
        let area = width
            .checked_mul(height)
            .ok_or_else(|| "tile section area overflow".to_string())?;
        let mut reader = BinaryReader::new(&bytes[12..]);
        let mut pos = 0usize;
        while pos < area {
            let (cell, len) = read_section_run(&mut reader, &self.frame_important)?;
            let len = usize::try_from(len)
                .map_err(|_| format!("tile section run length {len} out of range"))?;
            if len == 0 || len > area - pos {
                return Err("live tile run exceeds section".into());
            }
            for offset in pos..pos + len {
                let x = bounds.x
                    + i32::try_from(offset % width)
                        .map_err(|_| "tile section x coordinate out of range".to_string())?;
                let y = bounds.y
                    + i32::try_from(offset / width)
                        .map_err(|_| "tile section y coordinate out of range".to_string())?;
                let slot = self
                    .state
                    .tiles
                    .get_mut(IVec2::new(x, y))
                    .ok_or_else(|| format!("tile ({x}, {y}) outside world"))?;
                *slot = cell;
            }
            pos += len;
        }
        self.state.tiles.clear_dirty();
        Ok(())
    }

    fn upsert_item(&mut self, id: i16, update: impl FnOnce(&mut RemoteItem)) {
        let index = self.state.items.partition_point(|item| item.id < id);
        if self
            .state
            .items
            .get(index)
            .is_some_and(|item| item.id == id)
        {
            update(&mut self.state.items[index]);
        } else {
            let mut item = RemoteItem {
                id,
                ..RemoteItem::default()
            };
            update(&mut item);
            self.state.items.insert(index, item);
        }
    }

    fn upsert_npc(&mut self, id: i16, update: impl FnOnce(&mut RemoteNpc)) {
        let index = self.state.npcs.partition_point(|npc| npc.id < id);
        if self.state.npcs.get(index).is_some_and(|npc| npc.id == id) {
            update(&mut self.state.npcs[index]);
        } else {
            let mut npc = RemoteNpc {
                id,
                active: true,
                ..RemoteNpc::default()
            };
            update(&mut npc);
            self.state.npcs.insert(index, npc);
        }
    }

    fn upsert_projectile(&mut self, id: i16, update: impl FnOnce(&mut RemoteProjectile)) {
        let index = self
            .state
            .projectiles
            .partition_point(|projectile| projectile.id < id);
        if self
            .state
            .projectiles
            .get(index)
            .is_some_and(|projectile| projectile.id == id)
        {
            update(&mut self.state.projectiles[index]);
        } else {
            let mut projectile = RemoteProjectile {
                id,
                active: true,
                ..RemoteProjectile::default()
            };
            update(&mut projectile);
            self.state.projectiles.insert(index, projectile);
        }
    }

    fn apply_tile_edit(&mut self, action: u8, x: i16, y: i16, value: i16, style: u8) {
        let pos = IVec2::new(i32::from(x), i32::from(y));
        let handled = if let Some(cell) = self.state.tiles.get_mut(pos) {
            match action {
                0 | 4 => {
                    cell.active = None;
                    cell.frame_x = -1;
                    cell.frame_y = -1;
                    cell.slope = Slope::Full;
                    cell.tile_paint = 0;
                    cell.actuated = false;
                    true
                }
                1 => {
                    if let Some(id) = u16::try_from(value)
                        .ok()
                        .and_then(|raw| TileId::new(raw).ok())
                    {
                        cell.active = Some(id);
                        cell.frame_x = -1;
                        cell.frame_y = -1;
                        cell.slope = Slope::Full;
                        cell.tile_paint = 0;
                        cell.actuated = false;
                        true
                    } else {
                        false
                    }
                }
                2 => {
                    cell.wall = None;
                    cell.wall_paint = 0;
                    true
                }
                3 => {
                    if let Some(id) = u16::try_from(value)
                        .ok()
                        .and_then(|raw| WallId::new(raw).ok())
                    {
                        cell.wall = Some(id);
                        true
                    } else {
                        false
                    }
                }
                5 => {
                    cell.wires[0] = true;
                    true
                }
                6 => {
                    cell.wires[0] = false;
                    true
                }
                7 => {
                    cell.wires[1] = true;
                    true
                }
                8 => {
                    cell.wires[1] = false;
                    true
                }
                9 => {
                    cell.wires[2] = true;
                    true
                }
                10 => {
                    cell.wires[2] = false;
                    true
                }
                11 => {
                    cell.slope = decode_slope(style);
                    true
                }
                12 => {
                    cell.wires[3] = true;
                    true
                }
                13 => {
                    cell.wires[3] = false;
                    true
                }
                14 => {
                    cell.actuator = true;
                    true
                }
                15 => {
                    cell.actuator = false;
                    true
                }
                _ => false,
            }
        } else {
            false
        };
        if handled {
            self.state.tile_edits_applied += 1;
        }
    }

    fn apply_raw_message(&mut self, id: u8, payload: &[u8]) {
        match id {
            23 => self.apply_raw_npc_update(payload),
            25 => {
                if let Some(line) = decode_raw_chat(payload).filter(|line| !line.is_empty()) {
                    self.state.chat_log.push(line);
                }
            }
            27 => self.apply_raw_projectile_update(payload),
            48 => self.apply_raw_liquid_update(payload),
            _ => {}
        }
    }

    fn apply_raw_npc_update(&mut self, payload: &[u8]) {
        let mut reader = BinaryReader::new(payload);
        let Ok(id) = reader.read_i16() else {
            return;
        };
        let position = reader.read_vec2().ok();
        let velocity = if position.is_some() && reader.remaining() >= 8 {
            reader.read_vec2().ok()
        } else {
            None
        };
        let npc_type = if reader.remaining() >= 2 {
            reader.read_i16().ok()
        } else {
            None
        };
        let life = if reader.remaining() >= 2 {
            reader.read_i16().ok()
        } else {
            None
        };
        let max_life = if reader.remaining() >= 2 {
            reader.read_i16().ok()
        } else {
            None
        };
        self.upsert_npc(id, |npc| {
            npc.active = true;
            if let Some(position) = position {
                npc.position = position;
            }
            if let Some(velocity) = velocity {
                npc.velocity = velocity;
            }
            if let Some(npc_type) = npc_type {
                npc.npc_type = npc_type;
            }
            if let Some(life) = life {
                npc.life = life;
            }
            if let Some(max_life) = max_life {
                npc.max_life = max_life;
            }
        });
    }

    fn apply_raw_projectile_update(&mut self, payload: &[u8]) {
        let mut reader = BinaryReader::new(payload);
        let Ok(id) = reader.read_i16() else {
            return;
        };
        let position = reader.read_vec2().ok();
        let velocity = if position.is_some() && reader.remaining() >= 8 {
            reader.read_vec2().ok()
        } else {
            None
        };
        let projectile_type = if reader.remaining() >= 2 {
            reader.read_i16().ok()
        } else {
            None
        };
        let owner = if reader.remaining() >= 1 {
            reader.read_u8().ok()
        } else {
            None
        };
        self.upsert_projectile(id, |projectile| {
            projectile.active = true;
            if let Some(position) = position {
                projectile.position = position;
            }
            if let Some(velocity) = velocity {
                projectile.velocity = velocity;
            }
            if let Some(projectile_type) = projectile_type {
                projectile.projectile_type = projectile_type;
            }
            if let Some(owner) = owner {
                projectile.owner = owner;
            }
        });
    }

    fn apply_raw_liquid_update(&mut self, payload: &[u8]) {
        let mut reader = BinaryReader::new(payload);
        let (Ok(x), Ok(y), Ok(amount), Ok(kind)) = (
            reader.read_i16(),
            reader.read_i16(),
            reader.read_u8(),
            reader.read_u8(),
        ) else {
            return;
        };
        let kind = match kind {
            0 => LiquidKind::Water,
            1 => LiquidKind::Lava,
            2 => LiquidKind::Honey,
            3 => LiquidKind::Shimmer,
            _ => LiquidKind::None,
        };
        self.state
            .tiles
            .set_liquid(IVec2::new(i32::from(x), i32::from(y)), kind, amount);
    }

    fn ensure_tiles_cover(&mut self, _bounds: Rect, right: usize, bottom: usize) {
        let (width, height) = (self.state.tiles.width(), self.state.tiles.height());
        if right <= width && bottom <= height {
            return;
        }
        let mut grown = WorldTiles::new(width.max(right), height.max(bottom));
        for y in 0..height {
            for x in 0..width {
                let position = IVec2::new(x as i32, y as i32);
                if let (Some(cell), Some(slot)) =
                    (self.state.tiles.get(position), grown.get_mut(position))
                {
                    *slot = *cell;
                }
            }
        }
        grown.clear_dirty();
        self.state.tiles = grown;
    }
}

fn frame_important_table(catalog: &GameCatalog) -> Vec<bool> {
    let mut table = vec![false; TILE_COUNT];
    for def in &catalog.tiles {
        let raw = usize::from(def.id.get());
        if let Some(flag) = table.get_mut(raw) {
            *flag = def.frame_important;
        }
    }
    table
}

fn decode_slope(code: u8) -> Slope {
    match code & 7 {
        1 => Slope::HalfBrick,
        2 => Slope::BottomLeft,
        3 => Slope::BottomRight,
        4 => Slope::TopLeft,
        5 => Slope::TopRight,
        _ => Slope::Full,
    }
}

struct BitReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl BitReader<'_> {
    fn read(&mut self, count: usize) -> Result<usize, String> {
        let mut value = 0usize;
        for shift in 0..count {
            let byte = self
                .bytes
                .get(self.pos / 8)
                .ok_or_else(|| "short DEFLATE stream".to_string())?;
            value |= usize::from((byte >> (self.pos % 8)) & 1) << shift;
            self.pos += 1;
        }
        Ok(value)
    }

    fn align_to_byte(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
}

struct Huffman {
    counts: [usize; 16],
    symbols: Vec<usize>,
}

impl Huffman {
    fn new(lengths: &[usize], allow_single: bool) -> Result<Self, String> {
        let mut counts = [0usize; 16];
        for &len in lengths {
            if len > 15 {
                return Err("invalid Huffman code length".into());
            }
            if len > 0 {
                counts[len] += 1;
            }
        }
        let mut space = 1i64;
        for &count in &counts[1..] {
            space = space * 2 - count as i64;
            if space < 0 {
                return Err("oversubscribed Huffman tree".into());
            }
        }
        let total: usize = counts[1..].iter().sum();
        if space != 0 && !(allow_single && total <= 1) {
            return Err("incomplete Huffman tree".into());
        }
        let mut symbols = Vec::with_capacity(total);
        for bits in 1..=15 {
            for (symbol, &len) in lengths.iter().enumerate() {
                if len == bits {
                    symbols.push(symbol);
                }
            }
        }
        Ok(Self { counts, symbols })
    }

    fn symbol(&self, bits: &mut BitReader<'_>) -> Result<usize, String> {
        let mut code = 0usize;
        let mut offset = 0usize;
        for &count in &self.counts[1..] {
            code = (code << 1) | bits.read(1)?;
            if code < count {
                return self
                    .symbols
                    .get(offset + code)
                    .copied()
                    .ok_or_else(|| "invalid Huffman code".to_string());
            }
            code -= count;
            offset += count;
        }
        Err("invalid Huffman code".into())
    }
}

fn fixed_trees() -> Result<(Huffman, Huffman), String> {
    let mut lengths = [8usize; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    Ok((
        Huffman::new(&lengths, false)?,
        Huffman::new(&[5usize; 32], false)?,
    ))
}

fn dynamic_trees(bits: &mut BitReader<'_>) -> Result<(Huffman, Huffman), String> {
    let literals = bits.read(5)? + 257;
    let distances = bits.read(5)? + 1;
    let codes = bits.read(4)? + 4;
    if literals > 286 || distances > 32 || codes > 19 {
        return Err("invalid dynamic Huffman header".into());
    }
    let order = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut code_lengths = [0usize; 19];
    for &index in &order[..codes] {
        code_lengths[index] = bits.read(3)?;
    }
    let code_tree = Huffman::new(&code_lengths, false)?;
    let total = literals + distances;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        match code_tree.symbol(bits)? {
            value @ 0..=15 => lengths.push(value),
            16 => {
                let previous = *lengths
                    .last()
                    .ok_or_else(|| "missing previous code length".to_string())?;
                let repeat = bits.read(2)? + 3;
                if lengths.len() + repeat > total {
                    return Err("code length overrun".into());
                }
                lengths.resize(lengths.len() + repeat, previous);
            }
            17 => {
                let repeat = bits.read(3)? + 3;
                if lengths.len() + repeat > total {
                    return Err("code length overrun".into());
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = bits.read(7)? + 11;
                if lengths.len() + repeat > total {
                    return Err("code length overrun".into());
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => return Err("invalid code length symbol".into()),
        }
    }
    if lengths[256] == 0 {
        return Err("missing end-of-block code".into());
    }
    Ok((
        Huffman::new(&lengths[..literals], true)?,
        Huffman::new(&lengths[literals..], true)?,
    ))
}

fn inflate_block(
    bits: &mut BitReader<'_>,
    literals: &Huffman,
    distances: &Huffman,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    const LIMIT: usize = 1024 * 1024;
    const LENGTH_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    loop {
        match literals.symbol(bits)? {
            byte @ 0..=255 => {
                if out.len() >= LIMIT {
                    return Err("oversized live tile section".into());
                }
                out.push(byte as u8);
            }
            256 => return Ok(()),
            symbol @ 257..=285 => {
                let index = symbol - 257;
                let base = LENGTH_BASE[index];
                let extra = if symbol == 285 {
                    0
                } else {
                    (index / 4).saturating_sub(1)
                };
                let length = base + bits.read(extra)?;
                let code = distances.symbol(bits)?;
                let distance = match code {
                    0..=3 => code + 1,
                    4..=29 => {
                        let extra_bits = code / 2 - 1;
                        1 + ((2 + code % 2) << extra_bits) + bits.read(extra_bits)?
                    }
                    _ => return Err("reserved DEFLATE distance code".into()),
                };
                if distance == 0 || distance > out.len() {
                    return Err("DEFLATE distance exceeds history".into());
                }
                if out.len().checked_add(length).is_none_or(|len| len > LIMIT) {
                    return Err("oversized live tile section".into());
                }
                let start = out.len() - distance;
                for source in (start..).take(length) {
                    let byte = out[source];
                    out.push(byte);
                }
            }
            _ => return Err("reserved DEFLATE length code".into()),
        }
    }
}

fn inflate_section(compressed: &[u8]) -> Result<Vec<u8>, String> {
    let mut bits = BitReader {
        bytes: compressed,
        pos: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = bits.read(1)? != 0;
        let kind = bits.read(2)?;
        match kind {
            0 => {
                bits.align_to_byte();
                let len = bits.read(16)?;
                let nlen = bits.read(16)?;
                if len ^ nlen != 0xffff {
                    return Err("invalid stored block length".into());
                }
                let start = bits.pos / 8;
                let end = start
                    .checked_add(len)
                    .ok_or_else(|| "stored block length overflow".to_string())?;
                let data = bits
                    .bytes
                    .get(start..end)
                    .ok_or_else(|| "truncated stored block".to_string())?;
                if out
                    .len()
                    .checked_add(len)
                    .is_none_or(|length| length > 1024 * 1024)
                {
                    return Err("oversized live tile section".into());
                }
                out.extend_from_slice(data);
                bits.pos = end * 8;
            }
            1 => {
                let (literals, distances) = fixed_trees()?;
                inflate_block(&mut bits, &literals, &distances, &mut out)?;
            }
            2 => {
                let (literals, distances) = dynamic_trees(&mut bits)?;
                inflate_block(&mut bits, &literals, &distances, &mut out)?;
            }
            _ => return Err("reserved DEFLATE block type".into()),
        }
        if last {
            break;
        }
    }
    if bits.pos.div_ceil(8) != compressed.len() {
        return Err("trailing bytes after DEFLATE stream".into());
    }
    Ok(out)
}

fn section_u8(reader: &mut BinaryReader<'_>) -> Result<u8, String> {
    reader
        .read_u8()
        .map_err(|e| format!("short tile section record: {e}"))
}

fn section_u16(reader: &mut BinaryReader<'_>) -> Result<u16, String> {
    reader
        .read_u16()
        .map_err(|e| format!("short tile section record: {e}"))
}

fn section_i16(reader: &mut BinaryReader<'_>) -> Result<i16, String> {
    reader
        .read_i16()
        .map_err(|e| format!("short tile section record: {e}"))
}

fn read_section_run(
    reader: &mut BinaryReader<'_>,
    frame_important: &[bool],
) -> Result<(TileCell, u32), String> {
    let mut flags = [0u8; 4];
    for byte in &mut flags {
        *byte = section_u8(reader)?;
        if *byte & 1 == 0 {
            break;
        }
    }
    let [a, b, c, d] = flags;
    let mut cell = TileCell {
        slope: decode_slope(b >> 4),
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
            section_u16(reader)?
        } else {
            u16::from(section_u8(reader)?)
        };
        let id = TileId::new(raw).map_err(|_| format!("invalid live tile ID {raw}"))?;
        cell.active = Some(id);
        if frame_important.get(id.index()).copied().unwrap_or(false) {
            cell.frame_x = section_i16(reader)?;
            cell.frame_y = section_i16(reader)?;
        } else {
            cell.frame_x = -1;
            cell.frame_y = -1;
        }
        if c & 8 != 0 {
            cell.tile_paint = section_u8(reader)?;
        }
    }
    let mut wall = 0u16;
    if a & 4 != 0 {
        wall = u16::from(section_u8(reader)?);
        if c & 16 != 0 {
            cell.wall_paint = section_u8(reader)?;
        }
    }
    if a & 24 != 0 {
        cell.liquid_amount = section_u8(reader)?;
        cell.liquid_kind = if c & 128 != 0 {
            LiquidKind::Shimmer
        } else {
            match a & 24 {
                8 => LiquidKind::Water,
                16 => LiquidKind::Lava,
                _ => LiquidKind::Honey,
            }
        };
    }
    if c & 64 != 0 {
        wall |= u16::from(section_u8(reader)?) << 8;
    }
    if wall != 0 {
        cell.wall = Some(WallId::new(wall).map_err(|_| format!("invalid live wall ID {wall}"))?);
    }
    let repeats = match a >> 6 {
        1 => u32::from(section_u8(reader)?),
        2 => u32::from(section_u16(reader)?),
        _ => 0,
    };
    Ok((cell, repeats + 1))
}

fn network_text_string(text: &NetworkText) -> String {
    match text {
        NetworkText::Literal(text) => text.clone(),
        NetworkText::Formattable {
            text,
            substitutions,
        }
        | NetworkText::LocalizationKey {
            key: text,
            substitutions,
        } => {
            let mut formatted = text.clone();
            for (index, substitution) in substitutions.iter().enumerate() {
                let value = network_text_string(substitution);
                formatted = formatted.replace(&format!("{{{index}}}"), &value);
            }
            formatted
        }
    }
}

fn decode_raw_chat(payload: &[u8]) -> Option<String> {
    let mut reader = BinaryReader::new(payload);
    match reader.read_string() {
        Ok(text) if reader.is_empty() => return Some(text),
        _ => {}
    }
    if payload.len() >= 2 {
        let mut shifted = BinaryReader::new(&payload[1..]);
        match shifted.read_string() {
            Ok(text) if shifted.is_empty() => return Some(text),
            _ => {}
        }
    }
    let text = std::str::from_utf8(payload).ok()?;
    let trimmed = text.trim_end_matches('\0');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

impl Default for LiveClient {
    fn default() -> Self {
        Self::new(LiveClientConfig::default())
    }
}

fn disconnect_reason(reason: &NetworkText) -> String {
    match reason {
        NetworkText::Literal(text) => text.clone(),
        NetworkText::Formattable { text, .. } => text.clone(),
        NetworkText::LocalizationKey { key, .. } => key.clone(),
    }
}

fn write_message(stream: &mut impl Write, message: &PacketMessage) -> io::Result<()> {
    let payload = message
        .encode()
        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    let mut frame = Vec::new();
    encode_frame(message.id(), &payload, &mut frame)
        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    stream.write_all(&frame)?;
    stream.flush()
}

fn read_message(stream: &mut impl Read) -> io::Result<PacketMessage> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header)?;
    let length = usize::from(u16::from_le_bytes(header));
    if length < MIN_FRAME_LEN {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("frame length {length} is below minimum {MIN_FRAME_LEN}"),
        ));
    }
    let mut frame = vec![0u8; length];
    frame[..2].copy_from_slice(&header);
    stream.read_exact(&mut frame[2..])?;
    let (packet, _) = decode_frame(&frame)
        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?
        .ok_or_else(|| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!("incomplete frame of {length} bytes"),
            )
        })?;
    let id = packet.id;
    PacketMessage::decode(packet).map_err(|e| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("message ID {}: {e}", id.get()),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTION: &[u8] = &[
        1, 15, 0, 240, 255, 144, 1, 0, 0, 150, 0, 0, 0, 200, 0, 150, 0, 128, 47, 117,
    ];

    fn config() -> LiveClientConfig {
        LiveClientConfig {
            player_name: "Hero".into(),
            skin_variant: 2,
            hair: 3,
            max_life: 120,
            max_mana: 40,
        }
    }

    fn world() -> PacketMessage {
        PacketMessage::WorldInfo {
            time: 1000,
            time_flags: 1,
            moon_phase: 2,
            width: 800,
            height: 400,
            spawn_x: 400,
            spawn_y: 150,
            world_surface: 320,
            rock_layer: 410,
            world_id: 1234,
            world_name: "TestWorld".into(),
            game_mode: 0,
            trailing: vec![9, 8],
        }
    }

    fn section() -> TileSection {
        TileSection::decode(SECTION).unwrap()
    }

    fn stored_section(x: i32, y: i32, width: i16, height: i16, body: &[u8]) -> TileSection {
        let mut raw = Vec::new();
        raw.extend_from_slice(&x.to_le_bytes());
        raw.extend_from_slice(&y.to_le_bytes());
        raw.extend_from_slice(&width.to_le_bytes());
        raw.extend_from_slice(&height.to_le_bytes());
        raw.extend_from_slice(body);
        let len = u16::try_from(raw.len()).unwrap();
        let mut bytes = vec![1];
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&(!len).to_le_bytes());
        bytes.extend_from_slice(&raw);
        TileSection::decode(&bytes).unwrap()
    }

    fn update(id: u8, position: Vec2, velocity: Vec2) -> PacketMessage {
        PacketMessage::PlayerUpdate {
            player_id: id,
            control: 0,
            misc: 4,
            extra_flags: [0; 2],
            selected_item: 0,
            position,
            velocity: Some(velocity),
            trailing: Vec::new(),
        }
    }

    struct MockStream {
        inbound: Vec<u8>,
        offset: usize,
        outbound: Vec<u8>,
        max_read: usize,
    }

    impl MockStream {
        fn new(messages: &[PacketMessage], max_read: usize) -> Self {
            let mut inbound = Vec::new();
            for message in messages {
                let payload = message.encode().unwrap();
                encode_frame(message.id(), &payload, &mut inbound).unwrap();
            }
            Self {
                inbound,
                offset: 0,
                outbound: Vec::new(),
                max_read,
            }
        }

        fn requests(&self) -> Vec<PacketMessage> {
            let mut bytes = self.outbound.as_slice();
            let mut messages = Vec::new();
            while !bytes.is_empty() {
                let (packet, used) = decode_frame(bytes).unwrap().unwrap();
                messages.push(PacketMessage::decode(packet).unwrap());
                bytes = &bytes[used..];
            }
            messages
        }
    }

    impl Read for MockStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let remaining = &self.inbound[self.offset..];
            if remaining.is_empty() {
                return Ok(0);
            }
            let count = buf.len().min(self.max_read).min(remaining.len());
            buf[..count].copy_from_slice(&remaining[..count]);
            self.offset += count;
            Ok(count)
        }
    }

    impl Write for MockStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.outbound.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn full_mock_handshake_syncs_world_players_and_spawn() {
        let messages = [
            PacketMessage::SetUserSlot {
                player_id: 7,
                flags: 1,
            },
            world(),
            world(),
            PacketMessage::TileSection(section()),
            PacketMessage::PlayerActive {
                player_id: 8,
                active: true,
            },
            update(8, Vec2::new(50.0, 60.0), Vec2::new(0.5, -1.0)),
            PacketMessage::PlayerLife {
                player_id: 8,
                life: 90,
                max_life: 100,
                trailing: Vec::new(),
            },
            PacketMessage::CompleteConnectionAndSpawn,
        ];
        let mut stream = MockStream::new(&messages, 1);
        let state = LiveClient::connect_and_sync(&mut stream, config(), 64).unwrap();
        assert!(state.spawn_complete);
        assert_eq!(state.packets_received, messages.len());
        assert_eq!(state.sections_received, 1);
        assert_eq!(
            (state.world_name.as_str(), state.world_id),
            ("TestWorld", 1234)
        );
        assert_eq!(state.spawn, IVec2::new(400, 150));
        assert_eq!((state.surface_y, state.rock_y), (320, 410));
        assert_eq!((state.tiles.width(), state.tiles.height()), (800, 400));
        let ids: Vec<u8> = state.players.iter().map(|p| p.id).collect();
        assert_eq!(ids, [7, 8]);
        let remote = state.players.iter().find(|p| p.id == 8).unwrap();
        assert!(remote.active);
        assert_eq!(remote.position, Vec2::new(50.0, 60.0));
        assert_eq!(remote.velocity, Vec2::new(0.5, -1.0));
        assert_eq!((remote.life, remote.max_life), (90, 100));

        let requests = stream.requests();
        let request_ids: Vec<u8> = requests.iter().map(|m| m.id().get()).collect();
        assert_eq!(request_ids, [1, 4, 16, 42, 6, 8, 12]);
        assert!(matches!(
            &requests[0],
            PacketMessage::ConnectRequest { version } if version == CONNECT_VERSION
        ));
        assert!(matches!(
            &requests[1],
            PacketMessage::PlayerInfo {
                player_id: 7,
                skin_variant: 2,
                hair: 3,
                name,
                ..
            } if name == "Hero"
        ));
        assert!(matches!(
            requests[2],
            PacketMessage::PlayerLife {
                player_id: 7,
                life: 120,
                max_life: 120,
                ..
            }
        ));
        assert!(matches!(
            requests[3],
            PacketMessage::PlayerMana {
                player_id: 7,
                mana: 40,
                max_mana: 40,
                ..
            }
        ));
        assert!(matches!(requests[4], PacketMessage::RequestWorldData));
        assert!(matches!(
            requests[5],
            PacketMessage::RequestTileData { x: -1, y: -1 }
        ));
        assert!(matches!(
            requests[6],
            PacketMessage::SpawnPlayer {
                player_id: 7,
                spawn_x: 400,
                spawn_y: 150,
                ..
            }
        ));
    }

    #[test]
    fn section_grows_uninitialized_tiles_and_spawn_reply_uses_slot() {
        let mut client = LiveClient::new(config());
        let replies = client
            .apply_message(PacketMessage::SetUserSlot {
                player_id: 2,
                flags: 0,
            })
            .unwrap();
        assert_eq!(replies.len(), 4);
        assert!(
            client
                .apply_message(PacketMessage::TileSection(section()))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            (client.state.tiles.width(), client.state.tiles.height()),
            (600, 300)
        );
        let replies = client
            .apply_message(PacketMessage::CompleteConnectionAndSpawn)
            .unwrap();
        assert!(client.state.spawn_complete);
        assert!(matches!(
            replies.as_slice(),
            [PacketMessage::SpawnPlayer {
                player_id: 2,
                spawn_x: 0,
                spawn_y: 0,
                ..
            }]
        ));
    }

    #[test]
    fn disconnect_reports_reason_directly_and_over_stream() {
        let mut client = LiveClient::new(config());
        let error = client
            .apply_message(PacketMessage::Disconnect {
                reason: NetworkText::literal("server full"),
            })
            .unwrap_err();
        assert!(error.contains("disconnected"), "{error}");
        assert!(error.contains("server full"), "{error}");

        let messages = [
            PacketMessage::SetUserSlot {
                player_id: 1,
                flags: 0,
            },
            PacketMessage::Disconnect {
                reason: NetworkText::literal("maintenance"),
            },
        ];
        let mut stream = MockStream::new(&messages, 3);
        let error = LiveClient::connect_and_sync(&mut stream, config(), 16).unwrap_err();
        assert!(error.to_string().contains("disconnected"), "{error}");
        assert!(error.to_string().contains("maintenance"), "{error}");
        assert_eq!(stream.requests().len(), 5);
    }

    #[test]
    fn packet_limit_before_spawn_is_an_error() {
        let slot = [PacketMessage::SetUserSlot {
            player_id: 1,
            flags: 0,
        }];
        let mut limited = MockStream::new(&slot, 4);
        let error = LiveClient::connect_and_sync(&mut limited, config(), 1).unwrap_err();
        assert!(error.to_string().contains("packet limit"), "{error}");
    }

    #[test]
    fn stored_section_decodes_rle_tiles_walls_liquids_slopes_wires_and_coatings() {
        let body = [
            // Run 1: tile 10 with frame, wall 257, lava, slope/wires, paints,
            // actuator and all four coatings.
            0x17, 0x2f, 0x7f, 0x1e, 10, 18, 0, 36, 0, 42, 1, 17, 128, 1,
            // Run 2: shimmer liquid only.
            9, 1, 129, 0, 200, // Run 3: six wide tile-300 cells (frame unimportant).
            0x62, 0x2c, 0x01, 5,
        ];
        let section = stored_section(10, 20, 4, 2, &body);
        let mut client = LiveClient::new(config());
        client
            .apply_message(PacketMessage::TileSection(section))
            .unwrap();
        assert_eq!(
            (client.state().tiles.width(), client.state().tiles.height()),
            (14, 22)
        );
        assert!(!client.state().tiles.has_dirty());

        let rich = client.state().tiles.get(IVec2::new(10, 20)).unwrap();
        assert_eq!(rich.active, Some(TileId::new(10).unwrap()));
        assert_eq!(rich.wall, Some(WallId::new(257).unwrap()));
        assert_eq!((rich.frame_x, rich.frame_y), (18, 36));
        assert_eq!(rich.tile_paint, 42);
        assert_eq!(rich.wall_paint, 17);
        assert_eq!(rich.liquid_kind, LiquidKind::Lava);
        assert_eq!(rich.liquid_amount, 128);
        assert_eq!(rich.slope, Slope::BottomLeft);
        assert_eq!(rich.wires, [true, true, true, true]);
        assert!(rich.actuator);
        assert!(rich.actuated);
        assert_eq!(
            rich.coatings,
            coating::INVISIBLE | WALL_INVISIBLE | coating::ILLUMINANT | WALL_ILLUMINANT
        );

        let shimmer = client.state().tiles.get(IVec2::new(11, 20)).unwrap();
        assert_eq!(shimmer.active, None);
        assert_eq!(shimmer.wall, None);
        assert_eq!(shimmer.liquid_kind, LiquidKind::Shimmer);
        assert_eq!(shimmer.liquid_amount, 200);

        let wide = TileId::new(300).unwrap();
        for position in [
            IVec2::new(12, 20),
            IVec2::new(13, 20),
            IVec2::new(10, 21),
            IVec2::new(11, 21),
            IVec2::new(12, 21),
            IVec2::new(13, 21),
        ] {
            let cell = client.state().tiles.get(position).unwrap();
            assert_eq!(cell.active, Some(wide), "at {position:?}");
            assert_eq!((cell.frame_x, cell.frame_y), (-1, -1));
            assert_eq!(cell.wall, None);
            assert_eq!(cell.liquid_kind, LiquidKind::None);
        }
    }

    #[test]
    fn set_catalog_controls_frame_important_decoding() {
        // Wide tile 300 missing from starter_vanilla: frame bytes stay opaque.
        let section = stored_section(0, 0, 1, 1, &[0x22, 0x2c, 0x01, 18, 0, 36, 0]);
        let mut client = LiveClient::new(config());
        client
            .apply_message(PacketMessage::TileSection(section.clone()))
            .unwrap();
        let cell = client.state().tiles.get(IVec2::new(0, 0)).unwrap();
        assert_eq!(cell.active, Some(TileId::new(300).unwrap()));
        assert_eq!((cell.frame_x, cell.frame_y), (-1, -1));

        let mut catalog = GameCatalog::starter_vanilla();
        let base = catalog.tiles[0];
        catalog.tiles.push(tr_sim::catalog::TileDef {
            id: TileId::new(300).unwrap(),
            frame_important: true,
            ..base
        });
        client.set_catalog(&catalog);
        assert!(client.frame_important[300]);
        client
            .apply_message(PacketMessage::TileSection(section))
            .unwrap();
        let cell = client.state().tiles.get(IVec2::new(0, 0)).unwrap();
        assert_eq!((cell.frame_x, cell.frame_y), (18, 36));

        let mut starter = GameCatalog::starter_vanilla();
        let tile10 = starter
            .tiles
            .iter_mut()
            .find(|def| def.id == TileId::new(10).unwrap())
            .unwrap();
        assert!(tile10.frame_important);
        tile10.frame_important = false;
        client.set_catalog(&starter);
        assert!(!client.frame_important[10]);
    }

    #[test]
    fn real_time_world_entities_and_chat_update_state() {
        let mut client = LiveClient::new(config());
        client.apply_message(world()).unwrap();
        assert_eq!((client.state().time, client.state().daytime), (1000, true));
        assert_eq!(client.state().moon_phase, 2);

        client
            .apply_message(PacketMessage::TileManipulation {
                action: 1,
                x: 5,
                y: 6,
                tile_type: 4,
                style: 0,
                trailing: Vec::new(),
            })
            .unwrap();
        assert_eq!(client.state().tile_edits_applied, 1);
        assert_eq!(
            client.state().tiles.get(IVec2::new(5, 6)).unwrap().active,
            Some(TileId::new(4).unwrap())
        );
        client
            .apply_message(PacketMessage::TileManipulation {
                action: 0,
                x: 5,
                y: 6,
                tile_type: 0,
                style: 0,
                trailing: Vec::new(),
            })
            .unwrap();
        assert_eq!(client.state().tile_edits_applied, 2);
        assert_eq!(
            client.state().tiles.get(IVec2::new(5, 6)).unwrap().active,
            None
        );
        client
            .apply_message(PacketMessage::TileManipulation {
                action: 3,
                x: 2,
                y: 1,
                tile_type: 2,
                style: 0,
                trailing: Vec::new(),
            })
            .unwrap();
        assert_eq!(
            client.state().tiles.get(IVec2::new(2, 1)).unwrap().wall,
            Some(WallId::new(2).unwrap())
        );
        assert_eq!(client.state().tile_edits_applied, 3);

        client
            .apply_message(PacketMessage::TimeSet {
                day_time: false,
                time: 32_400,
                trailing: Vec::new(),
            })
            .unwrap();
        assert_eq!(
            (client.state().time, client.state().daytime),
            (32_400, false)
        );

        client
            .apply_message(PacketMessage::ItemDrop {
                item_index: 3,
                position: Vec2::new(10.0, 20.0),
                velocity: Vec2::new(0.5, -1.0),
                stack: 7,
                prefix: 1,
                item_type: 29,
                trailing: Vec::new(),
            })
            .unwrap();
        client
            .apply_message(PacketMessage::ItemOwner {
                item_index: 3,
                owner: 4,
            })
            .unwrap();
        let item = client
            .state()
            .items
            .iter()
            .find(|item| item.id == 3)
            .unwrap();
        assert_eq!(item.item_type, 29);
        assert_eq!(item.stack, 7);
        assert_eq!(item.owner, Some(4));

        client
            .apply_message(PacketMessage::Status {
                status_max: 0,
                text: NetworkText::literal("hello"),
                flags: 0,
            })
            .unwrap();
        client
            .apply_message(PacketMessage::NetModule {
                module_id: 1,
                data: b"world".to_vec(),
            })
            .unwrap();
        assert_eq!(client.state().chat_log, ["hello", "world"]);

        let mut raw_npc = tr_protocol::packet::BinaryWriter::new();
        raw_npc.write_i16(13);
        raw_npc.write_vec2(Vec2::new(1.0, 2.0));
        raw_npc.write_vec2(Vec2::new(3.0, 4.0));
        raw_npc.write_i16(5);
        raw_npc.write_i16(90);
        raw_npc.write_i16(100);
        client
            .apply_message(PacketMessage::Raw {
                id: tr_core::MessageId::new(23).unwrap(),
                payload: raw_npc.into_bytes(),
            })
            .unwrap();
        let npc = client.state().npcs.iter().find(|npc| npc.id == 13).unwrap();
        assert!(npc.active);
        assert_eq!(npc.position, Vec2::new(1.0, 2.0));
        assert_eq!(npc.velocity, Vec2::new(3.0, 4.0));
        assert_eq!(npc.npc_type, 5);
        assert_eq!((npc.life, npc.max_life), (90, 100));
    }

    #[test]
    fn outgoing_action_builders_encode_valid_frames() {
        let mut client = LiveClient::new(config());
        let pos = Vec2::new(1234.5, -678.25);
        let vel = Vec2::new(0.5, -12.75);
        assert!(client.build_player_update(pos, vel, 3, 0x0f).is_none());
        client
            .apply_message(PacketMessage::SetUserSlot {
                player_id: 9,
                flags: 0,
            })
            .unwrap();
        let update = client.build_player_update(pos, vel, 3, 0x0f).unwrap();
        assert!(matches!(
            &update,
            PacketMessage::PlayerUpdate {
                player_id: 9,
                control: 0x0f,
                misc: 4,
                selected_item: 3,
                position,
                velocity: Some(velocity),
                ..
            } if *position == pos && *velocity == vel
        ));
        let edit = client.build_tile_edit(1, 10, 20, 4, 2);
        assert!(matches!(
            &edit,
            PacketMessage::TileManipulation {
                action: 1,
                x: 10,
                y: 20,
                tile_type: 4,
                style: 2,
                ..
            }
        ));
        let request = client.build_request_section(300, 150);
        assert!(matches!(
            &request,
            PacketMessage::RequestTileData { x: 300, y: 150 }
        ));
        for message in [update, edit, request] {
            let payload = message.encode().unwrap();
            let mut frame = Vec::new();
            encode_frame(message.id(), &payload, &mut frame).unwrap();
            let (packet, used) = decode_frame(&frame).unwrap().unwrap();
            assert_eq!(used, frame.len());
            assert_eq!(PacketMessage::decode(packet).unwrap(), message);
        }
    }
}
