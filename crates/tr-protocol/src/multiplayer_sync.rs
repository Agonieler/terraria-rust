//! Release 329 multiplayer entity, chat, NPC, projectile, chest, and combat-text packet sync helpers.
//!
//! This module contains self-contained wire codecs for the live multiplayer
//! packets used by entity, chest, chat, and combat feedback syncing. Each
//! packet payload is encoded as laid out in the release-329 protocol, omitting
//! the outer two-byte frame length and one-byte packet ID. [`SyncPacket::encode_frame`]
//! adds the complete Terraria TCP frame header.
//!
//! Terraria wire colors in these packets are RGB triples (alpha is not sent).
//! Decoded colors use an opaque alpha channel.

#![forbid(unsafe_code)]

use std::collections::VecDeque;

use tr_core::Color;

use crate::packet::{BinaryReader, BinaryWriter, NetworkText, PacketError};

/// Packet 17: tile, wall, wire, slope, actuator, and frame edits.
pub const PACKET_ID_TILE_EDIT: u8 = 17;
/// Packet 23: NPC position, velocity, target, AI, life, and ownership updates.
pub const PACKET_ID_NPC_UPDATE: u8 = 23;
/// Packet 27: projectile position, velocity, owner, type, flags, AI, and extras.
pub const PACKET_ID_PROJECTILE_UPDATE: u8 = 27;
/// Packet 28: player melee/projectile hit notification against an NPC.
pub const PACKET_ID_NPC_STRIKE: u8 = 28;
/// Packet 29: projectile destruction notification.
pub const PACKET_ID_PROJECTILE_DESTROY: u8 = 29;
/// Packet 32: one slot of a synchronized chest inventory.
pub const PACKET_ID_CHEST_ITEM_SYNC: u8 = 32;
/// Packet 33: active chest open/close notification.
pub const PACKET_ID_ACTIVE_CHEST_SYNC: u8 = 33;
/// Packet 81: numeric combat text popup.
pub const PACKET_ID_COMBAT_TEXT_NUMBER: u8 = 81;
/// Packet 82: net module envelope, module 1 is chat.
pub const PACKET_ID_NET_MODULE_CHAT: u8 = 82;
/// Packet 107: status text banner.
pub const PACKET_ID_STATUS_TEXT: u8 = 107;
/// Packet 117: player hurt notification with death reason metadata.
pub const PACKET_ID_PLAYER_HURT_V2: u8 = 117;
/// Packet 118: player death notification with death reason metadata.
pub const PACKET_ID_PLAYER_DEATH_V2: u8 = 118;
/// Packet 119: string combat text popup.
pub const PACKET_ID_COMBAT_TEXT_STRING: u8 = 119;

/// Net module identifier for packet 82 chat messages (vanilla `Say` module).
pub const NET_MODULE_ID_CHAT: u16 = 1;

/// NPC flag: one-byte life value follows the NPC net ID.
pub const NPC_FLAG_LIFE_8: u8 = 0x20;
/// NPC flag: two-byte little-endian life value follows the NPC net ID.
pub const NPC_FLAG_LIFE_16: u8 = 0x40;
/// NPC flag: four-byte little-endian life value follows the NPC net ID.
pub const NPC_FLAG_LIFE_32: u8 = 0x80;
/// Mask of all NPC life-width flag bits in `flags1`.
pub const NPC_LIFE_FLAG_MASK: u8 = NPC_FLAG_LIFE_8 | NPC_FLAG_LIFE_16 | NPC_FLAG_LIFE_32;
/// `flags2` bit indicating a one-byte `release_owner` follows the life field.
pub const NPC_FLAG_RELEASE_OWNER: u8 = 0x01;

/// Projectile `flags1` bit indicating an optional `banner_id` (`u16`).
pub const PROJ_FLAG_BANNER_ID: u8 = 0x40;
/// Projectile `flags1` bit indicating an optional `damage` (`i16`).
pub const PROJ_FLAG_DAMAGE: u8 = 0x80;
/// Projectile `flags2` bit indicating an optional `knockback` (`f32`).
pub const PROJ_FLAG_KNOCKBACK: u8 = 0x01;
/// Projectile `flags2` bit indicating an optional `original_damage` (`i16`).
pub const PROJ_FLAG_ORIGINAL_DAMAGE: u8 = 0x02;
/// Projectile `flags2` bit indicating an optional `uuid` (`i16`).
pub const PROJ_FLAG_UUID: u8 = 0x04;

/// Death-reason flag indicating a custom reason string is present.
pub const DEATH_REASON_TEXT_FLAG: u8 = 0x80;

/// Default per-direction capacity used by [`MultiplayerDeltaQueue::default`].
pub const DEFAULT_DELTA_QUEUE_CAPACITY: usize = 256;

/// Packet 17: tile edit, wall edit, wire, slope, actuator, or frame action.
#[derive(Clone, Debug, PartialEq)]
pub struct TileEdit {
    /// Action code (0 kill tile through 23 slope pound tile).
    pub action: u8,
    /// Target tile X coordinate.
    pub tile_x: i16,
    /// Target tile Y coordinate.
    pub tile_y: i16,
    /// Action-specific primary value (tile/wall type, slope, or wire detail).
    pub var1: i16,
    /// Action-specific secondary value (style or variant byte).
    pub var2: u8,
}

impl TileEdit {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_u8(self.action);
        writer.write_i16(self.tile_x);
        writer.write_i16(self.tile_y);
        writer.write_i16(self.var1);
        writer.write_u8(self.var2);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        Ok(Self {
            action: reader.read_u8()?,
            tile_x: reader.read_i16()?,
            tile_y: reader.read_i16()?,
            var1: reader.read_i16()?,
            var2: reader.read_u8()?,
        })
    }
}

/// Packet 23: live NPC state update.
///
/// The life-width and release-owner flag bits are canonicalized from the
/// [`NpcUpdate::life`] and [`NpcUpdate::release_owner`] options when encoding;
/// all other flag bits are preserved verbatim.
#[derive(Clone, Debug, PartialEq)]
pub struct NpcUpdate {
    /// NPC slot index.
    pub npc_slot: i16,
    /// World X position in pixels.
    pub pos_x: f32,
    /// World Y position in pixels.
    pub pos_y: f32,
    /// X velocity in pixels per tick.
    pub vel_x: f32,
    /// Y velocity in pixels per tick.
    pub vel_y: f32,
    /// Target slot/index, or a sentinel value.
    pub target: u16,
    /// NPC state flags; the upper three bits encode life width.
    pub flags1: u8,
    /// Secondary NPC flags; bit 0 encodes whether `release_owner` follows.
    pub flags2: u8,
    /// Four AI values.
    pub ai: [f32; 4],
    /// NPC type/net ID.
    pub npc_net_id: i16,
    /// Current life when it differs from maximum life; width is 1, 2, or 4 bytes.
    pub life: Option<i32>,
    /// Player index that released this NPC, when applicable.
    pub release_owner: Option<u8>,
}

