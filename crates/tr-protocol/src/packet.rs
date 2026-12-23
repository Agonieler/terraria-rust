//! Payload readers and writers keyed by [tr_core::MessageId] (1 through 166).

mod section;
pub use section::TileSection;

use std::error::Error;
use std::fmt;
use std::str;

use tr_core::{Color, MessageId, Vec2};

/// Default version string sent by release 329 clients in `ConnectRequest`.
pub const CONNECT_VERSION: &str = "Terraria329";

/// Maximum nesting depth accepted while encoding or decoding a [`NetworkText`].
pub const MAX_NETWORK_TEXT_DEPTH: usize = 32;

/// One complete packet with its length and message ID removed from the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    pub id: tr_core::MessageId,
    pub payload: &'a [u8],
}

/// A malformed packet payload or an unencodable value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PacketError {
    /// Fewer bytes were available than the field requires.
    UnexpectedEof { needed: usize, remaining: usize },
    /// A 7-bit encoded integer was unterminated or exceeded 32 bits.
    InvalidVarInt,
    /// A length-prefixed string was not valid UTF-8.
    InvalidUtf8,
    /// A boolean byte was neither zero nor one.
    InvalidBool(u8),
    /// A network text mode byte was not 0, 1, or 2.
    InvalidNetworkTextMode(u8),
    /// Network text substitutions nested deeper than the recursion limit.
    NetworkTextTooDeep,
    /// A network text had more than 255 substitutions.
    NetworkTextTooManySubstitutions(usize),
    /// A string length could not be represented by a signed 32-bit length.
    StringTooLong(usize),
    /// A tile section has invalid compression or bounds.
    InvalidSection(&'static str),
    /// The velocity flag and optional velocity disagree.
    VelocityFlagMismatch,
    /// A fixed-layout message had unconsumed bytes at the end.
    TrailingBytes(usize),
}

impl fmt::Display for PacketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof { needed, remaining } => {
                write!(f, "needed {needed} bytes but only {remaining} remain")
            }
            Self::InvalidVarInt => write!(f, "invalid 7-bit encoded integer"),
            Self::InvalidUtf8 => write!(f, "string is not valid UTF-8"),
            Self::InvalidBool(value) => write!(f, "invalid boolean byte {value}"),
            Self::InvalidNetworkTextMode(mode) => {
                write!(f, "invalid network text mode {mode}")
            }
            Self::NetworkTextTooDeep => {
                write!(
                    f,
                    "network text exceeded depth limit {MAX_NETWORK_TEXT_DEPTH}"
                )
            }
            Self::NetworkTextTooManySubstitutions(count) => {
                write!(f, "network text has {count} substitutions, maximum is 255")
            }
            Self::StringTooLong(length) => {
                write!(f, "string length {length} exceeds signed 32-bit range")
            }
            Self::InvalidSection(reason) => write!(f, "invalid tile section: {reason}"),
            Self::VelocityFlagMismatch => write!(f, "player velocity disagrees with flags"),
            Self::TrailingBytes(count) => write!(f, "{count} trailing payload bytes"),
        }
    }
}

impl Error for PacketError {}

/// Terraria network text: literal text, a format string, or a localization key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetworkText {
    /// Plain literal text.
    Literal(String),
    /// A format string with recursive substitutions.
    Formattable {
        /// Format template.
        text: String,
        /// Replacement texts indexed by format placeholder.
        substitutions: Vec<NetworkText>,
    },
    /// A localization key with recursive substitutions.
    LocalizationKey {
        /// Localization key.
        key: String,
        /// Replacement texts indexed by format placeholder.
        substitutions: Vec<NetworkText>,
    },
}

impl NetworkText {
    /// Construct literal network text.
    pub fn literal(text: impl Into<String>) -> Self {
        Self::Literal(text.into())
    }

    /// Construct formattable network text.
    pub fn formattable(text: impl Into<String>, substitutions: Vec<Self>) -> Self {
        Self::Formattable {
            text: text.into(),
            substitutions,
        }
    }

    /// Construct localization-key network text.
    pub fn localization_key(key: impl Into<String>, substitutions: Vec<Self>) -> Self {
        Self::LocalizationKey {
            key: key.into(),
            substitutions,
        }
    }
}

impl From<&str> for NetworkText {
    fn from(text: &str) -> Self {
        Self::literal(text)
    }
}

impl From<String> for NetworkText {
    fn from(text: String) -> Self {
        Self::literal(text)
    }
}

