//! Live TCP multiplayer client syncing release-329 TerrariaServer TileSections into WorldTiles.

use std::io::{self, ErrorKind, Read, Write};

use tr_core::{IVec2, Rect, Vec2};
use tr_protocol::frame::{MIN_FRAME_LEN, decode_frame, encode_frame};
use tr_protocol::packet::{CONNECT_VERSION, NetworkText, PacketMessage, TileSection};
use tr_sim::tiles::WorldTiles;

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
    player_id: Option<u8>,
    requested_tiles: bool,
}

impl LiveClient {
    /// Create a client for `config` with an empty world snapshot.
    pub fn new(config: LiveClientConfig) -> Self {
        Self {
            config,
            state: LiveWorldState::default(),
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
        Ok(())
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
        0, 4, 0, 251, 255, 144, 1, 0, 0, 1, 9, 0, 246, 255, 150, 0, 0, 0, 200, 0, 150, 0, 0,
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
}