impl NpcUpdate {
    fn write(&self, writer: &mut BinaryWriter) {
        let mut flags1 = self.flags1 & !NPC_LIFE_FLAG_MASK;
        let life_width = match self.life {
            None => None,
            Some(value) if (0..=i32::from(u8::MAX)).contains(&value) => {
                flags1 |= NPC_FLAG_LIFE_8;
                Some(1u8)
            }
            Some(value) if (0..=i32::from(u16::MAX)).contains(&value) => {
                flags1 |= NPC_FLAG_LIFE_16;
                Some(2u8)
            }
            Some(_) => {
                flags1 |= NPC_FLAG_LIFE_32;
                Some(4u8)
            }
        };
        let flags2 = if self.release_owner.is_some() {
            self.flags2 | NPC_FLAG_RELEASE_OWNER
        } else {
            self.flags2 & !NPC_FLAG_RELEASE_OWNER
        };

        writer.write_i16(self.npc_slot);
        writer.write_f32(self.pos_x);
        writer.write_f32(self.pos_y);
        writer.write_f32(self.vel_x);
        writer.write_f32(self.vel_y);
        writer.write_u16(self.target);
        writer.write_u8(flags1);
        writer.write_u8(flags2);
        for value in self.ai {
            writer.write_f32(value);
        }
        writer.write_i16(self.npc_net_id);

        if let Some(life) = self.life {
            match life_width {
                Some(1) => writer.write_u8(life as u8),
                Some(2) => writer.write_u16(life as u16),
                Some(4) => writer.write_i32(life),
                _ => {}
            }
        }
        if let Some(owner) = self.release_owner {
            writer.write_u8(owner);
        }
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        let npc_slot = reader.read_i16()?;
        let pos_x = reader.read_f32()?;
        let pos_y = reader.read_f32()?;
        let vel_x = reader.read_f32()?;
        let vel_y = reader.read_f32()?;
        let target = reader.read_u16()?;
        let flags1 = reader.read_u8()?;
        let flags2 = reader.read_u8()?;
        let mut ai = [0.0f32; 4];
        for value in &mut ai {
            *value = reader.read_f32()?;
        }
        let npc_net_id = reader.read_i16()?;

        let life = if flags1 & NPC_FLAG_LIFE_32 != 0 {
            Some(reader.read_i32()?)
        } else if flags1 & NPC_FLAG_LIFE_16 != 0 {
            Some(i32::from(reader.read_u16()?))
        } else if flags1 & NPC_FLAG_LIFE_8 != 0 {
            Some(i32::from(reader.read_u8()?))
        } else {
            None
        };
        let release_owner = if flags2 & NPC_FLAG_RELEASE_OWNER != 0 {
            Some(reader.read_u8()?)
        } else {
            None
        };

        Ok(Self {
            npc_slot,
            pos_x,
            pos_y,
            vel_x,
            vel_y,
            target,
            flags1,
            flags2,
            ai,
            npc_net_id,
            life,
            release_owner,
        })
    }
}

/// Packet 27: live projectile state update.
///
/// Optional-field flag bits are canonicalized from the corresponding options
/// when encoding; all other flag bits are preserved verbatim.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileUpdate {
    /// Projectile slot index.
    pub proj_id: i16,
    /// World X position in pixels.
    pub pos_x: f32,
    /// World Y position in pixels.
    pub pos_y: f32,
    /// X velocity in pixels per tick.
    pub vel_x: f32,
    /// Y velocity in pixels per tick.
    pub vel_y: f32,
    /// Owning player index.
    pub owner: u8,
    /// Projectile type ID.
    pub proj_type: i16,
    /// Primary projectile flags.
    pub flags1: u8,
    /// Secondary projectile flags.
    pub flags2: u8,
    /// Three projectile AI values.
    pub ai: [f32; 3],
    /// Banner response ID, when set.
    pub banner_id: Option<u16>,
    /// Projectile damage override, when set.
    pub damage: Option<i16>,
    /// Projectile knockback override, when set.
    pub knockback: Option<f32>,
    /// Projectile original damage, when set.
    pub original_damage: Option<i16>,
    /// Projectile UUID, when set.
    pub uuid: Option<i16>,
}

impl ProjectileUpdate {
    fn write(&self, writer: &mut BinaryWriter) {
        let mut flags1 = self.flags1 & !(PROJ_FLAG_BANNER_ID | PROJ_FLAG_DAMAGE);
        if self.banner_id.is_some() {
            flags1 |= PROJ_FLAG_BANNER_ID;
        }
        if self.damage.is_some() {
            flags1 |= PROJ_FLAG_DAMAGE;
        }

        let mut flags2 =
            self.flags2 & !(PROJ_FLAG_KNOCKBACK | PROJ_FLAG_ORIGINAL_DAMAGE | PROJ_FLAG_UUID);
        if self.knockback.is_some() {
            flags2 |= PROJ_FLAG_KNOCKBACK;
        }
        if self.original_damage.is_some() {
            flags2 |= PROJ_FLAG_ORIGINAL_DAMAGE;
        }
        if self.uuid.is_some() {
            flags2 |= PROJ_FLAG_UUID;
        }

        writer.write_i16(self.proj_id);
        writer.write_f32(self.pos_x);
        writer.write_f32(self.pos_y);
        writer.write_f32(self.vel_x);
        writer.write_f32(self.vel_y);
        writer.write_u8(self.owner);
        writer.write_i16(self.proj_type);
        writer.write_u8(flags1);
        writer.write_u8(flags2);
        for value in self.ai {
            writer.write_f32(value);
        }

        if let Some(banner_id) = self.banner_id {
            writer.write_u16(banner_id);
        }
        if let Some(damage) = self.damage {
            writer.write_i16(damage);
        }
        if let Some(knockback) = self.knockback {
            writer.write_f32(knockback);
        }
        if let Some(original_damage) = self.original_damage {
            writer.write_i16(original_damage);
        }
        if let Some(uuid) = self.uuid {
            writer.write_i16(uuid);
        }
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        let proj_id = reader.read_i16()?;
        let pos_x = reader.read_f32()?;
        let pos_y = reader.read_f32()?;
        let vel_x = reader.read_f32()?;
        let vel_y = reader.read_f32()?;
        let owner = reader.read_u8()?;
        let proj_type = reader.read_i16()?;
        let flags1 = reader.read_u8()?;
        let flags2 = reader.read_u8()?;
        let mut ai = [0.0f32; 3];
        for value in &mut ai {
            *value = reader.read_f32()?;
        }

        let banner_id = if flags1 & PROJ_FLAG_BANNER_ID != 0 {
            Some(reader.read_u16()?)
        } else {
            None
        };
        let damage = if flags1 & PROJ_FLAG_DAMAGE != 0 {
            Some(reader.read_i16()?)
        } else {
            None
        };
        let knockback = if flags2 & PROJ_FLAG_KNOCKBACK != 0 {
            Some(reader.read_f32()?)
        } else {
            None
        };
        let original_damage = if flags2 & PROJ_FLAG_ORIGINAL_DAMAGE != 0 {
            Some(reader.read_i16()?)
        } else {
            None
        };
        let uuid = if flags2 & PROJ_FLAG_UUID != 0 {
            Some(reader.read_i16()?)
        } else {
            None
        };

        Ok(Self {
            proj_id,
            pos_x,
            pos_y,
            vel_x,
            vel_y,
            owner,
            proj_type,
            flags1,
            flags2,
            ai,
            banner_id,
            damage,
            knockback,
            original_damage,
            uuid,
        })
    }
}

/// Packet 28: NPC strike notification.
#[derive(Clone, Debug, PartialEq)]
pub struct NpcStrike {
    /// Struck NPC slot index.
    pub npc_slot: i16,
    /// Damage dealt.
    pub damage: i16,
    /// Knockback strength.
    pub knockback: f32,
    /// Hit direction byte.
    pub hit_direction: u8,
    /// Whether the hit was a critical strike.
    pub crit: bool,
}