/// Little-endian payload reader with bounds checking and no panics on input.
#[derive(Clone, Debug)]
pub struct BinaryReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> BinaryReader<'a> {
    /// Wrap a complete payload slice.
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    /// Current byte offset from the start of the payload.
    pub fn position(&self) -> usize {
        self.position
    }

    /// Number of bytes left unread.
    pub fn remaining(&self) -> usize {
        self.data.len() - self.position
    }

    /// Whether all bytes have been consumed.
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Read exactly `len` bytes or fail with the remaining count.
    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], PacketError> {
        let remaining = self.remaining();
        if len > remaining {
            return Err(PacketError::UnexpectedEof {
                needed: len,
                remaining,
            });
        }
        let end = self.position + len;
        let bytes = &self.data[self.position..end];
        self.position = end;
        Ok(bytes)
    }

    /// Consume and return all unread bytes.
    pub fn read_remaining(&mut self) -> &'a [u8] {
        let bytes = &self.data[self.position..];
        self.position = self.data.len();
        bytes
    }

    /// Require that no payload bytes remain.
    pub fn finish(self) -> Result<(), PacketError> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(PacketError::TrailingBytes(self.remaining()))
        }
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], PacketError> {
        let bytes = self.read_bytes(N)?;
        let mut array = [0u8; N];
        array.copy_from_slice(bytes);
        Ok(array)
    }

    /// Read an unsigned byte.
    pub fn read_u8(&mut self) -> Result<u8, PacketError> {
        Ok(self.read_array::<1>()?[0])
    }

    /// Read a signed byte.
    pub fn read_i8(&mut self) -> Result<i8, PacketError> {
        Ok(self.read_u8()? as i8)
    }

    /// Read a little-endian `u16`.
    pub fn read_u16(&mut self) -> Result<u16, PacketError> {
        Ok(u16::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian `i16`.
    pub fn read_i16(&mut self) -> Result<i16, PacketError> {
        Ok(i16::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian `u32`.
    pub fn read_u32(&mut self) -> Result<u32, PacketError> {
        Ok(u32::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian `i32`.
    pub fn read_i32(&mut self) -> Result<i32, PacketError> {
        Ok(i32::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian `u64`.
    pub fn read_u64(&mut self) -> Result<u64, PacketError> {
        Ok(u64::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian `i64`.
    pub fn read_i64(&mut self) -> Result<i64, PacketError> {
        Ok(i64::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian IEEE-754 single precision float.
    pub fn read_f32(&mut self) -> Result<f32, PacketError> {
        Ok(f32::from_le_bytes(self.read_array()?))
    }

    /// Read a little-endian IEEE-754 double precision float.
    pub fn read_f64(&mut self) -> Result<f64, PacketError> {
        Ok(f64::from_le_bytes(self.read_array()?))
    }

    /// Read a boolean stored as zero or one.
    pub fn read_bool(&mut self) -> Result<bool, PacketError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(PacketError::InvalidBool(other)),
        }
    }

    /// Read a 7-bit length-prefixed unsigned integer.
    pub fn read_7bit_int(&mut self) -> Result<u32, PacketError> {
        let mut value = 0u32;
        for index in 0..5 {
            let byte = self.read_u8()?;
            if index == 4 && byte > 0x0F {
                return Err(PacketError::InvalidVarInt);
            }
            value |= u32::from(byte & 0x7F) << (index * 7);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(PacketError::InvalidVarInt)
    }

    /// Read a 7-bit length-prefixed UTF-8 string.
    pub fn read_string(&mut self) -> Result<String, PacketError> {
        let length = self.read_7bit_int()? as usize;
        if length > i32::MAX as usize {
            return Err(PacketError::InvalidVarInt);
        }
        let bytes = self.read_bytes(length)?;
        let text = str::from_utf8(bytes).map_err(|_| PacketError::InvalidUtf8)?;
        Ok(text.to_owned())
    }

    /// Read a pair of little-endian `f32` components.
    pub fn read_vec2(&mut self) -> Result<Vec2, PacketError> {
        let x = self.read_f32()?;
        let y = self.read_f32()?;
        Ok(Vec2::new(x, y))
    }

    /// Read four channels in RGBA byte order.
    pub fn read_color(&mut self) -> Result<Color, PacketError> {
        let [r, g, b, a] = self.read_array()?;
        Ok(Color::rgba(r, g, b, a))
    }

    /// Read a network text value with a recursion depth guard.
    pub fn read_network_text(&mut self) -> Result<NetworkText, PacketError> {
        self.read_network_text_at(0)
    }

    fn read_network_text_at(&mut self, depth: usize) -> Result<NetworkText, PacketError> {
        if depth >= MAX_NETWORK_TEXT_DEPTH {
            return Err(PacketError::NetworkTextTooDeep);
        }

        let mode = self.read_u8()?;
        if mode > 2 {
            return Err(PacketError::InvalidNetworkTextMode(mode));
        }
        let text = self.read_string()?;
        if mode == 0 {
            return Ok(NetworkText::Literal(text));
        }

        let count = usize::from(self.read_u8()?);
        let mut substitutions = Vec::with_capacity(count);
        for _ in 0..count {
            substitutions.push(self.read_network_text_at(depth + 1)?);
        }
        if mode == 1 {
            Ok(NetworkText::Formattable {
                text,
                substitutions,
            })
        } else {
            Ok(NetworkText::LocalizationKey {
                key: text,
                substitutions,
            })
        }
    }
}

/// Little-endian payload writer with 7-bit lengths and network text support.
#[derive(Clone, Debug, Default)]
pub struct BinaryWriter {
    bytes: Vec<u8>,
}

impl BinaryWriter {
    /// Create an empty payload writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a writer with space reserved for `capacity` bytes.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
        }
    }

    /// Borrow the bytes written so far.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Number of bytes written so far.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether no bytes have been written.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Finish writing and return the accumulated payload.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Append raw bytes.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// Write an unsigned byte.
    pub fn write_u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    /// Write a signed byte.
    pub fn write_i8(&mut self, value: i8) {
        self.write_u8(value as u8);
    }

    /// Write a little-endian `u16`.
    pub fn write_u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian `i16`.
    pub fn write_i16(&mut self, value: i16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian `u32`.
    pub fn write_u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian `i32`.
    pub fn write_i32(&mut self, value: i32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian `u64`.
    pub fn write_u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian `i64`.
    pub fn write_i64(&mut self, value: i64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian IEEE-754 single precision float.
    pub fn write_f32(&mut self, value: f32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a little-endian IEEE-754 double precision float.
    pub fn write_f64(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Write a boolean as zero or one.
    pub fn write_bool(&mut self, value: bool) {
        self.write_u8(u8::from(value));
    }

    /// Write a 7-bit encoded unsigned integer.
    pub fn write_7bit_int(&mut self, mut value: u32) {
        while value >= 0x80 {
            self.write_u8((value as u8) | 0x80);
            value >>= 7;
        }
        self.write_u8(value as u8);
    }

    /// Write a 7-bit length-prefixed UTF-8 string.
    pub fn write_string(&mut self, value: &str) -> Result<(), PacketError> {
        let length = value.len();
        if length > i32::MAX as usize {
            return Err(PacketError::StringTooLong(length));
        }
        self.write_7bit_int(length as u32);
        self.write_bytes(value.as_bytes());
        Ok(())
    }

    /// Write a two-component vector as little-endian `f32` values.
    pub fn write_vec2(&mut self, value: Vec2) {
        self.write_f32(value.x);
        self.write_f32(value.y);
    }

    /// Write a color as four bytes in RGBA order.
    pub fn write_color(&mut self, value: Color) {
        self.write_bytes(&value.to_rgba8());
    }

    /// Write a network text value with depth and substitution-count checks.
    pub fn write_network_text(&mut self, value: &NetworkText) -> Result<(), PacketError> {
        self.write_network_text_at(value, 0)
    }

    fn write_network_text_at(
        &mut self,
        value: &NetworkText,
        depth: usize,
    ) -> Result<(), PacketError> {
        if depth >= MAX_NETWORK_TEXT_DEPTH {
            return Err(PacketError::NetworkTextTooDeep);
        }

        match value {
            NetworkText::Literal(text) => {
                self.write_u8(0);
                self.write_string(text)?;
            }
            NetworkText::Formattable {
                text,
                substitutions,
            } => {
                self.write_u8(1);
                self.write_string(text)?;
                self.write_substitutions(substitutions, depth)?;
            }
            NetworkText::LocalizationKey { key, substitutions } => {
                self.write_u8(2);
                self.write_string(key)?;
                self.write_substitutions(substitutions, depth)?;
            }
        }
        Ok(())
    }

    fn write_substitutions(
        &mut self,
        substitutions: &[NetworkText],
        depth: usize,
    ) -> Result<(), PacketError> {
        if substitutions.len() > usize::from(u8::MAX) {
            return Err(PacketError::NetworkTextTooManySubstitutions(
                substitutions.len(),
            ));
        }
        self.write_u8(substitutions.len() as u8);
        for substitution in substitutions {
            self.write_network_text_at(substitution, depth + 1)?;
        }
        Ok(())
    }
}

/// Typed release-329 message payloads plus a raw fallback for every other ID.
#[derive(Clone, Debug, PartialEq)]
pub enum PacketMessage {
    /// Message 1: client version announcement.
    ConnectRequest {
        /// Version string, normally [`CONNECT_VERSION`].
        version: String,
    },
    /// Message 2: disconnect reason.
    Disconnect {
        /// Localized or literal disconnect text.
        reason: NetworkText,
    },
    /// Message 3: server assigns the client player slot.
    SetUserSlot {
        /// Assigned zero-based player index.
        player_id: u8,
        /// Server options, preserved as a bit field.
        flags: u8,
    },
    /// Message 4: character identity, voice and appearance.
    PlayerInfo {
        player_id: u8,
        skin_variant: u8,
        hair: u8,
        voice_variant: u8,
        voice_pitch: f32,
        name: String,
        hair_dye: u8,
        /// Accessory and miscellaneous visibility bits.
        visibility: [u8; 3],
        /// RGB triples for hair, eyes, skin, shirt, undershirt, pants and shoes.
        colors: [[u8; 3]; 7],
        /// Difficulty and permanent character upgrades.
        flags: [u8; 3],
    },
    /// Message 5: inventory slot contents.
    InventorySlot {
        player_id: u8,
        slot: i16,
        stack: i16,
        prefix: u8,
        item_type: i16,
        flags: u8,
    },
    /// Message 6: client requests world metadata.
    RequestWorldData,
    /// Message 7: world metadata plus preserved trailing bytes.
    WorldInfo {
        time: i32,
        time_flags: u8,
        moon_phase: u8,
        width: i16,
        height: i16,
        spawn_x: i16,
        spawn_y: i16,
        world_surface: i16,
        rock_layer: i16,
        world_id: i32,
        world_name: String,
        game_mode: u8,
        /// GUID, generator version and remaining world state.
        trailing: Vec<u8>,
    },
    /// Message 8: request initial tiles. (-1, -1) selects world spawn.
    RequestTileData { x: i32, y: i32 },
    /// Message 9: progress status text and maximum value.
    Status {
        status_max: i32,
        text: NetworkText,
        flags: u8,
    },
    /// Message 10: raw DEFLATE stream with the section bounds inside it.
    TileSection(TileSection),
    /// Message 11: framing rectangle in section coordinates.
    SectionTileFrame {
        start_x: i16,
        start_y: i16,
        end_x: i16,
        end_y: i16,
    },
    /// Message 12: spawn a player at a tile coordinate.
    SpawnPlayer {
        /// Player index.
        player_id: u8,
        /// Spawn tile X coordinate.
        spawn_x: i16,
        /// Spawn tile Y coordinate.
        spawn_y: i16,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 13: player position and velocity update.
    PlayerUpdate {
        /// Player index.
        player_id: u8,
        /// Control bit flags.
        control: u8,
        /// Miscellaneous state bit flags.
        misc: u8,
        /// Two more bytes of control and state flags.
        extra_flags: [u8; 2],
        selected_item: u8,
        /// Position in world pixels.
        position: Vec2,
        /// Present when bit 2 of misc is set.
        velocity: Option<Vec2>,
        /// Conditional or unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 14: player active state.
    PlayerActive {
        /// Player index.
        player_id: u8,
        /// Whether the player is active in the world.
        active: bool,
    },
    /// Message 16: player life values.
    PlayerLife {
        /// Player index.
        player_id: u8,
        /// Current life.
        life: i16,
        /// Maximum life.
        max_life: i16,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 17: tile edit, wall edit, wire, or related manipulation.
    TileManipulation {
        /// Manipulation action code.
        action: u8,
        /// Tile X coordinate.
        x: i16,
        /// Tile Y coordinate.
        y: i16,
        /// Tile or wall type involved.
        tile_type: i16,
        /// Style/variant byte.
        style: u8,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 18: world time of day.
    TimeSet {
        /// Whether it is daytime.
        day_time: bool,
        /// World time in ticks.
        time: i32,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 19: toggle a door.
    ToggleDoor {
        /// Player index.
        player_id: u8,
        /// Tile X coordinate.
        x: i16,
        /// Tile Y coordinate.
        y: i16,
        /// Door direction/action byte.
        direction: u8,
    },
    /// Message 21: dropped item state.
    ItemDrop {
        /// Item slot index.
        item_index: i16,
        /// Position in world pixels.
        position: Vec2,
        /// Velocity in pixels per tick.
        velocity: Vec2,
        /// Item stack count.
        stack: i16,
        /// Item prefix ID.
        prefix: u8,
        /// Item type ID.
        item_type: i16,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 22: item owner assignment.
    ItemOwner {
        /// Item slot index.
        item_index: i16,
        /// Owner player index, or a no-owner sentinel.
        owner: u8,
    },
    /// Message 28: player strike against an NPC.
    NpcStrike {
        /// NPC slot index.
        npc_index: i16,
        /// Damage amount.
        damage: i16,
        /// Knockback strength.
        knockback: f32,
        /// Hit direction byte.
        hit_direction: u8,
        /// Whether the hit was critical.
        crit: bool,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 32: one chest slot. Unlike player inventory, the slot
    /// number is a single byte and there is no final flags byte.
    ChestItem {
        chest: i16,
        slot: u8,
        stack: i16,
        prefix: u8,
        item_type: i16,
    },
    /// Message 42: player mana values.
    PlayerMana {
        /// Player index.
        player_id: u8,
        /// Current mana.
        mana: i16,
        /// Maximum mana.
        max_mana: i16,
        /// Unparsed extension bytes preserved verbatim.
        trailing: Vec<u8>,
    },
    /// Message 49: connection and spawn handshake completed.
    CompleteConnectionAndSpawn,
    /// Message 82: net module identifier followed by module-specific payload.
    NetModule {
        /// Network module identifier.
        module_id: u16,
        /// Module-specific bytes.
        data: Vec<u8>,
    },
    /// Message 155: number of slots in a chest delivered with a section.
    ChestSize { chest: i16, slots: i16 },
    /// Any message ID without a typed codec in this crate.
    Raw {
        /// Validated message ID.
        id: MessageId,
        /// Opaque payload bytes.
        payload: Vec<u8>,
    },
}

fn message_id(raw: u8) -> MessageId {
    MessageId::new(raw).expect("typed packet message ID is in range")
}

impl PacketMessage {
    /// Return the validated message ID for this value.
    pub fn id(&self) -> MessageId {
        match self {
            Self::ConnectRequest { .. } => message_id(1),
            Self::Disconnect { .. } => message_id(2),
            Self::SetUserSlot { .. } => message_id(3),
            Self::PlayerInfo { .. } => message_id(4),
            Self::InventorySlot { .. } => message_id(5),
            Self::RequestWorldData => message_id(6),
            Self::WorldInfo { .. } => message_id(7),
            Self::RequestTileData { .. } => message_id(8),
            Self::Status { .. } => message_id(9),
            Self::TileSection(_) => message_id(10),
            Self::SectionTileFrame { .. } => message_id(11),
            Self::SpawnPlayer { .. } => message_id(12),
            Self::PlayerUpdate { .. } => message_id(13),
            Self::PlayerActive { .. } => message_id(14),
            Self::PlayerLife { .. } => message_id(16),
            Self::TileManipulation { .. } => message_id(17),
            Self::TimeSet { .. } => message_id(18),
            Self::ToggleDoor { .. } => message_id(19),
            Self::ItemDrop { .. } => message_id(21),
            Self::ItemOwner { .. } => message_id(22),
            Self::NpcStrike { .. } => message_id(28),
            Self::ChestItem { .. } => message_id(32),
            Self::PlayerMana { .. } => message_id(42),
            Self::CompleteConnectionAndSpawn => message_id(49),
            Self::NetModule { .. } => message_id(82),
            Self::ChestSize { .. } => message_id(155),
            Self::Raw { id, .. } => *id,
        }
    }

    /// Encode the message payload, excluding the length and message ID header.
    pub fn encode(&self) -> Result<Vec<u8>, PacketError> {
        let mut writer = BinaryWriter::new();
        match self {
            Self::ConnectRequest { version } => {
                writer.write_string(version)?;
            }
            Self::Disconnect { reason } => {
                writer.write_network_text(reason)?;
            }
            Self::SetUserSlot { player_id, flags } => {
                writer.write_u8(*player_id);
                writer.write_u8(*flags);
            }
            Self::PlayerInfo {
                player_id,
                skin_variant,
                hair,
                voice_variant,
                voice_pitch,
                name,
                hair_dye,
                visibility,
                colors,
                flags,
            } => {
                writer.write_bytes(&[*player_id, *skin_variant, *hair, *voice_variant]);
                writer.write_f32(*voice_pitch);
                writer.write_string(name)?;
                writer.write_u8(*hair_dye);
                writer.write_bytes(visibility);
                writer.write_bytes(colors.as_flattened());
                writer.write_bytes(flags);
            }
            Self::InventorySlot {
                player_id,
                slot,
                stack,
                prefix,
                item_type,
                flags,
            } => {
                writer.write_u8(*player_id);
                writer.write_i16(*slot);
                writer.write_i16(*stack);
                writer.write_u8(*prefix);
                writer.write_i16(*item_type);
                writer.write_u8(*flags);
            }
            Self::RequestWorldData => {}
            Self::WorldInfo {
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
                game_mode,
                trailing,
            } => {
                writer.write_i32(*time);
                writer.write_u8(*time_flags);
                writer.write_u8(*moon_phase);
                for value in [width, height, spawn_x, spawn_y, world_surface, rock_layer] {
                    writer.write_i16(*value);
                }
                writer.write_i32(*world_id);
                writer.write_string(world_name)?;
                writer.write_u8(*game_mode);
                writer.write_bytes(trailing);
            }
            Self::RequestTileData { x, y } => {
                writer.write_i32(*x);
                writer.write_i32(*y);
            }
            Self::Status {
                status_max,
                text,
                flags,
            } => {
                writer.write_i32(*status_max);
                writer.write_network_text(text)?;
                writer.write_u8(*flags);
            }
            Self::TileSection(section) => writer.write_bytes(section.compressed()),
            Self::SectionTileFrame {
                start_x,
                start_y,
                end_x,
                end_y,
            } => {
                for coord in [start_x, start_y, end_x, end_y] {
                    writer.write_i16(*coord);
                }
            }
            Self::SpawnPlayer {
                player_id,
                spawn_x,
                spawn_y,
                trailing,
            } => {
                writer.write_u8(*player_id);
                writer.write_i16(*spawn_x);
                writer.write_i16(*spawn_y);
                writer.write_bytes(trailing);
            }
            Self::PlayerUpdate {
                player_id,
                control,
                misc,
                extra_flags,
                selected_item,
                position,
                velocity,
                trailing,
            } => {
                writer.write_u8(*player_id);
                writer.write_u8(*control);
                writer.write_u8(*misc);
                writer.write_bytes(extra_flags);
                writer.write_u8(*selected_item);
                writer.write_vec2(*position);
                if (*misc & 4 != 0) != velocity.is_some() {
                    return Err(PacketError::VelocityFlagMismatch);
                }
                if let Some(v) = velocity {
                    writer.write_vec2(*v);
                }
                writer.write_bytes(trailing);
            }
            Self::PlayerActive { player_id, active } => {
                writer.write_u8(*player_id);
                writer.write_bool(*active);
            }
            Self::PlayerLife {
                player_id,
                life,
                max_life,
                trailing,
            } => {
                writer.write_u8(*player_id);
                writer.write_i16(*life);
                writer.write_i16(*max_life);
                writer.write_bytes(trailing);
            }
            Self::TileManipulation {
                action,
                x,
                y,
                tile_type,
                style,
                trailing,
            } => {
                writer.write_u8(*action);
                writer.write_i16(*x);
                writer.write_i16(*y);
                writer.write_i16(*tile_type);
                writer.write_u8(*style);
                writer.write_bytes(trailing);
            }
            Self::TimeSet {
                day_time,
                time,
                trailing,
            } => {
                writer.write_bool(*day_time);
                writer.write_i32(*time);
                writer.write_bytes(trailing);
            }
            Self::ToggleDoor {
                player_id,
                x,
                y,
                direction,
            } => {
                writer.write_u8(*player_id);
                writer.write_i16(*x);
                writer.write_i16(*y);
                writer.write_u8(*direction);
            }
            Self::ItemDrop {
                item_index,
                position,
                velocity,
                stack,
                prefix,
                item_type,
                trailing,
            } => {
                writer.write_i16(*item_index);
                writer.write_vec2(*position);
                writer.write_vec2(*velocity);
                writer.write_i16(*stack);
                writer.write_u8(*prefix);
                writer.write_i16(*item_type);
                writer.write_bytes(trailing);
            }
            Self::ItemOwner { item_index, owner } => {
                writer.write_i16(*item_index);
                writer.write_u8(*owner);
            }
            Self::NpcStrike {
                npc_index,
                damage,
                knockback,
                hit_direction,
                crit,
                trailing,
            } => {
                writer.write_i16(*npc_index);
                writer.write_i16(*damage);
                writer.write_f32(*knockback);
                writer.write_u8(*hit_direction);
                writer.write_bool(*crit);
                writer.write_bytes(trailing);
            }
            Self::ChestItem {
                chest,
                slot,
                stack,
                prefix,
                item_type,
            } => {
                writer.write_i16(*chest);
                writer.write_u8(*slot);
                writer.write_i16(*stack);
                writer.write_u8(*prefix);
                writer.write_i16(*item_type);
            }
            Self::PlayerMana {
                player_id,
                mana,
                max_mana,
                trailing,
            } => {
                writer.write_u8(*player_id);
                writer.write_i16(*mana);
                writer.write_i16(*max_mana);
                writer.write_bytes(trailing);
            }
            Self::CompleteConnectionAndSpawn => {}
            Self::NetModule { module_id, data } => {
                writer.write_u16(*module_id);
                writer.write_bytes(data);
            }
            Self::ChestSize { chest, slots } => {
                writer.write_i16(*chest);
                writer.write_i16(*slots);
            }
            Self::Raw { payload, .. } => {
                writer.write_bytes(payload);
            }
        }
        Ok(writer.into_bytes())
    }

    /// Decode one packet payload according to its validated message ID.
    pub fn decode(packet: Packet<'_>) -> Result<Self, PacketError> {
        let mut reader = BinaryReader::new(packet.payload);
        let message = match packet.id.get() {
            1 => {
                let version = reader.read_string()?;
                reader.finish()?;
                Self::ConnectRequest { version }
            }
            2 => {
                let reason = reader.read_network_text()?;
                reader.finish()?;
                Self::Disconnect { reason }
            }
            3 => {
                let player_id = reader.read_u8()?;
                let flags = reader.read_u8()?;
                reader.finish()?;
                Self::SetUserSlot { player_id, flags }
            }
            4 => {
                let player_id = reader.read_u8()?;
                let skin_variant = reader.read_u8()?;
                let hair = reader.read_u8()?;
                let voice_variant = reader.read_u8()?;
                let voice_pitch = reader.read_f32()?;
                let name = reader.read_string()?;
                let hair_dye = reader.read_u8()?;
                let visibility = reader.read_array()?;
                let mut colors = [[0; 3]; 7];
                for color in &mut colors {
                    *color = reader.read_array()?;
                }
                let flags = reader.read_array()?;
                reader.finish()?;
                Self::PlayerInfo {
                    player_id,
                    skin_variant,
                    hair,
                    voice_variant,
                    voice_pitch,
                    name,
                    hair_dye,
                    visibility,
                    colors,
                    flags,
                }
            }
            5 => {
                let player_id = reader.read_u8()?;
                let slot = reader.read_i16()?;
                let stack = reader.read_i16()?;
                let prefix = reader.read_u8()?;
                let item_type = reader.read_i16()?;
                let flags = reader.read_u8()?;
                reader.finish()?;
                Self::InventorySlot {
                    player_id,
                    slot,
                    stack,
                    prefix,
                    item_type,
                    flags,
                }
            }
            6 => {
                reader.finish()?;
                Self::RequestWorldData
            }
            7 => Self::WorldInfo {
                time: reader.read_i32()?,
                time_flags: reader.read_u8()?,
                moon_phase: reader.read_u8()?,
                width: reader.read_i16()?,
                height: reader.read_i16()?,
                spawn_x: reader.read_i16()?,
                spawn_y: reader.read_i16()?,
                world_surface: reader.read_i16()?,
                rock_layer: reader.read_i16()?,
                world_id: reader.read_i32()?,
                world_name: reader.read_string()?,
                game_mode: reader.read_u8()?,
                trailing: reader.read_remaining().to_vec(),
            },
            8 => {
                let x = reader.read_i32()?;
                let y = reader.read_i32()?;
                reader.finish()?;
                Self::RequestTileData { x, y }
            }
            9 => {
                let status_max = reader.read_i32()?;
                let text = reader.read_network_text()?;
                let flags = reader.read_u8()?;
                reader.finish()?;
                Self::Status {
                    status_max,
                    text,
                    flags,
                }
            }
            10 => Self::TileSection(TileSection::decode(packet.payload)?),
            11 => {
                let start_x = reader.read_i16()?;
                let start_y = reader.read_i16()?;
                let end_x = reader.read_i16()?;
                let end_y = reader.read_i16()?;
                reader.finish()?;
                Self::SectionTileFrame {
                    start_x,
                    start_y,
                    end_x,
                    end_y,
                }
            }
            12 => {
                let player_id = reader.read_u8()?;
                let spawn_x = reader.read_i16()?;
                let spawn_y = reader.read_i16()?;
                let trailing = reader.read_remaining().to_vec();
                Self::SpawnPlayer {
                    player_id,
                    spawn_x,
                    spawn_y,
                    trailing,
                }
            }
            13 => {
                let player_id = reader.read_u8()?;
                let control = reader.read_u8()?;
                let misc = reader.read_u8()?;
                let extra_flags = reader.read_array()?;
                let selected_item = reader.read_u8()?;
                let position = reader.read_vec2()?;
                let velocity = if misc & 4 != 0 {
                    Some(reader.read_vec2()?)
                } else {
                    None
                };
                let trailing = reader.read_remaining().to_vec();
                Self::PlayerUpdate {
                    player_id,
                    control,
                    misc,
                    extra_flags,
                    selected_item,
                    position,
                    velocity,
                    trailing,
                }
            }
            14 => {
                let player_id = reader.read_u8()?;
                let active = reader.read_bool()?;
                reader.finish()?;
                Self::PlayerActive { player_id, active }
            }
            16 => {
                let player_id = reader.read_u8()?;
                let life = reader.read_i16()?;
                let max_life = reader.read_i16()?;
                let trailing = reader.read_remaining().to_vec();
                Self::PlayerLife {
                    player_id,
                    life,
                    max_life,
                    trailing,
                }
            }
            17 => {
                let action = reader.read_u8()?;
                let x = reader.read_i16()?;
                let y = reader.read_i16()?;
                let tile_type = reader.read_i16()?;
                let style = reader.read_u8()?;
                let trailing = reader.read_remaining().to_vec();
                Self::TileManipulation {
                    action,
                    x,
                    y,
                    tile_type,
                    style,
                    trailing,
                }
            }
            18 => {
                let day_time = reader.read_bool()?;
                let time = reader.read_i32()?;
                let trailing = reader.read_remaining().to_vec();
                Self::TimeSet {
                    day_time,
                    time,
                    trailing,
                }
            }
            19 => {
                let player_id = reader.read_u8()?;
                let x = reader.read_i16()?;
                let y = reader.read_i16()?;
                let direction = reader.read_u8()?;
                reader.finish()?;
                Self::ToggleDoor {
                    player_id,
                    x,
                    y,
                    direction,
                }
            }
            21 => {
                let item_index = reader.read_i16()?;
                let position = reader.read_vec2()?;
                let velocity = reader.read_vec2()?;
                let stack = reader.read_i16()?;
                let prefix = reader.read_u8()?;
                let item_type = reader.read_i16()?;
                let trailing = reader.read_remaining().to_vec();
                Self::ItemDrop {
                    item_index,
                    position,
                    velocity,
                    stack,
                    prefix,
                    item_type,
                    trailing,
                }
            }
            22 => {
                let item_index = reader.read_i16()?;
                let owner = reader.read_u8()?;
                reader.finish()?;
                Self::ItemOwner { item_index, owner }
            }
            28 => {
                let npc_index = reader.read_i16()?;
                let damage = reader.read_i16()?;
                let knockback = reader.read_f32()?;
                let hit_direction = reader.read_u8()?;
                let crit = reader.read_bool()?;
                let trailing = reader.read_remaining().to_vec();
                Self::NpcStrike {
                    npc_index,
                    damage,
                    knockback,
                    hit_direction,
                    crit,
                    trailing,
                }
            }
            32 => {
                let chest = reader.read_i16()?;
                let slot = reader.read_u8()?;
                let stack = reader.read_i16()?;
                let prefix = reader.read_u8()?;
                let item_type = reader.read_i16()?;
                reader.finish()?;
                Self::ChestItem {
                    chest,
                    slot,
                    stack,
                    prefix,
                    item_type,
                }
            }
            42 => {
                let player_id = reader.read_u8()?;
                let mana = reader.read_i16()?;
                let max_mana = reader.read_i16()?;
                let trailing = reader.read_remaining().to_vec();
                Self::PlayerMana {
                    player_id,
                    mana,
                    max_mana,
                    trailing,
                }
            }
            49 => {
                reader.finish()?;
                Self::CompleteConnectionAndSpawn
            }
            82 => {
                let module_id = reader.read_u16()?;
                let data = reader.read_remaining().to_vec();
                Self::NetModule { module_id, data }
            }
            155 => {
                let chest = reader.read_i16()?;
                let slots = reader.read_i16()?;
                reader.finish()?;
                Self::ChestSize { chest, slots }
            }
            _ => Self::Raw {
                id: packet.id,
                payload: packet.payload.to_vec(),
            },
        };
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{decode_frame, encode_frame};
    use tr_core::MESSAGE_COUNT;

    fn id(raw: u8) -> MessageId {
        MessageId::new(raw).expect("test message ID is valid")
    }

    fn sample_network_text() -> NetworkText {
        NetworkText::formattable(
            "Hello {0} {1}",
            vec![
                NetworkText::literal("world"),
                NetworkText::localization_key("Net.Test", vec![NetworkText::literal("nested")]),
            ],
        )
    }

    fn sample_messages() -> Vec<PacketMessage> {
        vec![
            PacketMessage::ConnectRequest {
                version: CONNECT_VERSION.to_owned(),
            },
            PacketMessage::Disconnect {
                reason: sample_network_text(),
            },
            PacketMessage::SetUserSlot {
                player_id: 3,
                flags: 1,
            },
            PacketMessage::PlayerInfo {
                player_id: 1,
                skin_variant: 4,
                hair: 2,
                name: "A traveler".to_owned(),
                hair_dye: 9,
                voice_variant: 2,
                voice_pitch: 0.5,
                visibility: [1, 2, 3],
                colors: [[1, 2, 3]; 7],
                flags: [0xaa, 0xbb, 0xcc],
            },
            PacketMessage::InventorySlot {
                player_id: 2,
                slot: 58,
                stack: 999,
                prefix: 7,
                item_type: 4956,
                flags: 1,
            },
            PacketMessage::RequestWorldData,
            PacketMessage::WorldInfo {
                time: 1200,
                time_flags: 3,
                moon_phase: 7,
                spawn_x: 4112,
                spawn_y: 305,
                world_surface: 400,
                rock_layer: 610,
                width: 8400,
                height: 2400,
                world_id: 123_456,
                world_name: "Synthetic".to_owned(),
                game_mode: 3,
                trailing: vec![1, 2, 3, 4, 5],
            },
            PacketMessage::RequestTileData { x: -1, y: -1 },
            PacketMessage::Status {
                status_max: 100,
                text: sample_network_text(),
                flags: 9,
            },
            PacketMessage::TileSection(
                TileSection::decode(&[1, 13, 0, 242, 255, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0])
                    .unwrap(),
            ),
            PacketMessage::SectionTileFrame {
                start_x: 2,
                start_y: 0,
                end_x: 6,
                end_y: 4,
            },
            PacketMessage::SpawnPlayer {
                player_id: 5,
                spawn_x: 1234,
                spawn_y: 567,
                trailing: vec![0x01, 0x02],
            },
            PacketMessage::PlayerUpdate {
                player_id: 1,
                control: 0b1010_0101,
                misc: 0b0000_0111,
                extra_flags: [0, 128],
                selected_item: 3,
                position: Vec2::new(1234.5, -678.25),
                velocity: Some(Vec2::new(0.5, -12.75)),
                trailing: vec![0x00, 0xff],
            },
            PacketMessage::PlayerActive {
                player_id: 7,
                active: true,
            },
            PacketMessage::PlayerLife {
                player_id: 4,
                life: 350,
                max_life: 400,
                trailing: vec![1],
            },
            PacketMessage::TileManipulation {
                action: 1,
                x: -12,
                y: 3456,
                tile_type: 5,
                style: 17,
                trailing: vec![0x7f],
            },
            PacketMessage::TimeSet {
                day_time: false,
                time: 32_400,
                trailing: vec![0x55],
            },
            PacketMessage::ToggleDoor {
                player_id: 2,
                x: 100,
                y: -20,
                direction: 1,
            },
            PacketMessage::ItemDrop {
                item_index: 399,
                position: Vec2::new(10.0, 2500.5),
                velocity: Vec2::new(-1.25, 3.5),
                stack: 12,
                prefix: 8,
                item_type: 29,
                trailing: vec![0x42],
            },
            PacketMessage::ItemOwner {
                item_index: 42,
                owner: 255,
            },
            PacketMessage::NpcStrike {
                npc_index: 12,
                damage: 47,
                knockback: 4.5,
                hit_direction: 1,
                crit: true,
                trailing: vec![0x99],
            },
            PacketMessage::ChestItem {
                chest: 340,
                slot: 13,
                stack: 1000,
                prefix: 20,
                item_type: 442,
            },
            PacketMessage::PlayerMana {
                player_id: 6,
                mana: 20,
                max_mana: 200,
                trailing: vec![0x11, 0x22],
            },
            PacketMessage::CompleteConnectionAndSpawn,
            PacketMessage::NetModule {
                module_id: 42,
                data: vec![0xfe, 0xed, 0xfa, 0xce],
            },
            PacketMessage::ChestSize {
                chest: 340,
                slots: 40,
            },
        ]
    }

    fn round_trip(message: &PacketMessage) -> PacketMessage {
        let message_id = message.id();
        let payload = message.encode().expect("encode payload");
        let decoded = PacketMessage::decode(Packet {
            id: message_id,
            payload: &payload,
        })
        .expect("decode payload");
        let reencoded = decoded.encode().expect("re-encode payload");
        assert_eq!(reencoded, payload, "re-encoding must be byte exact");

        let mut framed = Vec::new();
        encode_frame(message_id, &payload, &mut framed).expect("frame payload");
        let (packet, consumed) = decode_frame(&framed)
            .expect("decode frame")
            .expect("complete frame");
        assert_eq!(consumed, framed.len());
        assert_eq!(packet.id, message_id);
        assert_eq!(packet.payload, payload.as_slice());

        decoded
    }

    #[test]
    fn round_trips_every_typed_packet() {
        let messages = sample_messages();
        assert_eq!(messages.len(), 26);
        for message in &messages {
            let decoded = round_trip(message);
            assert_eq!(
                &decoded,
                message,
                "round trip mismatch for id {}",
                message.id().get()
            );
        }
    }

    #[test]
    fn typed_packet_ids_match_protocol_numbers() {
        let expected = [
            (1, 0),
            (2, 1),
            (3, 2),
            (4, 3),
            (5, 4),
            (6, 5),
            (7, 6),
            (8, 7),
            (9, 8),
            (10, 9),
            (11, 10),
            (12, 11),
            (13, 12),
            (14, 13),
            (16, 14),
            (17, 15),
            (18, 16),
            (19, 17),
            (21, 18),
            (22, 19),
            (28, 20),
            (32, 21),
            (42, 22),
            (49, 23),
            (82, 24),
            (155, 25),
        ];
        let messages = sample_messages();
        for (raw, index) in expected {
            assert_eq!(messages[index].id().get(), raw);
        }
    }

    #[test]
    fn decodes_untyped_ids_as_raw_fallback() {
        let typed = [
            1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 18, 19, 21, 22, 28, 32, 42,
            49, 82, 155,
        ];
        let mut raw_count = 0usize;
        for raw in 1..=MESSAGE_COUNT as u8 {
            if typed.contains(&raw) {
                continue;
            }
            raw_count += 1;
            let payload = vec![raw, 0xAA, 0x55, 0x01];
            let packet = Packet {
                id: id(raw),
                payload: &payload,
            };
            let message = PacketMessage::decode(packet).unwrap();
            assert_eq!(
                message,
                PacketMessage::Raw {
                    id: id(raw),
                    payload: payload.clone(),
                }
            );
            assert_eq!(message.id().get(), raw);
            assert_eq!(message.encode().unwrap(), payload);
        }
        assert_eq!(raw_count, MESSAGE_COUNT - typed.len());
    }

    #[test]
    fn raw_round_trips_with_typed_id_without_semantic_change() {
        let message = PacketMessage::Raw {
            id: id(166),
            payload: vec![1, 2, 3, 4],
        };
        assert_eq!(round_trip(&message), message);
    }

    #[test]
    fn writer_and_reader_round_trip_primitives() {
        let mut writer = BinaryWriter::new();
        writer.write_u8(0xAB);
        writer.write_i8(-5);
        writer.write_u16(0x1234);
        writer.write_i16(-12345);
        writer.write_u32(0x1234_5678);
        writer.write_i32(-123_456_789);
        writer.write_u64(0x0123_4567_89AB_CDEF);
        writer.write_i64(-123_456_789_012_345);
        writer.write_f32(1.5);
        writer.write_f64(-2.25);
        writer.write_bool(true);
        writer.write_bool(false);
        let bytes = writer.into_bytes();

        assert_eq!(&bytes[..2], &[0xAB, 0xFB]);
        assert_eq!(&bytes[2..4], &[0x34, 0x12]);
        assert_eq!(&bytes[4..6], &[0xC7, 0xCF]);

        let mut reader = BinaryReader::new(&bytes);
        assert_eq!(reader.read_u8().unwrap(), 0xAB);
        assert_eq!(reader.read_i8().unwrap(), -5);
        assert_eq!(reader.read_u16().unwrap(), 0x1234);
        assert_eq!(reader.read_i16().unwrap(), -12345);
        assert_eq!(reader.read_u32().unwrap(), 0x1234_5678);
        assert_eq!(reader.read_i32().unwrap(), -123_456_789);
        assert_eq!(reader.read_u64().unwrap(), 0x0123_4567_89AB_CDEF);
        assert_eq!(reader.read_i64().unwrap(), -123_456_789_012_345);
        let f32_bits = reader.read_f32().unwrap().to_bits();
        assert_eq!(f32_bits, 1.5f32.to_bits());
        let f64_bits = reader.read_f64().unwrap().to_bits();
        assert_eq!(f64_bits, (-2.25f64).to_bits());
        assert!(reader.read_bool().unwrap());
        assert!(!reader.read_bool().unwrap());
        assert!(reader.is_empty());
        reader.finish().unwrap();
    }

    #[test]
    fn primitive_wire_encoding_is_little_endian() {
        let mut writer = BinaryWriter::new();
        writer.write_u16(0x1234);
        writer.write_i32(-2);
        writer.write_f32(1.5);
        assert_eq!(
            writer.as_bytes(),
            &[0x34, 0x12, 0xFE, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0xC0, 0x3F]
        );
        assert_eq!(writer.len(), 10);
        assert!(!writer.is_empty());
    }

    #[test]
    fn vec2_and_color_round_trip() {
        let vector = Vec2::new(1.5, -2.25);
        let color = Color::rgba(0x11, 0x22, 0x33, 0x44);
        let mut writer = BinaryWriter::with_capacity(12);
        writer.write_vec2(vector);
        writer.write_color(color);
        let bytes = writer.into_bytes();
        assert_eq!(
            bytes,
            [
                0x00, 0x00, 0xC0, 0x3F, 0x00, 0x00, 0x10, 0xC0, 0x11, 0x22, 0x33, 0x44
            ]
        );

        let mut reader = BinaryReader::new(&bytes);
        assert_eq!(reader.read_vec2().unwrap(), vector);
        assert_eq!(reader.read_color().unwrap(), color);
        reader.finish().unwrap();
    }

    #[test]
    fn strings_use_7bit_length_prefix_and_utf8() {
        let long = "a".repeat(200);
        let unicode = "héllo 🌍";
        let mut writer = BinaryWriter::new();
        writer.write_string("").unwrap();
        writer.write_string("hello").unwrap();
        writer.write_string(&long).unwrap();
        writer.write_string(unicode).unwrap();
        let bytes = writer.into_bytes();

        assert_eq!(&bytes[..6], &[0, 5, b'h', b'e', b'l', b'l']);
        assert_eq!(&bytes[7..9], &[0xC8, 0x01]);

        let mut reader = BinaryReader::new(&bytes);
        assert_eq!(reader.read_string().unwrap(), "");
        assert_eq!(reader.read_string().unwrap(), "hello");
        assert_eq!(reader.read_string().unwrap(), long);
        assert_eq!(reader.read_string().unwrap(), unicode);
        reader.finish().unwrap();
    }

    #[test]
    fn seven_bit_integer_boundaries_round_trip() {
        let values = [
            0u32,
            1,
            0x7F,
            0x80,
            0x3FFF,
            0x4000,
            0x1F_FFFF,
            0x20_0000,
            0x0FFF_FFFF,
            u32::MAX,
        ];
        for value in values {
            let mut writer = BinaryWriter::new();
            writer.write_7bit_int(value);
            let bytes = writer.into_bytes();
            let mut reader = BinaryReader::new(&bytes);
            assert_eq!(reader.read_7bit_int().unwrap(), value);
            reader.finish().unwrap();
        }

        let mut writer = BinaryWriter::new();
        writer.write_7bit_int(0x7F);
        assert_eq!(writer.as_bytes(), &[0x7F]);
        writer.write_7bit_int(0x80);
        assert_eq!(writer.as_bytes(), &[0x7F, 0x80, 0x01]);
    }

    #[test]
    fn rejects_malformed_varints_and_strings() {
        let mut reader = BinaryReader::new(&[0x80, 0x80, 0x80, 0x80, 0x10]);
        assert_eq!(reader.read_7bit_int(), Err(PacketError::InvalidVarInt));

        let mut reader = BinaryReader::new(&[0x80, 0x80, 0x80, 0x80]);
        assert_eq!(
            reader.read_7bit_int(),
            Err(PacketError::UnexpectedEof {
                needed: 1,
                remaining: 0,
            })
        );

        let mut reader = BinaryReader::new(&[5, 1, 2]);
        assert_eq!(
            reader.read_string(),
            Err(PacketError::UnexpectedEof {
                needed: 5,
                remaining: 2,
            })
        );

        let mut reader = BinaryReader::new(&[1, 0xFF]);
        assert_eq!(reader.read_string(), Err(PacketError::InvalidUtf8));

        let mut reader = BinaryReader::new(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
        assert_eq!(reader.read_string(), Err(PacketError::InvalidVarInt));
    }

    #[test]
    fn rejects_eof_invalid_bool_and_trailing_bytes() {
        let mut reader = BinaryReader::new(&[1]);
        assert_eq!(
            reader.read_u16(),
            Err(PacketError::UnexpectedEof {
                needed: 2,
                remaining: 1,
            })
        );

        let mut reader = BinaryReader::new(&[2]);
        assert_eq!(reader.read_bool(), Err(PacketError::InvalidBool(2)));

        let mut reader = BinaryReader::new(&[1, 2]);
        assert_eq!(reader.read_u8().unwrap(), 1);
        assert_eq!(reader.finish(), Err(PacketError::TrailingBytes(1)));

        let mut reader = BinaryReader::new(&[1, 2, 3]);
        assert_eq!(reader.read_remaining(), &[1, 2, 3]);
        assert!(reader.is_empty());
        assert_eq!(reader.position(), 3);
    }

    #[test]
    fn network_text_has_expected_wire_format() {
        let mut writer = BinaryWriter::new();
        writer
            .write_network_text(&NetworkText::literal("hi"))
            .unwrap();
        assert_eq!(writer.as_bytes(), &[0, 2, b'h', b'i']);

        writer = BinaryWriter::new();
        writer
            .write_network_text(&NetworkText::formattable(
                "x{0}",
                vec![NetworkText::literal("y")],
            ))
            .unwrap();
        assert_eq!(
            writer.as_bytes(),
            &[1, 4, b'x', b'{', b'0', b'}', 1, 0, 1, b'y']
        );

        writer = BinaryWriter::new();
        writer
            .write_network_text(&NetworkText::localization_key("Key", vec![]))
            .unwrap();
        assert_eq!(writer.as_bytes(), &[2, 3, b'K', b'e', b'y', 0]);
    }

    #[test]
    fn network_text_round_trips_nested_values() {
        let text = sample_network_text();
        let mut writer = BinaryWriter::new();
        writer.write_network_text(&text).unwrap();
        let bytes = writer.into_bytes();

        let mut reader = BinaryReader::new(&bytes);
        assert_eq!(reader.read_network_text().unwrap(), text);
        reader.finish().unwrap();
    }

    #[test]
    fn network_text_rejects_invalid_mode_depth_and_substitution_count() {
        let mut reader = BinaryReader::new(&[3, 0]);
        assert_eq!(
            reader.read_network_text(),
            Err(PacketError::InvalidNetworkTextMode(3))
        );

        let mut text = NetworkText::literal("leaf");
        for _ in 0..MAX_NETWORK_TEXT_DEPTH {
            text = NetworkText::formattable("x", vec![text]);
        }
        let mut writer = BinaryWriter::new();
        assert_eq!(
            writer.write_network_text(&text),
            Err(PacketError::NetworkTextTooDeep)
        );

        let mut deeply_wrapped = Vec::new();
        for _ in 0..MAX_NETWORK_TEXT_DEPTH {
            deeply_wrapped.extend_from_slice(&[1, 1, b'x', 1]);
        }
        deeply_wrapped.extend_from_slice(&[0, 0]);
        let mut reader = BinaryReader::new(&deeply_wrapped);
        assert_eq!(
            reader.read_network_text(),
            Err(PacketError::NetworkTextTooDeep)
        );

        let too_many = NetworkText::formattable("x", vec![NetworkText::literal("y"); 256]);
        let mut writer = BinaryWriter::new();
        assert_eq!(
            writer.write_network_text(&too_many),
            Err(PacketError::NetworkTextTooManySubstitutions(256))
        );
    }

    #[test]
    fn rejects_truncated_or_trailing_typed_payloads() {
        let cases: &[(u8, &[u8])] = &[
            (1, &[]),
            (2, &[]),
            (3, &[1]),
            (4, &[1, 2]),
            (5, &[0; 8]),
            (8, &[0; 7]),
            (7, &[0, 0, 0, 0]),
            (9, &[0, 0, 0, 0]),
            (10, &[0, 0, 0, 0]),
            (11, &[0, 0, 0, 0]),
            (12, &[1, 2]),
            (13, &[1, 2, 3]),
            (14, &[1]),
            (16, &[1, 2]),
            (17, &[1, 2, 3]),
            (18, &[1, 2]),
            (19, &[1, 2]),
            (21, &[1, 2, 3]),
            (22, &[1, 2]),
            (28, &[1, 2, 3]),
            (42, &[1, 2]),
            (82, &[1]),
        ];
        for &(raw_id, payload) in cases {
            let result = PacketMessage::decode(Packet {
                id: id(raw_id),
                payload,
            });
            assert!(
                result.is_err(),
                "id {raw_id} should reject truncated payload"
            );
        }

        let trailing_cases: &[(u8, &[u8])] = &[
            (1, &[0, 1]),
            (3, &[1, 2, 3]),
            (5, &[0; 10]),
            (6, &[0]),
            (8, &[0; 9]),
            (11, &[0; 9]),
            (14, &[1, 1, 2]),
            (19, &[1, 2, 3, 4, 5, 6, 7]),
            (22, &[1, 2, 3, 4]),
            (49, &[0]),
        ];
        for &(raw_id, payload) in trailing_cases {
            let result = PacketMessage::decode(Packet {
                id: id(raw_id),
                payload,
            });
            assert_eq!(
                result,
                Err(PacketError::TrailingBytes(1)),
                "id {raw_id} should reject trailing bytes"
            );
        }
    }

    #[test]
    fn connect_request_uses_release_329_version() {
        let message = PacketMessage::ConnectRequest {
            version: CONNECT_VERSION.to_owned(),
        };
        assert_eq!(CONNECT_VERSION, "Terraria329");
        let payload = message.encode().unwrap();
        assert_eq!(payload[0] as usize, CONNECT_VERSION.len());
        assert_eq!(&payload[1..], CONNECT_VERSION.as_bytes());
    }

    #[test]
    fn fixed_packet_layouts_match_expected_bytes() {
        let inventory = PacketMessage::InventorySlot {
            player_id: 1,
            slot: 0x0102,
            stack: 0x1234,
            prefix: 5,
            item_type: 0x0102,
            flags: 1,
        };
        assert_eq!(
            inventory.encode().unwrap(),
            [1, 2, 1, 0x34, 0x12, 5, 0x02, 0x01, 1]
        );

        let world = PacketMessage::WorldInfo {
            time: 0x1234,
            time_flags: 5,
            moon_phase: 6,
            width: 4200,
            height: 1200,
            spawn_x: 1000,
            spawn_y: 256,
            world_surface: 300,
            rock_layer: 500,
            world_id: 99,
            world_name: "W".to_owned(),
            game_mode: 2,
            trailing: vec![0xAA, 0xBB],
        };
        let expected = [
            0x34, 0x12, 0, 0, 5, 6, 0x68, 0x10, 0xb0, 4, 0xe8, 3, 0, 1, 0x2c, 1, 0xf4, 1, 99, 0, 0,
            0, 1, b'W', 2, 0xAA, 0xBB,
        ];
        assert_eq!(world.encode().unwrap(), expected);
        assert_eq!(
            PacketMessage::decode(Packet {
                id: id(7),
                payload: &expected
            })
            .unwrap(),
            world
        );

        let active = PacketMessage::PlayerActive {
            player_id: 4,
            active: false,
        };
        assert_eq!(active.encode().unwrap(), [4, 0]);

        let door = PacketMessage::ToggleDoor {
            player_id: 3,
            x: 300,
            y: 400,
            direction: 1,
        };
        assert_eq!(door.encode().unwrap(), [3, 0x2C, 0x01, 0x90, 0x01, 1]);

        let module = PacketMessage::NetModule {
            module_id: 0x1234,
            data: vec![9, 8],
        };
        assert_eq!(module.encode().unwrap(), [0x34, 0x12, 9, 8]);
    }

    #[test]
    fn handshake_fields_have_release_329_offsets() {
        let player = PacketMessage::PlayerInfo {
            player_id: 8,
            skin_variant: 3,
            hair: 19,
            voice_variant: 1,
            voice_pitch: -0.25,
            name: "é".into(),
            hair_dye: 5,
            visibility: [6, 7, 8],
            colors: std::array::from_fn(|i| [i as u8, 80, 100]),
            flags: [9, 10, 11],
        };
        let expected = [
            8, 3, 19, 1, 0, 0, 128, 190, 2, 0xc3, 0xa9, 5, 6, 7, 8, 0, 80, 100, 1, 80, 100, 2, 80,
            100, 3, 80, 100, 4, 80, 100, 5, 80, 100, 6, 80, 100, 9, 10, 11,
        ];
        assert_eq!(player.encode().unwrap(), expected);
        for len in 0..expected.len() {
            assert!(
                PacketMessage::decode(Packet {
                    id: id(4),
                    payload: &expected[..len]
                })
                .is_err()
            );
        }
        assert_eq!(
            PacketMessage::decode(Packet {
                id: id(4),
                payload: &expected
            })
            .unwrap(),
            player
        );
        assert_eq!(
            PacketMessage::SetUserSlot {
                player_id: 8,
                flags: 3
            }
            .encode()
            .unwrap(),
            [8, 3]
        );
        assert_eq!(
            PacketMessage::RequestTileData { x: -1, y: 500 }
                .encode()
                .unwrap(),
            [255, 255, 255, 255, 244, 1, 0, 0]
        );
        assert_eq!(
            PacketMessage::Status {
                status_max: 12,
                text: "ok".into(),
                flags: 1
            }
            .encode()
            .unwrap(),
            [12, 0, 0, 0, 0, 2, b'o', b'k', 1]
        );
        assert_eq!(
            PacketMessage::SectionTileFrame {
                start_x: 2,
                start_y: 3,
                end_x: 4,
                end_y: 5
            }
            .encode()
            .unwrap(),
            [2, 0, 3, 0, 4, 0, 5, 0]
        );
    }

    #[test]
    fn chest_packets_use_distinct_slot_and_stack_widths() {
        let item = PacketMessage::ChestItem {
            chest: 0x123,
            slot: 6,
            stack: 258,
            prefix: 7,
            item_type: 0x456,
        };
        assert_eq!(item.encode().unwrap(), [0x23, 1, 6, 2, 1, 7, 0x56, 4]);
        let size = PacketMessage::ChestSize {
            chest: 0x123,
            slots: 40,
        };
        assert_eq!(size.encode().unwrap(), [0x23, 1, 40, 0]);
        for msg in [item, size] {
            let mut bytes = msg.encode().unwrap();
            let id = msg.id();
            assert!(
                PacketMessage::decode(Packet {
                    id,
                    payload: &bytes[1..]
                })
                .is_err()
            );
            bytes.push(0);
            assert_eq!(
                PacketMessage::decode(Packet {
                    id,
                    payload: &bytes
                }),
                Err(PacketError::TrailingBytes(1))
            );
        }
    }

    #[test]
    fn player_update_velocity_depends_on_second_flag_byte() {
        let mut bytes = [1, 64, 16, 0, 128, 2, 0, 0, 128, 63, 0, 0, 0, 64];
        let mut update = PacketMessage::decode(Packet {
            id: id(13),
            payload: &bytes,
        })
        .unwrap();
        assert_eq!(update.encode().unwrap(), bytes);
        let PacketMessage::PlayerUpdate {
            position,
            velocity,
            misc,
            ..
        } = &mut update
        else {
            panic!()
        };
        assert_eq!(*position, Vec2::new(1.0, 2.0));
        assert_eq!(*velocity, None);
        *misc |= 4;
        bytes[2] |= 4;
        assert_eq!(update.encode(), Err(PacketError::VelocityFlagMismatch));
        assert!(
            PacketMessage::decode(Packet {
                id: id(13),
                payload: &bytes
            })
            .is_err()
        );
    }

    #[test]
    fn error_display_is_informative() {
        assert!(
            PacketError::UnexpectedEof {
                needed: 4,
                remaining: 2,
            }
            .to_string()
            .contains("needed 4")
        );
        assert!(PacketError::InvalidUtf8.to_string().contains("UTF-8"));
        assert!(
            PacketError::InvalidNetworkTextMode(9)
                .to_string()
                .contains('9')
        );
        assert!(
            PacketError::NetworkTextTooManySubstitutions(300)
                .to_string()
                .contains("300")
        );
        assert!(PacketError::TrailingBytes(3).to_string().contains('3'));
    }
}