impl NpcStrike {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_i16(self.npc_slot);
        writer.write_i16(self.damage);
        writer.write_f32(self.knockback);
        writer.write_u8(self.hit_direction);
        writer.write_bool(self.crit);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        Ok(Self {
            npc_slot: reader.read_i16()?,
            damage: reader.read_i16()?,
            knockback: reader.read_f32()?,
            hit_direction: reader.read_u8()?,
            crit: reader.read_bool()?,
        })
    }
}

/// Packet 29: projectile destroyed.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileDestroy {
    /// Projectile slot index.
    pub proj_id: i16,
    /// Owning player index.
    pub owner: u8,
}

impl ProjectileDestroy {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_i16(self.proj_id);
        writer.write_u8(self.owner);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        Ok(Self {
            proj_id: reader.read_i16()?,
            owner: reader.read_u8()?,
        })
    }
}

/// Packet 32: one synchronized chest inventory slot.
#[derive(Clone, Debug, PartialEq)]
pub struct ChestItemSync {
    /// Chest slot index in the world.
    pub chest_id: i16,
    /// Chest inventory slot index.
    pub slot: u8,
    /// Item stack count.
    pub stack: i16,
    /// Item prefix ID.
    pub prefix: u8,
    /// Item type ID.
    pub item_id: i16,
}

impl ChestItemSync {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_i16(self.chest_id);
        writer.write_u8(self.slot);
        writer.write_i16(self.stack);
        writer.write_u8(self.prefix);
        writer.write_i16(self.item_id);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        Ok(Self {
            chest_id: reader.read_i16()?,
            slot: reader.read_u8()?,
            stack: reader.read_i16()?,
            prefix: reader.read_u8()?,
            item_id: reader.read_i16()?,
        })
    }
}

/// Packet 33: active chest open/close state.
///
/// Vanilla sends the chest name as a plain string; an empty string is
/// represented as `None` and non-empty names as `Some(name)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveChestSync {
    /// Active chest slot index, or `-1` when no chest is active.
    pub chest_id: i16,
    /// Chest tile X coordinate.
    pub chest_x: i16,
    /// Chest tile Y coordinate.
    pub chest_y: i16,
    /// Optional custom chest name.
    pub name: Option<String>,
}

impl ActiveChestSync {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_i16(self.chest_id);
        writer.write_i16(self.chest_x);
        writer.write_i16(self.chest_y);
        write_string_fit(writer, self.name.as_deref().unwrap_or(""));
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        let chest_id = reader.read_i16()?;
        let chest_x = reader.read_i16()?;
        let chest_y = reader.read_i16()?;
        let name = reader.read_string()?;
        let name = if name.is_empty() { None } else { Some(name) };
        Ok(Self {
            chest_id,
            chest_x,
            chest_y,
            name,
        })
    }
}

/// Packet 82, module 1 (`Say`): chat message in either wire direction.
#[derive(Clone, Debug, PartialEq)]
pub enum NetModuleChat {
    /// Client-to-server chat command plus message text.
    ClientToServer {
        /// Command name (for example `Say`).
        command: String,
        /// Message text.
        text: String,
    },
    /// Server-to-client chat broadcast with author, network text, and RGB color.
    ServerToClient {
        /// Author player ID.
        author_player_id: u8,
        /// Chat body as a network text value.
        text: NetworkText,
        /// Chat color; alpha is sent as opaque.
        color: Color,
    },
}

impl NetModuleChat {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_u16(NET_MODULE_ID_CHAT);
        match self {
            Self::ClientToServer { command, text } => {
                write_string_fit(writer, command);
                write_string_fit(writer, text);
            }
            Self::ServerToClient {
                author_player_id,
                text,
                color,
            } => {
                writer.write_u8(*author_player_id);
                write_network_text_fit(writer, text);
                write_rgb(writer, *color);
            }
        }
    }

    fn read_rest(rest: &[u8]) -> Result<Self, PacketError> {
        let server_error = match read_chat_server_to_client(rest) {
            Ok(chat) => return Ok(chat),
            Err(error) => error,
        };
        match read_chat_client_to_server(rest) {
            Ok(chat) => Ok(chat),
            Err(_) => Err(server_error),
        }
    }
}

fn read_chat_server_to_client(payload: &[u8]) -> Result<NetModuleChat, PacketError> {
    let mut reader = BinaryReader::new(payload);
    let author_player_id = reader.read_u8()?;
    let text = reader.read_network_text()?;
    let color = read_rgb(&mut reader)?;
    reader.finish()?;
    Ok(NetModuleChat::ServerToClient {
        author_player_id,
        text,
        color,
    })
}

fn read_chat_client_to_server(payload: &[u8]) -> Result<NetModuleChat, PacketError> {
    let mut reader = BinaryReader::new(payload);
    let command = reader.read_string()?;
    let text = reader.read_string()?;
    reader.finish()?;
    Ok(NetModuleChat::ClientToServer { command, text })
}

/// Packet 107: status text banner.
///
/// The text body is encoded as a simplified network text with mode byte 0
/// (literal) or 1 (localization key) followed by a 7-bit-prefixed UTF-8 string.
/// Encoding always emits mode 0.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusText {
    /// Maximum display width in pixels, or a sentinel value.
    pub max_width: i16,
    /// Text color; alpha is sent as opaque.
    pub color: Color,
    /// Literal or localization-key text.
    pub text: String,
}

impl StatusText {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_i16(self.max_width);
        write_rgb(writer, self.color);
        writer.write_u8(0);
        write_string_fit(writer, &self.text);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        let max_width = reader.read_i16()?;
        let color = read_rgb(reader)?;
        let mode = reader.read_u8()?;
        if mode > 1 {
            return Err(PacketError::InvalidNetworkTextMode(mode));
        }
        let text = reader.read_string()?;
        Ok(Self {
            max_width,
            color,
            text,
        })
    }
}

/// Packet 117: player hurt notification.
///
/// The optional reason string is canonicalized against bit 7 of
/// `death_reason_flags` when encoding; other flag bits are preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerHurtV2 {
    /// Hurt player ID.
    pub player_id: u8,
    /// Death-reason source flags; bit 7 signals a custom reason string.
    pub death_reason_flags: u8,
    /// Optional custom death/hurt reason text.
    pub reason_text: Option<String>,
    /// Damage taken.
    pub damage: i16,
    /// Hit direction byte.
    pub hit_direction: u8,
    /// Bit flags for critical hit and PvP.
    pub flags: u8,
    /// Cooldown counter byte.
    pub cooldown_counter: i8,
}

impl PlayerHurtV2 {
    fn write(&self, writer: &mut BinaryWriter) {
        write_player_event(
            writer,
            &PlayerEventWrite {
                player_id: self.player_id,
                death_reason_flags: self.death_reason_flags,
                reason_text: self.reason_text.as_deref(),
                damage: self.damage,
                hit_direction: self.hit_direction,
                flags: self.flags,
                cooldown_counter: self.cooldown_counter,
            },
        );
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        let fields = read_player_event(reader)?;
        Ok(Self {
            player_id: fields.player_id,
            death_reason_flags: fields.death_reason_flags,
            reason_text: fields.reason_text,
            damage: fields.damage,
            hit_direction: fields.hit_direction,
            flags: fields.flags,
            cooldown_counter: fields.cooldown_counter,
        })
    }
}

/// Packet 118: player death notification.
///
/// The optional reason string is canonicalized against bit 7 of
/// `death_reason_flags` when encoding; other flag bits are preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerDeathV2 {
    /// Died player ID.
    pub player_id: u8,
    /// Death-reason source flags; bit 7 signals a custom reason string.
    pub death_reason_flags: u8,
    /// Optional custom death reason text.
    pub reason_text: Option<String>,
    /// Damage dealt by the killing blow.
    pub damage: i16,
    /// Hit direction byte.
    pub hit_direction: u8,
    /// Bit flags for critical hit and PvP.
    pub flags: u8,
    /// Cooldown counter byte.
    pub cooldown_counter: i8,
}

impl PlayerDeathV2 {
    fn write(&self, writer: &mut BinaryWriter) {
        write_player_event(
            writer,
            &PlayerEventWrite {
                player_id: self.player_id,
                death_reason_flags: self.death_reason_flags,
                reason_text: self.reason_text.as_deref(),
                damage: self.damage,
                hit_direction: self.hit_direction,
                flags: self.flags,
                cooldown_counter: self.cooldown_counter,
            },
        );
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        let fields = read_player_event(reader)?;
        Ok(Self {
            player_id: fields.player_id,
            death_reason_flags: fields.death_reason_flags,
            reason_text: fields.reason_text,
            damage: fields.damage,
            hit_direction: fields.hit_direction,
            flags: fields.flags,
            cooldown_counter: fields.cooldown_counter,
        })
    }
}

struct PlayerEventFields {
    player_id: u8,
    death_reason_flags: u8,
    reason_text: Option<String>,
    damage: i16,
    hit_direction: u8,
    flags: u8,
    cooldown_counter: i8,
}

struct PlayerEventWrite<'a> {
    player_id: u8,
    death_reason_flags: u8,
    reason_text: Option<&'a str>,
    damage: i16,
    hit_direction: u8,
    flags: u8,
    cooldown_counter: i8,
}

fn write_player_event(writer: &mut BinaryWriter, event: &PlayerEventWrite<'_>) {
    let reason_flags = if event.reason_text.is_some() {
        event.death_reason_flags | DEATH_REASON_TEXT_FLAG
    } else {
        event.death_reason_flags & !DEATH_REASON_TEXT_FLAG
    };
    writer.write_u8(event.player_id);
    writer.write_u8(reason_flags);
    if let Some(reason) = event.reason_text {
        write_string_fit(writer, reason);
    }
    writer.write_i16(event.damage);
    writer.write_u8(event.hit_direction);
    writer.write_u8(event.flags);
    writer.write_i8(event.cooldown_counter);
}

fn read_player_event(reader: &mut BinaryReader<'_>) -> Result<PlayerEventFields, PacketError> {
    let player_id = reader.read_u8()?;
    let death_reason_flags = reader.read_u8()?;
    let reason_text = if death_reason_flags & DEATH_REASON_TEXT_FLAG != 0 {
        Some(reader.read_string()?)
    } else {
        None
    };
    let damage = reader.read_i16()?;
    let hit_direction = reader.read_u8()?;
    let flags = reader.read_u8()?;
    let cooldown_counter = reader.read_i8()?;
    Ok(PlayerEventFields {
        player_id,
        death_reason_flags,
        reason_text,
        damage,
        hit_direction,
        flags,
        cooldown_counter,
    })
}

/// Packet 119: string combat text popup.
#[derive(Clone, Debug, PartialEq)]
pub struct CombatTextString {
    /// World X position in pixels.
    pub pos_x: f32,
    /// World Y position in pixels.
    pub pos_y: f32,
    /// Text color; alpha is sent as opaque.
    pub color: Color,
    /// Popup text.
    pub text: String,
}

impl CombatTextString {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_f32(self.pos_x);
        writer.write_f32(self.pos_y);
        write_rgb(writer, self.color);
        write_string_fit(writer, &self.text);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        Ok(Self {
            pos_x: reader.read_f32()?,
            pos_y: reader.read_f32()?,
            color: read_rgb(reader)?,
            text: reader.read_string()?,
        })
    }
}

/// Packet 81: numeric combat text popup.
#[derive(Clone, Debug, PartialEq)]
pub struct CombatTextNumber {
    /// World X position in pixels.
    pub pos_x: f32,
    /// World Y position in pixels.
    pub pos_y: f32,
    /// Text color; alpha is sent as opaque.
    pub color: Color,
    /// Numeric popup value.
    pub value: i32,
}

impl CombatTextNumber {
    fn write(&self, writer: &mut BinaryWriter) {
        writer.write_f32(self.pos_x);
        writer.write_f32(self.pos_y);
        write_rgb(writer, self.color);
        writer.write_i32(self.value);
    }

    fn read(reader: &mut BinaryReader<'_>) -> Result<Self, PacketError> {
        Ok(Self {
            pos_x: reader.read_f32()?,
            pos_y: reader.read_f32()?,
            color: read_rgb(reader)?,
            value: reader.read_i32()?,
        })
    }
}

fn write_rgb(writer: &mut BinaryWriter, color: Color) {
    writer.write_u8(color.r);
    writer.write_u8(color.g);
    writer.write_u8(color.b);
}

fn read_rgb(reader: &mut BinaryReader<'_>) -> Result<Color, PacketError> {
    let r = reader.read_u8()?;
    let g = reader.read_u8()?;
    let b = reader.read_u8()?;
    Ok(Color::rgb(r, g, b))
}

fn write_string_fit(writer: &mut BinaryWriter, value: &str) {
    writer
        .write_string(value)
        .expect("string length exceeds release-329 7-bit prefix range");
}

fn write_network_text_fit(writer: &mut BinaryWriter, value: &NetworkText) {
    writer
        .write_network_text(value)
        .expect("network text exceeds release-329 encoding limits");
}

/// Unified release-329 multiplayer sync packet.
#[derive(Clone, Debug, PartialEq)]
pub enum SyncPacket {
    /// Packet 17.
    TileEdit(TileEdit),
    /// Packet 23.
    NpcUpdate(NpcUpdate),
    /// Packet 27.
    ProjectileUpdate(ProjectileUpdate),
    /// Packet 28.
    NpcStrike(NpcStrike),
    /// Packet 29.
    ProjectileDestroy(ProjectileDestroy),
    /// Packet 32.
    ChestItemSync(ChestItemSync),
    /// Packet 33.
    ActiveChestSync(ActiveChestSync),
    /// Packet 82, module 1.
    NetModuleChat(NetModuleChat),
    /// Packet 107.
    StatusText(StatusText),
    /// Packet 117.
    PlayerHurtV2(PlayerHurtV2),
    /// Packet 118.
    PlayerDeathV2(PlayerDeathV2),
    /// Packet 119.
    CombatTextString(CombatTextString),
    /// Packet 81.
    CombatTextNumber(CombatTextNumber),
}

impl SyncPacket {
    /// Return the exact vanilla packet ID for this sync packet.
    pub fn packet_id(&self) -> u8 {
        match self {
            Self::TileEdit(_) => PACKET_ID_TILE_EDIT,
            Self::NpcUpdate(_) => PACKET_ID_NPC_UPDATE,
            Self::ProjectileUpdate(_) => PACKET_ID_PROJECTILE_UPDATE,
            Self::NpcStrike(_) => PACKET_ID_NPC_STRIKE,
            Self::ProjectileDestroy(_) => PACKET_ID_PROJECTILE_DESTROY,
            Self::ChestItemSync(_) => PACKET_ID_CHEST_ITEM_SYNC,
            Self::ActiveChestSync(_) => PACKET_ID_ACTIVE_CHEST_SYNC,
            Self::NetModuleChat(_) => PACKET_ID_NET_MODULE_CHAT,
            Self::StatusText(_) => PACKET_ID_STATUS_TEXT,
            Self::PlayerHurtV2(_) => PACKET_ID_PLAYER_HURT_V2,
            Self::PlayerDeathV2(_) => PACKET_ID_PLAYER_DEATH_V2,
            Self::CombatTextString(_) => PACKET_ID_COMBAT_TEXT_STRING,
            Self::CombatTextNumber(_) => PACKET_ID_COMBAT_TEXT_NUMBER,
        }
    }

    /// Decode one payload for `packet_id`.
    ///
    /// Returns `Ok(None)` when the packet ID is not handled by this module or,
    /// for packet 82, when the net module ID is not module 1.
    pub fn decode(packet_id: u8, payload: &[u8]) -> Result<Option<Self>, PacketError> {
        if packet_id == PACKET_ID_NET_MODULE_CHAT {
            let mut header = BinaryReader::new(payload);
            let module_id = header.read_u16()?;
            if module_id != NET_MODULE_ID_CHAT {
                return Ok(None);
            }
            let chat = NetModuleChat::read_rest(header.read_remaining())?;
            return Ok(Some(Self::NetModuleChat(chat)));
        }

        let mut reader = BinaryReader::new(payload);
        let packet = match packet_id {
            PACKET_ID_TILE_EDIT => Self::TileEdit(TileEdit::read(&mut reader)?),
            PACKET_ID_NPC_UPDATE => Self::NpcUpdate(NpcUpdate::read(&mut reader)?),
            PACKET_ID_PROJECTILE_UPDATE => {
                Self::ProjectileUpdate(ProjectileUpdate::read(&mut reader)?)
            }
            PACKET_ID_NPC_STRIKE => Self::NpcStrike(NpcStrike::read(&mut reader)?),
            PACKET_ID_PROJECTILE_DESTROY => {
                Self::ProjectileDestroy(ProjectileDestroy::read(&mut reader)?)
            }
            PACKET_ID_CHEST_ITEM_SYNC => Self::ChestItemSync(ChestItemSync::read(&mut reader)?),
            PACKET_ID_ACTIVE_CHEST_SYNC => {
                Self::ActiveChestSync(ActiveChestSync::read(&mut reader)?)
            }
            PACKET_ID_STATUS_TEXT => Self::StatusText(StatusText::read(&mut reader)?),
            PACKET_ID_PLAYER_HURT_V2 => Self::PlayerHurtV2(PlayerHurtV2::read(&mut reader)?),
            PACKET_ID_PLAYER_DEATH_V2 => Self::PlayerDeathV2(PlayerDeathV2::read(&mut reader)?),
            PACKET_ID_COMBAT_TEXT_STRING => {
                Self::CombatTextString(CombatTextString::read(&mut reader)?)
            }
            PACKET_ID_COMBAT_TEXT_NUMBER => {
                Self::CombatTextNumber(CombatTextNumber::read(&mut reader)?)
            }
            _ => return Ok(None),
        };
        reader.finish()?;
        Ok(Some(packet))
    }

    /// Encode a complete Terraria frame: `u16` total length, `u8` packet ID, payload.
    ///
    /// # Panics
    ///
    /// Panics if the encoded payload does not fit in a `u16` total frame
    /// length (larger than 65,532 bytes), which cannot happen for valid
    /// release-329 sync packets.
    pub fn encode_frame(&self) -> Vec<u8> {
        let mut payload = BinaryWriter::new();
        match self {
            Self::TileEdit(value) => value.write(&mut payload),
            Self::NpcUpdate(value) => value.write(&mut payload),
            Self::ProjectileUpdate(value) => value.write(&mut payload),
            Self::NpcStrike(value) => value.write(&mut payload),
            Self::ProjectileDestroy(value) => value.write(&mut payload),
            Self::ChestItemSync(value) => value.write(&mut payload),
            Self::ActiveChestSync(value) => value.write(&mut payload),
            Self::NetModuleChat(value) => value.write(&mut payload),
            Self::StatusText(value) => value.write(&mut payload),
            Self::PlayerHurtV2(value) => value.write(&mut payload),
            Self::PlayerDeathV2(value) => value.write(&mut payload),
            Self::CombatTextString(value) => value.write(&mut payload),
            Self::CombatTextNumber(value) => value.write(&mut payload),
        }
        let payload = payload.into_bytes();
        let total_len = u16::try_from(payload.len() + 3)
            .expect("release-329 sync packet payload exceeds u16 frame length");
        let mut frame = Vec::with_capacity(payload.len() + 3);
        frame.extend_from_slice(&total_len.to_le_bytes());
        frame.push(self.packet_id());
        frame.extend_from_slice(&payload);
        frame
    }
}

/// Outgoing client action queued for transmission to a server.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientAction {
    /// Packet 17 tile edit.
    TileEdit(TileEdit),
    /// Packet 28 NPC strike.
    NpcStrike(NpcStrike),
    /// Packet 82 module 1 client-to-server chat message.
    ChatMessage {
        /// Command string (for example `Say`).
        command: String,
        /// Message text.
        text: String,
    },
    /// Packet 32 chest slot update.
    ChestItemSync(ChestItemSync),
}

impl ClientAction {
    /// Convert this client action into the corresponding [`SyncPacket`].
    pub fn to_sync_packet(&self) -> SyncPacket {
        match self {
            Self::TileEdit(edit) => SyncPacket::TileEdit(edit.clone()),
            Self::NpcStrike(strike) => SyncPacket::NpcStrike(strike.clone()),
            Self::ChatMessage { command, text } => {
                SyncPacket::NetModuleChat(NetModuleChat::ClientToServer {
                    command: command.clone(),
                    text: text.clone(),
                })
            }
            Self::ChestItemSync(item) => SyncPacket::ChestItemSync(item.clone()),
        }
    }

    /// Encode this client action as a complete framed packet.
    pub fn encode_frame(&self) -> Vec<u8> {
        self.to_sync_packet().encode_frame()
    }
}

impl From<ClientAction> for SyncPacket {
    fn from(action: ClientAction) -> Self {
        match action {
            ClientAction::TileEdit(edit) => Self::TileEdit(edit),
            ClientAction::NpcStrike(strike) => Self::NpcStrike(strike),
            ClientAction::ChatMessage { command, text } => {
                Self::NetModuleChat(NetModuleChat::ClientToServer { command, text })
            }
            ClientAction::ChestItemSync(item) => Self::ChestItemSync(item),
        }
    }
}

/// Bounded queues for incoming decoded sync packets and outgoing client actions.
///
/// Both queues drop their oldest element when full and count the evictions.
/// A zero capacity queue retains nothing and counts every push as dropped.
#[derive(Clone, Debug)]
pub struct MultiplayerDeltaQueue {
    incoming: VecDeque<SyncPacket>,
    outgoing: VecDeque<ClientAction>,
    max_incoming: usize,
    max_outgoing: usize,
    dropped_incoming: usize,
    dropped_outgoing: usize,
}

impl Default for MultiplayerDeltaQueue {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_DELTA_QUEUE_CAPACITY)
    }
}

impl MultiplayerDeltaQueue {
    /// Create queues with independent incoming and outgoing capacities.
    pub fn new(max_incoming: usize, max_outgoing: usize) -> Self {
        Self {
            incoming: VecDeque::with_capacity(max_incoming),
            outgoing: VecDeque::with_capacity(max_outgoing),
            max_incoming,
            max_outgoing,
            dropped_incoming: 0,
            dropped_outgoing: 0,
        }
    }

    /// Create queues with the same bounded capacity in both directions.
    pub fn with_capacity(capacity: usize) -> Self {
        Self::new(capacity, capacity)
    }

    /// Maximum number of buffered incoming sync packets.
    pub fn max_incoming(&self) -> usize {
        self.max_incoming
    }

    /// Maximum number of buffered outgoing client actions.
    pub fn max_outgoing(&self) -> usize {
        self.max_outgoing
    }

    /// Push an incoming decoded sync packet, returning the evicted oldest one.
    pub fn push_incoming(&mut self, packet: SyncPacket) -> Option<SyncPacket> {
        if self.max_incoming == 0 {
            self.dropped_incoming += 1;
            return Some(packet);
        }
        let evicted = if self.incoming.len() >= self.max_incoming {
            self.dropped_incoming += 1;
            self.incoming.pop_front()
        } else {
            None
        };
        self.incoming.push_back(packet);
        evicted
    }

    /// Pop the oldest buffered incoming sync packet.
    pub fn pop_incoming(&mut self) -> Option<SyncPacket> {
        self.incoming.pop_front()
    }

    /// Number of buffered incoming sync packets.
    pub fn incoming_len(&self) -> usize {
        self.incoming.len()
    }

    /// Whether no incoming sync packets are buffered.
    pub fn incoming_is_empty(&self) -> bool {
        self.incoming.is_empty()
    }

    /// Number of incoming sync packets dropped because the queue was full.
    pub fn dropped_incoming(&self) -> usize {
        self.dropped_incoming
    }

    /// Borrow all buffered incoming packets in oldest-to-newest order.
    pub fn incoming(&self) -> &VecDeque<SyncPacket> {
        &self.incoming
    }

    /// Clear all buffered incoming packets.
    pub fn clear_incoming(&mut self) {
        self.incoming.clear();
    }

    /// Drain all incoming packets in oldest-to-newest order.
    pub fn drain_incoming(&mut self) -> Vec<SyncPacket> {
        self.incoming.drain(..).collect()
    }

    /// Push an outgoing client action, returning the evicted oldest one.
    pub fn push_outgoing(&mut self, action: ClientAction) -> Option<ClientAction> {
        if self.max_outgoing == 0 {
            self.dropped_outgoing += 1;
            return Some(action);
        }
        let evicted = if self.outgoing.len() >= self.max_outgoing {
            self.dropped_outgoing += 1;
            self.outgoing.pop_front()
        } else {
            None
        };
        self.outgoing.push_back(action);
        evicted
    }

    /// Queue a tile edit action.
    pub fn queue_tile_edit(&mut self, edit: TileEdit) -> Option<ClientAction> {
        self.push_outgoing(ClientAction::TileEdit(edit))
    }

    /// Queue an NPC strike action.
    pub fn queue_npc_strike(&mut self, strike: NpcStrike) -> Option<ClientAction> {
        self.push_outgoing(ClientAction::NpcStrike(strike))
    }

    /// Queue a client-to-server chat message action.
    pub fn queue_chat_message(
        &mut self,
        command: impl Into<String>,
        text: impl Into<String>,
    ) -> Option<ClientAction> {
        self.push_outgoing(ClientAction::ChatMessage {
            command: command.into(),
            text: text.into(),
        })
    }

    /// Queue a chest inventory slot update action.
    pub fn queue_chest_item(&mut self, item: ChestItemSync) -> Option<ClientAction> {
        self.push_outgoing(ClientAction::ChestItemSync(item))
    }

    /// Pop the oldest buffered outgoing client action.
    pub fn pop_outgoing(&mut self) -> Option<ClientAction> {
        self.outgoing.pop_front()
    }

    /// Number of buffered outgoing client actions.
    pub fn outgoing_len(&self) -> usize {
        self.outgoing.len()
    }

    /// Whether no outgoing client actions are buffered.
    pub fn outgoing_is_empty(&self) -> bool {
        self.outgoing.is_empty()
    }

    /// Number of outgoing actions dropped because the queue was full.
    pub fn dropped_outgoing(&self) -> usize {
        self.dropped_outgoing
    }

    /// Borrow all buffered outgoing actions in oldest-to-newest order.
    pub fn outgoing(&self) -> &VecDeque<ClientAction> {
        &self.outgoing
    }

    /// Clear all buffered outgoing actions.
    pub fn clear_outgoing(&mut self) {
        self.outgoing.clear();
    }

    /// Drain all outgoing actions in oldest-to-newest order.
    pub fn drain_outgoing(&mut self) -> Vec<ClientAction> {
        self.outgoing.drain(..).collect()
    }

    /// Drain and frame-encode all outgoing actions in oldest-to-newest order.
    pub fn drain_outgoing_frames(&mut self) -> Vec<Vec<u8>> {
        self.outgoing
            .drain(..)
            .map(|action| action.encode_frame())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(packet: SyncPacket) -> SyncPacket {
        let frame = packet.encode_frame();
        assert!(frame.len() >= 3);
        let total_len = usize::from(u16::from_le_bytes([frame[0], frame[1]]));
        assert_eq!(total_len, frame.len());
        assert_eq!(frame[2], packet.packet_id());
        let decoded = SyncPacket::decode(frame[2], &frame[3..])
            .expect("decode should succeed")
            .expect("packet id should be handled");
        assert_eq!(decoded, packet);
        decoded
    }

    fn tile_edit_sample() -> TileEdit {
        TileEdit {
            action: 14,
            tile_x: -1234,
            tile_y: 5678,
            var1: 73,
            var2: 4,
        }
    }

    fn npc_update_sample() -> NpcUpdate {
        NpcUpdate {
            npc_slot: 42,
            pos_x: 1024.5,
            pos_y: -32.25,
            vel_x: 1.5,
            vel_y: -0.75,
            target: 3,
            flags1: 0x05,
            flags2: 0x02,
            ai: [1.0, -2.0, 3.5, 4.25],
            npc_net_id: 17,
            life: None,
            release_owner: None,
        }
    }

    fn projectile_update_sample() -> ProjectileUpdate {
        ProjectileUpdate {
            proj_id: 9,
            pos_x: 12.5,
            pos_y: 34.75,
            vel_x: -3.25,
            vel_y: 8.0,
            owner: 2,
            proj_type: 145,
            flags1: 0x0b,
            flags2: 0x08,
            ai: [0.5, 1.5, 2.5],
            banner_id: None,
            damage: None,
            knockback: None,
            original_damage: None,
            uuid: None,
        }
    }

    fn npc_strike_sample() -> NpcStrike {
        NpcStrike {
            npc_slot: 7,
            damage: 250,
            knockback: 4.75,
            hit_direction: 1,
            crit: true,
        }
    }

    fn chest_item_sample() -> ChestItemSync {
        ChestItemSync {
            chest_id: 311,
            slot: 27,
            stack: 999,
            prefix: 12,
            item_id: 4956,
        }
    }

    fn sample_packets() -> Vec<SyncPacket> {
        vec![
            SyncPacket::TileEdit(tile_edit_sample()),
            SyncPacket::NpcUpdate(npc_update_sample()),
            SyncPacket::ProjectileUpdate(projectile_update_sample()),
            SyncPacket::NpcStrike(npc_strike_sample()),
            SyncPacket::ProjectileDestroy(ProjectileDestroy {
                proj_id: 14,
                owner: 3,
            }),
            SyncPacket::ChestItemSync(chest_item_sample()),
            SyncPacket::ActiveChestSync(ActiveChestSync {
                chest_id: 12,
                chest_x: 400,
                chest_y: 120,
                name: Some("Loot".to_owned()),
            }),
            SyncPacket::NetModuleChat(NetModuleChat::ClientToServer {
                command: "Say".to_owned(),
                text: "hello world".to_owned(),
            }),
            SyncPacket::NetModuleChat(NetModuleChat::ServerToClient {
                author_player_id: 5,
                text: NetworkText::localization_key(
                    "Multiplayer.Chat",
                    vec![NetworkText::literal("Alice"), NetworkText::literal("hi")],
                ),
                color: Color::rgb(200, 180, 160),
            }),
            SyncPacket::StatusText(StatusText {
                max_width: 480,
                color: Color::rgb(255, 220, 100),
                text: "Status ready".to_owned(),
            }),
            SyncPacket::PlayerHurtV2(PlayerHurtV2 {
                player_id: 2,
                death_reason_flags: DEATH_REASON_TEXT_FLAG | 0x01,
                reason_text: Some("Fell into lava".to_owned()),
                damage: 120,
                hit_direction: 2,
                flags: 0x03,
                cooldown_counter: -1,
            }),
            SyncPacket::PlayerDeathV2(PlayerDeathV2 {
                player_id: 2,
                death_reason_flags: 0x01,
                reason_text: None,
                damage: 999,
                hit_direction: 0,
                flags: 0x01,
                cooldown_counter: 12,
            }),
            SyncPacket::CombatTextString(CombatTextString {
                pos_x: 100.25,
                pos_y: 200.5,
                color: Color::rgb(255, 64, 32),
                text: "Critical!".to_owned(),
            }),
            SyncPacket::CombatTextNumber(CombatTextNumber {
                pos_x: -50.5,
                pos_y: 600.0,
                color: Color::rgb(64, 255, 128),
                value: 12345,
            }),
        ]
    }

    #[test]
    fn tile_edit_round_trip() {
        round_trip(SyncPacket::TileEdit(tile_edit_sample()));
    }

    #[test]
    fn npc_update_round_trip_without_optionals() {
        round_trip(SyncPacket::NpcUpdate(npc_update_sample()));
    }

    #[test]
    fn npc_update_round_trip_one_byte_life() {
        let mut npc = npc_update_sample();
        npc.flags1 |= NPC_FLAG_LIFE_8;
        npc.life = Some(211);
        round_trip(SyncPacket::NpcUpdate(npc));
    }

    #[test]
    fn npc_update_round_trip_two_byte_life_and_release_owner() {
        let mut npc = npc_update_sample();
        npc.flags1 |= NPC_FLAG_LIFE_16;
        npc.flags2 |= NPC_FLAG_RELEASE_OWNER;
        npc.life = Some(4200);
        npc.release_owner = Some(3);
        round_trip(SyncPacket::NpcUpdate(npc));
    }

    #[test]
    fn npc_update_round_trip_four_byte_life_negative() {
        let mut npc = npc_update_sample();
        npc.flags1 |= NPC_FLAG_LIFE_32;
        npc.life = Some(-250_000);
        round_trip(SyncPacket::NpcUpdate(npc));
    }

    #[test]
    fn npc_update_round_trip_four_byte_high_life() {
        let mut npc = npc_update_sample();
        npc.flags1 |= NPC_FLAG_LIFE_32;
        npc.life = Some(1_000_000);
        round_trip(SyncPacket::NpcUpdate(npc));
    }

    #[test]
    fn projectile_update_round_trip_minimal() {
        round_trip(SyncPacket::ProjectileUpdate(projectile_update_sample()));
    }

    #[test]
    fn projectile_update_round_trip_all_optional_fields() {
        let mut proj = projectile_update_sample();
        proj.flags1 |= PROJ_FLAG_BANNER_ID | PROJ_FLAG_DAMAGE;
        proj.flags2 |= PROJ_FLAG_KNOCKBACK | PROJ_FLAG_ORIGINAL_DAMAGE | PROJ_FLAG_UUID;
        proj.banner_id = Some(77);
        proj.damage = Some(88);
        proj.knockback = Some(6.5);
        proj.original_damage = Some(90);
        proj.uuid = Some(-1234);
        round_trip(SyncPacket::ProjectileUpdate(proj));
    }

    #[test]
    fn npc_strike_round_trip() {
        round_trip(SyncPacket::NpcStrike(npc_strike_sample()));
        let mut non_crit = npc_strike_sample();
        non_crit.crit = false;
        round_trip(SyncPacket::NpcStrike(non_crit));
    }

    #[test]
    fn projectile_destroy_round_trip() {
        round_trip(SyncPacket::ProjectileDestroy(ProjectileDestroy {
            proj_id: -12,
            owner: 255,
        }));
    }

    #[test]
    fn chest_item_sync_round_trip() {
        round_trip(SyncPacket::ChestItemSync(chest_item_sample()));
    }

    #[test]
    fn active_chest_sync_round_trip_named_and_unnamed() {
        round_trip(SyncPacket::ActiveChestSync(ActiveChestSync {
            chest_id: 12,
            chest_x: 400,
            chest_y: 120,
            name: Some("Loot".to_owned()),
        }));
        round_trip(SyncPacket::ActiveChestSync(ActiveChestSync {
            chest_id: -1,
            chest_x: 0,
            chest_y: 0,
            name: None,
        }));
    }

    #[test]
    fn net_module_chat_client_to_server_round_trip() {
        round_trip(SyncPacket::NetModuleChat(NetModuleChat::ClientToServer {
            command: "Say".to_owned(),
            text: "hello world".to_owned(),
        }));
    }

    #[test]
    fn net_module_chat_server_to_client_round_trip() {
        round_trip(SyncPacket::NetModuleChat(NetModuleChat::ServerToClient {
            author_player_id: 5,
            text: NetworkText::formattable(
                "{0}: {1}",
                vec![
                    NetworkText::literal("Bob"),
                    NetworkText::localization_key("Chat.Hello", vec![]),
                ],
            ),
            color: Color::rgb(0x12, 0x34, 0x56),
        }));
    }

    #[test]
    fn net_module_chat_non_chat_module_returns_none() {
        let mut writer = BinaryWriter::new();
        writer.write_u16(2);
        writer.write_u8(0);
        let payload = writer.into_bytes();
        assert_eq!(
            SyncPacket::decode(PACKET_ID_NET_MODULE_CHAT, &payload).unwrap(),
            None
        );
    }

    #[test]
    fn status_text_round_trip_and_mode_one_decode() {
        round_trip(SyncPacket::StatusText(StatusText {
            max_width: 1024,
            color: Color::rgb(10, 20, 30),
            text: "Ready".to_owned(),
        }));

        let mut writer = BinaryWriter::new();
        writer.write_i16(320);
        write_rgb(&mut writer, Color::rgb(1, 2, 3));
        writer.write_u8(1);
        writer.write_string("Mods.Status.Key").unwrap();
        let payload = writer.into_bytes();
        let decoded = SyncPacket::decode(PACKET_ID_STATUS_TEXT, &payload)
            .unwrap()
            .unwrap();
        assert_eq!(
            decoded,
            SyncPacket::StatusText(StatusText {
                max_width: 320,
                color: Color::rgb(1, 2, 3),
                text: "Mods.Status.Key".to_owned(),
            })
        );
    }

    #[test]
    fn status_text_rejects_invalid_network_mode() {
        let mut writer = BinaryWriter::new();
        writer.write_i16(100);
        write_rgb(&mut writer, Color::rgb(1, 2, 3));
        writer.write_u8(9);
        writer.write_string("bad").unwrap();
        let payload = writer.into_bytes();
        assert_eq!(
            SyncPacket::decode(PACKET_ID_STATUS_TEXT, &payload),
            Err(PacketError::InvalidNetworkTextMode(9))
        );
    }

    #[test]
    fn player_hurt_v2_round_trip_with_and_without_reason() {
        round_trip(SyncPacket::PlayerHurtV2(PlayerHurtV2 {
            player_id: 4,
            death_reason_flags: DEATH_REASON_TEXT_FLAG | 0x05,
            reason_text: Some("Burned".to_owned()),
            damage: 77,
            hit_direction: 3,
            flags: 0x02,
            cooldown_counter: -8,
        }));
        round_trip(SyncPacket::PlayerHurtV2(PlayerHurtV2 {
            player_id: 4,
            death_reason_flags: 0x05,
            reason_text: None,
            damage: 10,
            hit_direction: 0,
            flags: 0x00,
            cooldown_counter: 0,
        }));
    }

    #[test]
    fn player_death_v2_round_trip_with_and_without_reason() {
        round_trip(SyncPacket::PlayerDeathV2(PlayerDeathV2 {
            player_id: 6,
            death_reason_flags: DEATH_REASON_TEXT_FLAG,
            reason_text: Some("Suffocated".to_owned()),
            damage: 500,
            hit_direction: 1,
            flags: 0x01,
            cooldown_counter: 4,
        }));
        round_trip(SyncPacket::PlayerDeathV2(PlayerDeathV2 {
            player_id: 6,
            death_reason_flags: 0x01,
            reason_text: None,
            damage: 123,
            hit_direction: 2,
            flags: 0x00,
            cooldown_counter: -1,
        }));
    }

    #[test]
    fn combat_text_string_round_trip() {
        round_trip(SyncPacket::CombatTextString(CombatTextString {
            pos_x: 1.25,
            pos_y: -99.5,
            color: Color::rgb(255, 128, 0),
            text: "Critical!".to_owned(),
        }));
    }

    #[test]
    fn combat_text_number_round_trip() {
        round_trip(SyncPacket::CombatTextNumber(CombatTextNumber {
            pos_x: -12.5,
            pos_y: 345.75,
            color: Color::rgb(0, 200, 255),
            value: -987_654,
        }));
    }

    #[test]
    fn all_sample_packets_round_trip_and_have_total_length_headers() {
        for packet in sample_packets() {
            let frame = packet.encode_frame();
            assert_eq!(
                usize::from(u16::from_le_bytes([frame[0], frame[1]])),
                frame.len()
            );
            assert_eq!(frame[2], packet.packet_id());
            let decoded = SyncPacket::decode(frame[2], &frame[3..]).unwrap().unwrap();
            assert_eq!(decoded, packet);
        }
    }

    #[test]
    fn unknown_packet_id_returns_none() {
        assert_eq!(SyncPacket::decode(200, &[1, 2, 3]).unwrap(), None);
        assert_eq!(SyncPacket::decode(0, &[]).unwrap(), None);
    }

    #[test]
    fn truncated_payloads_return_errors() {
        for packet in sample_packets() {
            let frame = packet.encode_frame();
            let packet_id = frame[2];
            let payload = &frame[3..];
            assert!(!payload.is_empty());
            for cut in 0..payload.len() {
                let result = SyncPacket::decode(packet_id, &payload[..cut]);
                assert!(
                    result.is_err(),
                    "packet {packet_id} unexpectedly decoded from truncated length {cut}"
                );
            }
        }
    }

    #[test]
    fn trailing_payload_bytes_return_errors() {
        for packet in sample_packets() {
            let frame = packet.encode_frame();
            let packet_id = frame[2];
            let mut payload = frame[3..].to_vec();
            payload.push(0xaa);
            assert!(
                SyncPacket::decode(packet_id, &payload).is_err(),
                "packet {packet_id} should reject trailing bytes"
            );
        }
    }

    #[test]
    fn delta_queue_collects_incoming_and_drops_oldest_when_full() {
        let mut queue = MultiplayerDeltaQueue::with_capacity(2);
        assert_eq!(queue.max_incoming(), 2);
        assert_eq!(queue.max_outgoing(), 2);
        assert!(queue.incoming_is_empty());

        let first = SyncPacket::TileEdit(tile_edit_sample());
        let second = SyncPacket::NpcStrike(npc_strike_sample());
        let third = SyncPacket::ChestItemSync(chest_item_sample());
        assert_eq!(queue.push_incoming(first.clone()), None);
        assert_eq!(queue.push_incoming(second.clone()), None);
        assert_eq!(queue.incoming_len(), 2);
        assert_eq!(queue.dropped_incoming(), 0);

        assert_eq!(queue.push_incoming(third.clone()), Some(first));
        assert_eq!(queue.incoming_len(), 2);
        assert_eq!(queue.dropped_incoming(), 1);
        assert_eq!(queue.incoming().front(), Some(&second));
        assert_eq!(queue.pop_incoming(), Some(second));
        assert_eq!(queue.pop_incoming(), Some(third));
        assert!(queue.incoming_is_empty());
    }

    #[test]
    fn delta_queue_buffers_outgoing_actions_and_encodes_frames() {
        let mut queue = MultiplayerDeltaQueue::new(4, 3);
        assert_eq!(queue.queue_tile_edit(tile_edit_sample()), None);
        assert_eq!(queue.queue_npc_strike(npc_strike_sample()), None);
        assert_eq!(queue.queue_chat_message("Say", "hello from client"), None);
        assert_eq!(queue.outgoing_len(), 3);
        assert_eq!(queue.dropped_outgoing(), 0);

        let evicted = queue
            .queue_chest_item(chest_item_sample())
            .expect("oldest action should be evicted");
        assert_eq!(evicted, ClientAction::TileEdit(tile_edit_sample()));
        assert_eq!(queue.outgoing_len(), 3);
        assert_eq!(queue.dropped_outgoing(), 1);

        let expected = vec![
            ClientAction::NpcStrike(npc_strike_sample()).encode_frame(),
            ClientAction::ChatMessage {
                command: "Say".to_owned(),
                text: "hello from client".to_owned(),
            }
            .encode_frame(),
            ClientAction::ChestItemSync(chest_item_sample()).encode_frame(),
        ];
        assert_eq!(queue.drain_outgoing_frames(), expected);
        assert!(queue.outgoing_is_empty());
        assert_eq!(queue.pop_outgoing(), None);
    }

    #[test]
    fn delta_queue_zero_capacity_drops_everything() {
        let mut queue = MultiplayerDeltaQueue::new(0, 0);
        let packet = SyncPacket::TileEdit(tile_edit_sample());
        assert_eq!(queue.push_incoming(packet.clone()), Some(packet));
        assert_eq!(queue.incoming_len(), 0);
        assert_eq!(queue.dropped_incoming(), 1);

        let action = ClientAction::NpcStrike(npc_strike_sample());
        assert_eq!(queue.push_outgoing(action.clone()), Some(action));
        assert_eq!(queue.outgoing_len(), 0);
        assert_eq!(queue.dropped_outgoing(), 1);
    }
}
