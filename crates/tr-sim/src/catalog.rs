//! Data-driven catalog definitions for Terraria v1.4.6.2 entities, items, tiles, and recipes.
//!
//! Entries are stored in ascending-ID vectors. The typed lookup methods accept
//! both dense tables indexed by [`tr_core::TileId::index`] and sparse starter
//! subsets. Catalogs serialize to a compact little-endian binary format with a
//! fixed header, so `tr-prepare` and `tr-app` can move full extracted tables
//! across the no_std boundary without serde or JSON.

use alloc::vec;
use alloc::vec::Vec;
use core::{error::Error, fmt};
use tr_core::{
    BUFF_COUNT, BuffId, CUR_RELEASE, ITEM_COUNT, IdError, ItemId, NPC_COUNT, NpcId,
    PROJECTILE_COUNT, ProjId, TILE_COUNT, TileId, UnsupportedRelease, WALL_COUNT, WallId,
    check_release,
};

/// Binary catalog magic and format version prefix.
pub const CATALOG_MAGIC: [u8; 6] = *b"TRCAT1";

/// Item use-style animation selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UseStyle {
    /// No use animation.
    #[default]
    None = 0,
    /// Overhead swing.
    Swing = 1,
    /// Food / quick consumable animation.
    EatFood = 2,
    /// Forward thrust.
    Thrust = 3,
    /// Held-up item (torches, potions?).
    HoldUp = 4,
    /// Ranged shot / bow release.
    Shoot = 5,
    /// Long potion drink.
    DrinkLong = 6,
    /// Legacy potion drink.
    DrinkOld = 7,
    /// Golf swing.
    GolfPlay = 8,
    /// Liquid drink animation.
    DrinkLiquid = 9,
    /// Hidden / custom animation.
    HiddenAnimation = 10,
    /// Lawn mower sweep.
    MowTheLawn = 11,
    /// Guitar strum.
    Guitar = 12,
    /// Rapier thrust.
    Rapier = 13,
    /// Raise lamp overhead.
    RaiseLamp = 14,
}

impl UseStyle {
    /// Number of defined animation tags.
    pub const COUNT: u8 = 15;

    /// Return the wire tag of this style.
    pub const fn tag(self) -> u8 {
        self as u8
    }

    /// Decode a wire tag, rejecting values above [`Self::COUNT`].
    pub const fn from_tag(tag: u8) -> Option<Self> {
        Some(match tag {
            0 => Self::None,
            1 => Self::Swing,
            2 => Self::EatFood,
            3 => Self::Thrust,
            4 => Self::HoldUp,
            5 => Self::Shoot,
            6 => Self::DrinkLong,
            7 => Self::DrinkOld,
            8 => Self::GolfPlay,
            9 => Self::DrinkLiquid,
            10 => Self::HiddenAnimation,
            11 => Self::MowTheLawn,
            12 => Self::Guitar,
            13 => Self::Rapier,
            14 => Self::RaiseLamp,
            _ => return None,
        })
    }
}

/// Static tile definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileDef {
    pub id: TileId,
    pub solid: bool,
    pub solid_top: bool,
    pub frame_important: bool,
    pub no_attach: bool,
    pub lava_death: bool,
    pub water_death: bool,
    pub min_pick: u16,
    pub mine_resist: f32,
    pub light_rgb: [f32; 3],
    pub drop_item: Option<ItemId>,
    pub block_light: bool,
}

/// Static wall definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallDef {
    pub id: WallId,
    pub house: bool,
    pub drop_item: Option<ItemId>,
}

/// Static item definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemDef {
    pub id: ItemId,
    pub max_stack: u16,
    pub damage: i32,
    pub knockback: f32,
    pub crit: i8,
    pub use_time: u16,
    pub use_animation: u16,
    pub use_style: UseStyle,
    pub auto_reuse: bool,
    pub pick: u16,
    pub axe: u16,
    pub hammer: u16,
    pub create_tile: Option<TileId>,
    pub place_style: u16,
    pub create_wall: Option<WallId>,
    pub shoot: Option<ProjId>,
    pub shoot_speed: f32,
    pub mana: u16,
    pub heal_life: i32,
    pub heal_mana: i32,
    pub buff_type: Option<BuffId>,
    pub buff_time: u32,
    pub defense: i32,
    pub accessory: bool,
    pub consumable: bool,
    pub value: i32,
    pub rare: i8,
    pub ammo: u16,
    pub use_ammo: u16,
}

/// Static NPC definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NpcDef {
    pub id: NpcId,
    pub ai_style: u16,
    pub width: f32,
    pub height: f32,
    pub life_max: i32,
    pub damage: i32,
    pub defense: i32,
    pub knockback_resist: f32,
    pub value: f32,
    pub boss: bool,
    pub town_npc: bool,
    pub friendly: bool,
    pub no_gravity: bool,
    pub no_tile_collide: bool,
}

/// Static projectile definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjDef {
    pub id: ProjId,
    pub ai_style: u16,
    pub width: f32,
    pub height: f32,
    pub friendly: bool,
    pub hostile: bool,
    pub penetrate: i32,
    pub time_left: u32,
    pub tile_collide: bool,
    pub extra_updates: u8,
}

/// Static buff / debuff definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuffDef {
    pub id: BuffId,
    pub debuff: bool,
    pub no_save: bool,
    pub light_pet: bool,
    pub vanity_pet: bool,
}

/// Errors returned while loading a binary catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogError {
    /// Header did not start with [`CATALOG_MAGIC`].
    BadMagic,
    /// Header release was not the supported release.
    UnsupportedRelease(UnsupportedRelease),
    /// Input ended before the record completed.
    UnexpectedEof,
    /// Bytes remained after all six sections.
    TrailingBytes,
    /// A section count exceeded its `tr-core` domain size.
    TooManyEntries { section: &'static str, count: usize },
    /// Unknown flag bits were set in a record.
    InvalidFlags,
    /// Unknown [`UseStyle`] wire tag.
    InvalidUseStyle(u8),
    /// A serialized ID was outside its domain.
    InvalidId(IdError),
    /// Section IDs were not strictly ascending.
    NonAscendingIds(&'static str),
}

impl From<IdError> for CatalogError {
    fn from(value: IdError) -> Self {
        Self::InvalidId(value)
    }
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => f.write_str("bad catalog magic"),
            Self::UnsupportedRelease(error) => error.fmt(f),
            Self::UnexpectedEof => f.write_str("truncated catalog record"),
            Self::TrailingBytes => f.write_str("trailing bytes after catalog"),
            Self::TooManyEntries { section, count } => {
                write!(f, "{section} section has too many entries: {count}")
            }
            Self::InvalidFlags => f.write_str("invalid catalog record flags"),
            Self::InvalidUseStyle(tag) => write!(f, "invalid use style {tag}"),
            Self::InvalidId(error) => error.fmt(f),
            Self::NonAscendingIds(section) => write!(f, "{section} IDs are not ascending"),
        }
    }
}

impl Error for CatalogError {}

/// Complete immutable catalog indexed by typed IDs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameCatalog {
    pub tiles: Vec<TileDef>,
    pub walls: Vec<WallDef>,
    pub items: Vec<ItemDef>,
    pub npcs: Vec<NpcDef>,
    pub projectiles: Vec<ProjDef>,
    pub buffs: Vec<BuffDef>,
}

fn find_def<T, I: Copy + Eq>(
    defs: &[T],
    id: I,
    index: usize,
    id_of: impl Fn(&T) -> I,
) -> Option<&T> {
    if let Some(def) = defs.get(index) {
        if id_of(def) == id {
            return Some(def);
        }
    }
    defs.iter().find(|def| id_of(def) == id)
}

impl GameCatalog {
    /// Construct an empty catalog.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Look up a tile by typed ID.
    pub fn tile(&self, id: TileId) -> Option<&TileDef> {
        find_def(&self.tiles, id, id.index(), |def| def.id)
    }

    /// Look up a wall by typed ID.
    pub fn wall(&self, id: WallId) -> Option<&WallDef> {
        find_def(&self.walls, id, id.index(), |def| def.id)
    }

    /// Look up an item by typed ID.
    pub fn item(&self, id: ItemId) -> Option<&ItemDef> {
        find_def(&self.items, id, id.index(), |def| def.id)
    }

    /// Look up an NPC by typed ID.
    pub fn npc(&self, id: NpcId) -> Option<&NpcDef> {
        find_def(&self.npcs, id, id.index(), |def| def.id)
    }

    /// Look up a projectile by typed ID.
    pub fn proj(&self, id: ProjId) -> Option<&ProjDef> {
        find_def(&self.projectiles, id, id.index(), |def| def.id)
    }

    /// Look up a buff by typed ID.
    pub fn buff(&self, id: BuffId) -> Option<&BuffDef> {
        find_def(&self.buffs, id, id.index(), |def| def.id)
    }

    /// Encode the catalog as `magic || release || sections`.
    ///
    /// Each section is a little-endian `u32` count followed by records in
    /// ascending ID order.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&CATALOG_MAGIC);
        put_i32(&mut out, CUR_RELEASE);
        encode_section(&mut out, &self.tiles);
        encode_section(&mut out, &self.walls);
        encode_section(&mut out, &self.items);
        encode_section(&mut out, &self.npcs);
        encode_section(&mut out, &self.projectiles);
        encode_section(&mut out, &self.buffs);
        out
    }

    /// Decode and validate a binary catalog.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CatalogError> {
        if bytes.len() < CATALOG_MAGIC.len() || bytes[..CATALOG_MAGIC.len()] != CATALOG_MAGIC {
            return Err(CatalogError::BadMagic);
        }
        let mut reader = Reader::new(&bytes[CATALOG_MAGIC.len()..]);
        let release = reader.i32()?;
        check_release(release).map_err(CatalogError::UnsupportedRelease)?;
        let catalog = Self {
            tiles: decode_section(&mut reader)?,
            walls: decode_section(&mut reader)?,
            items: decode_section(&mut reader)?,
            npcs: decode_section(&mut reader)?,
            projectiles: decode_section(&mut reader)?,
            buffs: decode_section(&mut reader)?,
        };
        if reader.remaining() != 0 {
            return Err(CatalogError::TrailingBytes);
        }
        Ok(catalog)
    }

    /// Catalog pre-populated with core vanilla entries for headless tests.
    pub fn starter_vanilla() -> Self {
        let mut catalog = Self::empty();
        catalog.tiles = vec![
            solid(0, 0, Some(2)),
            solid(1, 0, Some(3)),
            TileDef {
                ..solid(2, 0, None)
            },
            TileDef {
                frame_important: true,
                no_attach: true,
                water_death: true,
                lava_death: true,
                ..base_tile(3)
            },
            TileDef {
                frame_important: true,
                no_attach: true,
                water_death: true,
                drop_item: Some(valid_id(8)),
                light_rgb: [1.0, 0.85, 0.55],
                ..base_tile(4)
            },
            TileDef {
                frame_important: true,
                no_attach: true,
                lava_death: true,
                drop_item: Some(valid_id(9)),
                ..base_tile(5)
            },
            solid(6, 35, Some(11)),
            solid(7, 0, Some(12)),
            solid(8, 55, Some(13)),
            solid(9, 45, Some(14)),
            TileDef {
                frame_important: true,
                ..base_tile(10)
            },
            TileDef {
                frame_important: true,
                ..base_tile(11)
            },
            TileDef {
                frame_important: true,
                solid: true,
                drop_item: Some(valid_id(15)),
                ..base_tile(16)
            },
            TileDef {
                frame_important: true,
                solid: true,
                light_rgb: [1.0, 0.65, 0.3],
                drop_item: Some(valid_id(17)),
                ..base_tile(17)
            },
            TileDef {
                frame_important: true,
                drop_item: Some(valid_id(36)),
                ..base_tile(18)
            },
            TileDef {
                frame_important: true,
                drop_item: Some(valid_id(94)),
                ..base_tile(19)
            },
            TileDef {
                frame_important: true,
                no_attach: true,
                water_death: true,
                lava_death: true,
                ..base_tile(20)
            },
            TileDef {
                frame_important: true,
                drop_item: Some(valid_id(58)),
                ..base_tile(21)
            },
            solid(23, 0, None),
            TileDef {
                min_pick: 65,
                ..solid(24, 65, None)
            },
            solid(25, 0, None),
            solid(26, 65, None),
            TileDef {
                frame_important: true,
                no_attach: true,
                ..base_tile(27)
            },
            solid(28, 0, None),
            solid(30, 0, Some(9)),
            solid(31, 0, None),
            solid(32, 65, None),
            solid(35, 0, None),
            solid(37, 0, None),
            TileDef {
                light_rgb: [0.9, 0.35, 0.1],
                ..solid(58, 65, None)
            },
            solid(147, 0, None),
            solid(151, 0, None),
            TileDef {
                frame_important: true,
                light_rgb: [1.0, 0.65, 0.3],
                drop_item: Some(valid_id(966)),
                ..base_tile(215)
            },
            solid(226, 0, None),
            TileDef {
                mine_resist: 4.0,
                ..solid(346, 200, None)
            },
        ];
        catalog.walls = vec![
            base_wall(1),
            base_wall(2),
            WallDef {
                house: true,
                ..base_wall(4)
            },
        ];
        catalog.items = vec![
            ItemDef {
                damage: 5,
                knockback: 2.0,
                use_time: 12,
                use_animation: 12,
                use_style: UseStyle::Swing,
                auto_reuse: true,
                pick: 40,
                value: 100,
                ..base_item(1)
            },
            block_item(2, 999, 0),
            block_item(3, 999, 1),
            ItemDef {
                damage: 9,
                use_time: 20,
                use_animation: 20,
                use_style: UseStyle::Swing,
                auto_reuse: true,
                hammer: 40,
                value: 100,
                ..base_item(7)
            },
            ItemDef {
                use_style: UseStyle::HoldUp,
                ..block_item(8, 99, 4)
            },
            block_item(9, 999, 30),
            ItemDef {
                damage: 7,
                use_time: 15,
                use_animation: 15,
                use_style: UseStyle::Swing,
                auto_reuse: true,
                axe: 35,
                value: 100,
                ..base_item(10)
            },
            stack_item(11, 999),
            stack_item(12, 999),
            stack_item(13, 999),
            stack_item(14, 999),
            block_item(15, 99, 16),
            block_item(17, 99, 17),
            stack_item(22, 999),
            stack_item(23, 999),
            ItemDef {
                damage: 7,
                knockback: 4.0,
                crit: 4,
                use_time: 13,
                use_animation: 13,
                use_style: UseStyle::Swing,
                value: 500,
                ..base_item(24)
            },
            potion_item(28, 50, 0, 300),
            block_item(36, 99, 18),
            ItemDef {
                max_stack: 999,
                damage: 5,
                knockback: 2.0,
                crit: 4,
                use_style: UseStyle::Shoot,
                consumable: true,
                value: 5,
                ammo: 1,
                ..base_item(40)
            },
            ItemDef {
                damage: 4,
                knockback: 4.0,
                crit: 4,
                use_time: 29,
                use_animation: 29,
                use_style: UseStyle::Shoot,
                shoot: Some(valid_id(1)),
                shoot_speed: 6.1,
                value: 100,
                use_ammo: 1,
                ..base_item(43)
            },
            stack_item(57, 999),
            block_item(58, 99, 21),
            stack_item(71, 100),
            stack_item(72, 100),
            stack_item(73, 100),
            stack_item(74, 100),
            ItemDef {
                max_stack: 999,
                use_style: UseStyle::EatFood,
                consumable: true,
                heal_mana: 20,
                ..base_item(75)
            },
            block_item(94, 999, 19),
            potion_item(188, 100, 0, 3000),
            potion_item(189, 0, 100, 2500),
            potion_item(499, 150, 0, 5000),
            stack_item(704, 999),
            ItemDef {
                damage: 115,
                knockback: 6.5,
                crit: 4,
                use_time: 14,
                use_animation: 14,
                use_style: UseStyle::Swing,
                auto_reuse: true,
                shoot: Some(valid_id(132)),
                shoot_speed: 12.0,
                value: 100_000,
                rare: 8,
                ..base_item(757)
            },
            block_item(966, 99, 215),
            stack_item(1257, 999),
            ItemDef {
                damage: 77,
                knockback: 1.5,
                crit: 4,
                use_time: 5,
                use_animation: 5,
                use_style: UseStyle::Shoot,
                auto_reuse: true,
                shoot: Some(valid_id(14)),
                shoot_speed: 14.0,
                value: 150_000,
                rare: 9,
                use_ammo: 1,
                ..base_item(1553)
            },
            ItemDef {
                damage: 200,
                knockback: 6.5,
                crit: 4,
                use_time: 16,
                use_animation: 16,
                use_style: UseStyle::Swing,
                auto_reuse: true,
                shoot: Some(valid_id(502)),
                shoot_speed: 10.0,
                value: 500_000,
                rare: 10,
                ..base_item(3063)
            },
            ItemDef {
                damage: 190,
                knockback: 8.0,
                crit: 4,
                use_time: 25,
                use_animation: 25,
                use_style: UseStyle::Thrust,
                auto_reuse: true,
                shoot: Some(valid_id(489)),
                shoot_speed: 16.0,
                value: 500_000,
                rare: 10,
                ..base_item(3389)
            },
            ItemDef {
                damage: 100,
                crit: 4,
                use_time: 10,
                use_animation: 10,
                use_style: UseStyle::Shoot,
                auto_reuse: true,
                shoot: Some(valid_id(632)),
                shoot_speed: 12.0,
                mana: 12,
                value: 500_000,
                rare: 10,
                ..base_item(3540)
            },
            ItemDef {
                damage: 190,
                knockback: 6.5,
                crit: 4,
                use_time: 30,
                use_animation: 30,
                use_style: UseStyle::Swing,
                auto_reuse: true,
                shoot: Some(valid_id(933)),
                shoot_speed: 12.0,
                value: 500_000,
                rare: 10,
                ..base_item(4956)
            },
        ];
        catalog.npcs = vec![
            NpcDef {
                ai_style: 1,
                width: 32.0,
                height: 24.0,
                life_max: 25,
                damage: 7,
                ..base_npc(1)
            },
            NpcDef {
                ai_style: 2,
                width: 32.0,
                height: 32.0,
                life_max: 60,
                damage: 18,
                ..base_npc(2)
            },
            NpcDef {
                ai_style: 3,
                width: 28.0,
                height: 44.0,
                life_max: 45,
                damage: 14,
                defense: 2,
                ..base_npc(3)
            },
            NpcDef {
                ai_style: 4,
                width: 100.0,
                height: 100.0,
                life_max: 2800,
                damage: 15,
                defense: 12,
                knockback_resist: 0.5,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(4)
            },
            NpcDef {
                ai_style: 5,
                width: 20.0,
                height: 20.0,
                life_max: 8,
                damage: 12,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(5)
            },
            NpcDef {
                ai_style: 3,
                width: 26.0,
                height: 40.0,
                life_max: 30,
                damage: 15,
                ..base_npc(6)
            },
            NpcDef {
                ai_style: 6,
                width: 32.0,
                height: 32.0,
                life_max: 150,
                damage: 22,
                defense: 2,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(13)
            },
            town_npc(17),
            town_npc(18),
            town_npc(19),
            town_npc(20),
            town_npc(22),
            NpcDef {
                ai_style: 11,
                width: 122.0,
                height: 122.0,
                life_max: 4400,
                damage: 70,
                defense: 14,
                knockback_resist: 0.5,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(35)
            },
            town_npc(38),
            NpcDef {
                ai_style: 15,
                width: 98.0,
                height: 92.0,
                life_max: 2000,
                damage: 40,
                defense: 10,
                knockback_resist: 0.5,
                boss: true,
                ..base_npc(50)
            },
            town_npc(54),
            town_npc(106),
            town_npc(107),
            NpcDef {
                ai_style: 27,
                width: 100.0,
                height: 100.0,
                life_max: 8000,
                damage: 50,
                defense: 12,
                knockback_resist: 0.5,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(113)
            },
            town_npc(124),
            NpcDef {
                ai_style: 6,
                width: 32.0,
                height: 32.0,
                life_max: 8000,
                damage: 40,
                knockback_resist: 0.5,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(134)
            },
            town_npc(160),
            town_npc(178),
            town_npc(207),
            town_npc(208),
            town_npc(209),
            NpcDef {
                ai_style: 43,
                width: 92.0,
                height: 80.0,
                life_max: 3400,
                damage: 30,
                defense: 8,
                knockback_resist: 0.5,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(222)
            },
            town_npc(227),
            town_npc(228),
            NpcDef {
                ai_style: 35,
                width: 120.0,
                height: 120.0,
                life_max: 30_000,
                damage: 50,
                defense: 20,
                knockback_resist: 0.8,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(245)
            },
            NpcDef {
                ai_style: 3,
                width: 80.0,
                height: 80.0,
                life_max: 30_000,
                damage: 50,
                defense: 14,
                knockback_resist: 0.8,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(262)
            },
            NpcDef {
                ai_style: 3,
                width: 100.0,
                height: 100.0,
                life_max: 1250,
                damage: 30,
                defense: 14,
                knockback_resist: 0.5,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(266)
            },
            town_npc(353),
            town_npc(368),
            town_npc(369),
            NpcDef {
                ai_style: 17,
                width: 120.0,
                height: 120.0,
                life_max: 60_000,
                damage: 100,
                defense: 50,
                knockback_resist: 0.9,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(370)
            },
            NpcDef {
                ai_style: 39,
                width: 160.0,
                height: 160.0,
                life_max: 145_000,
                damage: 110,
                defense: 50,
                knockback_resist: 1.0,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(398)
            },
            NpcDef {
                ai_style: 45,
                width: 80.0,
                height: 80.0,
                life_max: 32_000,
                damage: 50,
                defense: 30,
                knockback_resist: 0.8,
                boss: true,
                no_gravity: true,
                no_tile_collide: true,
                ..base_npc(439)
            },
            town_npc(441),
            town_npc(453),
            town_npc(550),
            town_npc(588),
            town_npc(633),
        ];
        catalog.projectiles = vec![
            ProjDef {
                ai_style: 1,
                friendly: true,
                ..base_proj(1)
            },
            ProjDef {
                ai_style: 2,
                friendly: true,
                penetrate: 4,
                ..base_proj(2)
            },
            ProjDef {
                ai_style: 2,
                friendly: true,
                ..base_proj(3)
            },
            ProjDef {
                ai_style: 1,
                friendly: true,
                ..base_proj(4)
            },
            ProjDef {
                width: 4.0,
                height: 4.0,
                friendly: true,
                ..base_proj(14)
            },
            ProjDef {
                ai_style: 16,
                friendly: true,
                time_left: 180,
                tile_collide: true,
                extra_updates: 1,
                ..base_proj(30)
            },
            ProjDef {
                width: 16.0,
                height: 16.0,
                friendly: true,
                penetrate: -1,
                tile_collide: true,
                ..base_proj(132)
            },
            ProjDef {
                width: 16.0,
                height: 16.0,
                friendly: true,
                penetrate: -1,
                time_left: 300,
                ..base_proj(489)
            },
            ProjDef {
                width: 16.0,
                height: 16.0,
                friendly: true,
                penetrate: 5,
                time_left: 600,
                tile_collide: true,
                ..base_proj(502)
            },
            ProjDef {
                width: 16.0,
                height: 16.0,
                friendly: true,
                penetrate: -1,
                ..base_proj(503)
            },
            ProjDef {
                width: 4.0,
                height: 4.0,
                friendly: true,
                penetrate: -1,
                time_left: 60,
                ..base_proj(632)
            },
            ProjDef {
                width: 24.0,
                height: 24.0,
                friendly: true,
                penetrate: -1,
                tile_collide: true,
                ..base_proj(933)
            },
        ];
        catalog.buffs = vec![
            base_buff(1),
            base_buff(2),
            base_buff(3),
            base_buff(4),
            base_buff(5),
            base_buff(6),
            base_buff(7),
            base_buff(8),
            base_buff(9),
            base_buff(10),
            base_buff(11),
            base_buff(12),
            base_buff(13),
            base_buff(14),
            base_buff(15),
            base_buff(16),
            base_buff(17),
            base_buff(18),
            BuffDef {
                light_pet: true,
                ..base_buff(19)
            },
            BuffDef {
                debuff: true,
                ..base_buff(20)
            },
            BuffDef {
                debuff: true,
                ..base_buff(21)
            },
            BuffDef {
                debuff: true,
                ..base_buff(22)
            },
            BuffDef {
                debuff: true,
                ..base_buff(23)
            },
            BuffDef {
                debuff: true,
                ..base_buff(24)
            },
            BuffDef {
                debuff: true,
                ..base_buff(25)
            },
            BuffDef {
                debuff: true,
                ..base_buff(26)
            },
            BuffDef {
                debuff: true,
                ..base_buff(27)
            },
        ];
        catalog
    }
}

fn valid_id<T: TryFrom<u16>>(raw: u16) -> T {
    T::try_from(raw)
        .ok()
        .expect("starter catalog ID must be valid")
}

fn base_tile(raw: u16) -> TileDef {
    TileDef {
        id: valid_id(raw),
        solid: false,
        solid_top: false,
        frame_important: false,
        no_attach: false,
        lava_death: false,
        water_death: false,
        min_pick: 0,
        mine_resist: 0.0,
        light_rgb: [0.0; 3],
        drop_item: None,
        block_light: false,
    }
}

fn solid(raw: u16, min_pick: u16, drop_raw: Option<u16>) -> TileDef {
    TileDef {
        solid: true,
        solid_top: true,
        block_light: true,
        min_pick,
        drop_item: drop_raw.map(valid_id),
        ..base_tile(raw)
    }
}

fn base_wall(raw: u16) -> WallDef {
    WallDef {
        id: valid_id(raw),
        house: false,
        drop_item: None,
    }
}

fn base_item(raw: u16) -> ItemDef {
    ItemDef {
        id: valid_id(raw),
        max_stack: 1,
        damage: 0,
        knockback: 0.0,
        crit: 0,
        use_time: 0,
        use_animation: 0,
        use_style: UseStyle::None,
        auto_reuse: false,
        pick: 0,
        axe: 0,
        hammer: 0,
        create_tile: None,
        place_style: 0,
        create_wall: None,
        shoot: None,
        shoot_speed: 0.0,
        mana: 0,
        heal_life: 0,
        heal_mana: 0,
        buff_type: None,
        buff_time: 0,
        defense: 0,
        accessory: false,
        consumable: false,
        value: 0,
        rare: 0,
        ammo: 0,
        use_ammo: 0,
    }
}

fn stack_item(raw: u16, max_stack: u16) -> ItemDef {
    ItemDef {
        max_stack,
        ..base_item(raw)
    }
}

fn block_item(raw: u16, max_stack: u16, tile_raw: u16) -> ItemDef {
    ItemDef {
        max_stack,
        create_tile: Some(valid_id(tile_raw)),
        consumable: true,
        ..base_item(raw)
    }
}

fn potion_item(raw: u16, heal_life: i32, heal_mana: i32, value: i32) -> ItemDef {
    ItemDef {
        max_stack: 30,
        use_time: 17,
        use_animation: 17,
        use_style: UseStyle::DrinkLong,
        consumable: true,
        heal_life,
        heal_mana,
        value,
        ..base_item(raw)
    }
}

fn base_npc(raw: u16) -> NpcDef {
    NpcDef {
        id: valid_id(raw),
        ai_style: 0,
        width: 20.0,
        height: 40.0,
        life_max: 100,
        damage: 10,
        defense: 0,
        knockback_resist: 0.0,
        value: 0.0,
        boss: false,
        town_npc: false,
        friendly: false,
        no_gravity: false,
        no_tile_collide: false,
    }
}

fn town_npc(raw: u16) -> NpcDef {
    NpcDef {
        ai_style: 7,
        width: 20.0,
        height: 42.0,
        life_max: 250,
        damage: 10,
        defense: 15,
        friendly: true,
        town_npc: true,
        ..base_npc(raw)
    }
}

fn base_proj(raw: u16) -> ProjDef {
    ProjDef {
        id: valid_id(raw),
        ai_style: 0,
        width: 8.0,
        height: 8.0,
        friendly: false,
        hostile: false,
        penetrate: 0,
        time_left: 600,
        tile_collide: false,
        extra_updates: 0,
    }
}

fn base_buff(raw: u16) -> BuffDef {
    BuffDef {
        id: valid_id(raw),
        debuff: false,
        no_save: false,
        light_pet: false,
        vanity_pet: false,
    }
}

const NONE_ID: u16 = u16::MAX;
const TILE_FLAGS: u8 = 0x7F;
const WALL_FLAGS: u8 = 0x01;
const ITEM_FLAGS: u8 = 0x07;
const NPC_FLAGS: u8 = 0x1F;
const PROJ_FLAGS: u8 = 0x07;
const BUFF_FLAGS: u8 = 0x0F;

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, value: f32) {
    put_u32(out, value.to_bits());
}

fn write_opt(out: &mut Vec<u8>, id: Option<u16>) {
    put_u16(out, id.unwrap_or(NONE_ID));
}

fn read_opt<T>(
    reader: &mut Reader<'_>,
    parse: fn(u16) -> Result<T, IdError>,
) -> Result<Option<T>, CatalogError> {
    let raw = reader.u16()?;
    if raw == NONE_ID {
        Ok(None)
    } else {
        Ok(Some(parse(raw)?))
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], CatalogError> {
        let end = self
            .pos
            .checked_add(count)
            .ok_or(CatalogError::UnexpectedEof)?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or(CatalogError::UnexpectedEof)?;
        self.pos = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CatalogError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, CatalogError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, CatalogError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, CatalogError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn i8(&mut self) -> Result<i8, CatalogError> {
        Ok(self.u8()? as i8)
    }

    fn i32(&mut self) -> Result<i32, CatalogError> {
        Ok(self.u32()? as i32)
    }

    fn f32(&mut self) -> Result<f32, CatalogError> {
        Ok(f32::from_bits(self.u32()?))
    }
}

trait BinaryDef: Sized {
    const SECTION: &'static str;
    const LIMIT: usize;
    fn id_raw(&self) -> u16;
    fn encode(&self, out: &mut Vec<u8>);
    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError>;
}

impl BinaryDef for TileDef {
    const SECTION: &'static str = "tiles";
    const LIMIT: usize = TILE_COUNT;

    fn id_raw(&self) -> u16 {
        self.id.get()
    }

    fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id.get());
        let flags = u8::from(self.solid)
            | (u8::from(self.solid_top) << 1)
            | (u8::from(self.frame_important) << 2)
            | (u8::from(self.no_attach) << 3)
            | (u8::from(self.lava_death) << 4)
            | (u8::from(self.water_death) << 5)
            | (u8::from(self.block_light) << 6);
        out.push(flags);
        put_u16(out, self.min_pick);
        put_f32(out, self.mine_resist);
        for channel in self.light_rgb {
            put_f32(out, channel);
        }
        write_opt(out, self.drop_item.map(ItemId::get));
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError> {
        let raw_id = reader.u16()?;
        let flags = reader.u8()?;
        if flags & !TILE_FLAGS != 0 {
            return Err(CatalogError::InvalidFlags);
        }
        Ok(Self {
            id: TileId::new(raw_id)?,
            solid: flags & 0x01 != 0,
            solid_top: flags & 0x02 != 0,
            frame_important: flags & 0x04 != 0,
            no_attach: flags & 0x08 != 0,
            lava_death: flags & 0x10 != 0,
            water_death: flags & 0x20 != 0,
            min_pick: reader.u16()?,
            mine_resist: reader.f32()?,
            light_rgb: [reader.f32()?, reader.f32()?, reader.f32()?],
            drop_item: read_opt(reader, ItemId::new)?,
            block_light: flags & 0x40 != 0,
        })
    }
}

impl BinaryDef for WallDef {
    const SECTION: &'static str = "walls";
    const LIMIT: usize = WALL_COUNT;

    fn id_raw(&self) -> u16 {
        self.id.get()
    }

    fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id.get());
        out.push(u8::from(self.house));
        write_opt(out, self.drop_item.map(ItemId::get));
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError> {
        let raw_id = reader.u16()?;
        let flags = reader.u8()?;
        if flags & !WALL_FLAGS != 0 {
            return Err(CatalogError::InvalidFlags);
        }
        Ok(Self {
            id: WallId::new(raw_id)?,
            house: flags & 0x01 != 0,
            drop_item: read_opt(reader, ItemId::new)?,
        })
    }
}

impl BinaryDef for ItemDef {
    const SECTION: &'static str = "items";
    const LIMIT: usize = ITEM_COUNT;

    fn id_raw(&self) -> u16 {
        self.id.get()
    }

    fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id.get());
        put_u16(out, self.max_stack);
        put_i32(out, self.damage);
        put_f32(out, self.knockback);
        out.push(self.crit as u8);
        put_u16(out, self.use_time);
        put_u16(out, self.use_animation);
        out.push(self.use_style.tag());
        let flags = u8::from(self.auto_reuse)
            | (u8::from(self.accessory) << 1)
            | (u8::from(self.consumable) << 2);
        out.push(flags);
        put_u16(out, self.pick);
        put_u16(out, self.axe);
        put_u16(out, self.hammer);
        write_opt(out, self.create_tile.map(TileId::get));
        put_u16(out, self.place_style);
        write_opt(out, self.create_wall.map(WallId::get));
        write_opt(out, self.shoot.map(ProjId::get));
        put_f32(out, self.shoot_speed);
        put_u16(out, self.mana);
        put_i32(out, self.heal_life);
        put_i32(out, self.heal_mana);
        write_opt(out, self.buff_type.map(BuffId::get));
        put_u32(out, self.buff_time);
        put_i32(out, self.defense);
        put_i32(out, self.value);
        out.push(self.rare as u8);
        put_u16(out, self.ammo);
        put_u16(out, self.use_ammo);
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError> {
        let id = ItemId::new(reader.u16()?)?;
        let max_stack = reader.u16()?;
        let damage = reader.i32()?;
        let knockback = reader.f32()?;
        let crit = reader.i8()?;
        let use_time = reader.u16()?;
        let use_animation = reader.u16()?;
        let style_tag = reader.u8()?;
        let use_style =
            UseStyle::from_tag(style_tag).ok_or(CatalogError::InvalidUseStyle(style_tag))?;
        let flags = reader.u8()?;
        if flags & !ITEM_FLAGS != 0 {
            return Err(CatalogError::InvalidFlags);
        }
        let pick = reader.u16()?;
        let axe = reader.u16()?;
        let hammer = reader.u16()?;
        let create_tile = read_opt(reader, TileId::new)?;
        let place_style = reader.u16()?;
        let create_wall = read_opt(reader, WallId::new)?;
        let shoot = read_opt(reader, ProjId::new)?;
        let shoot_speed = reader.f32()?;
        let mana = reader.u16()?;
        let heal_life = reader.i32()?;
        let heal_mana = reader.i32()?;
        let buff_type = read_opt(reader, BuffId::new)?;
        let buff_time = reader.u32()?;
        let defense = reader.i32()?;
        let value = reader.i32()?;
        let rare = reader.i8()?;
        let ammo = reader.u16()?;
        let use_ammo = reader.u16()?;
        Ok(Self {
            id,
            max_stack,
            damage,
            knockback,
            crit,
            use_time,
            use_animation,
            use_style,
            auto_reuse: flags & 0x01 != 0,
            pick,
            axe,
            hammer,
            create_tile,
            place_style,
            create_wall,
            shoot,
            shoot_speed,
            mana,
            heal_life,
            heal_mana,
            buff_type,
            buff_time,
            defense,
            accessory: flags & 0x02 != 0,
            consumable: flags & 0x04 != 0,
            value,
            rare,
            ammo,
            use_ammo,
        })
    }
}

impl BinaryDef for NpcDef {
    const SECTION: &'static str = "npcs";
    const LIMIT: usize = NPC_COUNT;

    fn id_raw(&self) -> u16 {
        self.id.get()
    }

    fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id.get());
        put_u16(out, self.ai_style);
        put_f32(out, self.width);
        put_f32(out, self.height);
        put_i32(out, self.life_max);
        put_i32(out, self.damage);
        put_i32(out, self.defense);
        put_f32(out, self.knockback_resist);
        put_f32(out, self.value);
        let flags = u8::from(self.boss)
            | (u8::from(self.town_npc) << 1)
            | (u8::from(self.friendly) << 2)
            | (u8::from(self.no_gravity) << 3)
            | (u8::from(self.no_tile_collide) << 4);
        out.push(flags);
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError> {
        let raw_id = reader.u16()?;
        let ai_style = reader.u16()?;
        let width = reader.f32()?;
        let height = reader.f32()?;
        let life_max = reader.i32()?;
        let damage = reader.i32()?;
        let defense = reader.i32()?;
        let knockback_resist = reader.f32()?;
        let value = reader.f32()?;
        let flags = reader.u8()?;
        if flags & !NPC_FLAGS != 0 {
            return Err(CatalogError::InvalidFlags);
        }
        Ok(Self {
            id: NpcId::new(raw_id)?,
            ai_style,
            width,
            height,
            life_max,
            damage,
            defense,
            knockback_resist,
            value,
            boss: flags & 0x01 != 0,
            town_npc: flags & 0x02 != 0,
            friendly: flags & 0x04 != 0,
            no_gravity: flags & 0x08 != 0,
            no_tile_collide: flags & 0x10 != 0,
        })
    }
}

impl BinaryDef for ProjDef {
    const SECTION: &'static str = "projectiles";
    const LIMIT: usize = PROJECTILE_COUNT;

    fn id_raw(&self) -> u16 {
        self.id.get()
    }

    fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id.get());
        put_u16(out, self.ai_style);
        put_f32(out, self.width);
        put_f32(out, self.height);
        let flags = u8::from(self.friendly)
            | (u8::from(self.hostile) << 1)
            | (u8::from(self.tile_collide) << 2);
        out.push(flags);
        put_i32(out, self.penetrate);
        put_u32(out, self.time_left);
        out.push(self.extra_updates);
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError> {
        let raw_id = reader.u16()?;
        let ai_style = reader.u16()?;
        let width = reader.f32()?;
        let height = reader.f32()?;
        let flags = reader.u8()?;
        if flags & !PROJ_FLAGS != 0 {
            return Err(CatalogError::InvalidFlags);
        }
        Ok(Self {
            id: ProjId::new(raw_id)?,
            ai_style,
            width,
            height,
            friendly: flags & 0x01 != 0,
            hostile: flags & 0x02 != 0,
            penetrate: reader.i32()?,
            time_left: reader.u32()?,
            tile_collide: flags & 0x04 != 0,
            extra_updates: reader.u8()?,
        })
    }
}

impl BinaryDef for BuffDef {
    const SECTION: &'static str = "buffs";
    const LIMIT: usize = BUFF_COUNT;

    fn id_raw(&self) -> u16 {
        self.id.get()
    }

    fn encode(&self, out: &mut Vec<u8>) {
        put_u16(out, self.id.get());
        let flags = u8::from(self.debuff)
            | (u8::from(self.no_save) << 1)
            | (u8::from(self.light_pet) << 2)
            | (u8::from(self.vanity_pet) << 3);
        out.push(flags);
    }

    fn decode(reader: &mut Reader<'_>) -> Result<Self, CatalogError> {
        let raw_id = reader.u16()?;
        let flags = reader.u8()?;
        if flags & !BUFF_FLAGS != 0 {
            return Err(CatalogError::InvalidFlags);
        }
        Ok(Self {
            id: BuffId::new(raw_id)?,
            debuff: flags & 0x01 != 0,
            no_save: flags & 0x02 != 0,
            light_pet: flags & 0x04 != 0,
            vanity_pet: flags & 0x08 != 0,
        })
    }
}

fn encode_section<T: BinaryDef>(out: &mut Vec<u8>, defs: &[T]) {
    put_u32(out, defs.len() as u32);
    for def in defs {
        def.encode(out);
    }
}

fn decode_section<T: BinaryDef>(reader: &mut Reader<'_>) -> Result<Vec<T>, CatalogError> {
    let count = reader.u32()? as usize;
    if count > T::LIMIT {
        return Err(CatalogError::TooManyEntries {
            section: T::SECTION,
            count,
        });
    }
    let mut defs = Vec::with_capacity(count);
    let mut previous = None;
    for _ in 0..count {
        let def = T::decode(reader)?;
        let id = def.id_raw();
        if let Some(previous_id) = previous {
            if id <= previous_id {
                return Err(CatalogError::NonAscendingIds(T::SECTION));
            }
        }
        previous = Some(id);
        defs.push(def);
    }
    Ok(defs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(raw: u16) -> TileId {
        valid_id(raw)
    }

    fn wall(raw: u16) -> WallId {
        valid_id(raw)
    }

    fn item(raw: u16) -> ItemId {
        valid_id(raw)
    }

    fn npc(raw: u16) -> NpcId {
        valid_id(raw)
    }

    fn proj(raw: u16) -> ProjId {
        valid_id(raw)
    }

    fn buff(raw: u16) -> BuffId {
        valid_id(raw)
    }

    #[test]
    fn use_style_tags_round_trip() {
        for tag in 0..UseStyle::COUNT {
            assert_eq!(UseStyle::from_tag(tag).unwrap().tag(), tag);
        }
        assert!(UseStyle::from_tag(UseStyle::COUNT).is_none());
        assert_eq!(UseStyle::default(), UseStyle::None);
    }

    #[test]
    fn empty_and_missing_lookups_return_none() {
        let empty = GameCatalog::empty();
        assert_eq!(empty, GameCatalog::default());
        assert!(empty.tile(TileId::MIN).is_none());
        assert!(empty.wall(WallId::MIN).is_none());
        assert!(empty.item(ItemId::MIN).is_none());
        assert!(empty.npc(NpcId::MIN).is_none());
        assert!(empty.proj(ProjId::MIN).is_none());
        assert!(empty.buff(BuffId::MIN).is_none());

        let mut sparse = GameCatalog::empty();
        sparse.tiles.push(TileDef {
            solid: true,
            ..base_tile(753)
        });
        sparse.walls.push(base_wall(366));
        sparse.items.push(base_item(6195));
        sparse.npcs.push(base_npc(696));
        sparse.projectiles.push(base_proj(1136));
        sparse.buffs.push(base_buff(400));
        assert!(sparse.tile(TileId::MAX).unwrap().solid);
        assert!(sparse.wall(WallId::MAX).is_some());
        assert!(sparse.item(ItemId::MAX).is_some());
        assert!(sparse.npc(NpcId::MAX).is_some());
        assert!(sparse.proj(ProjId::MAX).is_some());
        assert!(sparse.buff(BuffId::MAX).is_some());
        assert!(sparse.tile(TileId::MIN).is_none());
        assert!(sparse.buff(BuffId::MIN).is_none());
    }

    #[test]
    fn starter_vanilla_has_core_entries() {
        let catalog = GameCatalog::starter_vanilla();
        let dirt = catalog.tile(tile(0)).unwrap();
        assert!(dirt.solid && dirt.solid_top && dirt.block_light);
        assert_eq!(dirt.drop_item, Some(item(2)));
        assert!(catalog.tile(tile(32)).unwrap().solid);
        assert!(catalog.tile(tile(346)).unwrap().mine_resist > 0.0);
        assert!(catalog.tile(tile(753)).is_none());
        assert!(catalog.wall(wall(1)).is_some());
        assert!(catalog.wall(wall(4)).unwrap().house);

        let torch = catalog.item(item(8)).unwrap();
        assert_eq!(torch.create_tile, Some(tile(4)));
        assert_eq!(torch.use_style, UseStyle::HoldUp);
        assert!(torch.consumable);
        assert_eq!(catalog.item(item(24)).unwrap().damage, 7);
        assert_eq!(catalog.item(item(4956)).unwrap().shoot, Some(proj(933)));
        assert!(catalog.item(item(4956)).unwrap().auto_reuse);
        assert_eq!(catalog.item(item(43)).unwrap().use_ammo, 1);

        assert_eq!(catalog.npc(npc(1)).unwrap().ai_style, 1);
        assert!(catalog.npc(npc(4)).unwrap().boss);
        assert!(catalog.npc(npc(22)).unwrap().town_npc);
        assert!(catalog.npc(npc(22)).unwrap().friendly);
        assert!(catalog.npc(npc(398)).unwrap().boss);
        assert!(catalog.proj(proj(1)).unwrap().friendly);
        assert!(catalog.proj(proj(132)).unwrap().penetrate < 0);
        assert!(catalog.proj(proj(933)).unwrap().friendly);
        assert!(!catalog.buff(buff(2)).unwrap().debuff);
        assert!(catalog.buff(buff(19)).unwrap().light_pet);
        assert!(catalog.buff(buff(20)).unwrap().debuff);
    }

    fn edge_catalog() -> GameCatalog {
        GameCatalog {
            tiles: vec![TileDef {
                id: TileId::MAX,
                solid: true,
                solid_top: true,
                frame_important: true,
                no_attach: true,
                lava_death: true,
                water_death: true,
                min_pick: 200,
                mine_resist: 7.5,
                light_rgb: [1.0, 0.5, 0.25],
                drop_item: Some(ItemId::MAX),
                block_light: true,
            }],
            walls: vec![WallDef {
                id: WallId::MAX,
                house: true,
                drop_item: Some(ItemId::MAX),
            }],
            items: vec![ItemDef {
                id: ItemId::MAX,
                max_stack: 999,
                damage: 250,
                knockback: 6.5,
                crit: -4,
                use_time: 10,
                use_animation: 11,
                use_style: UseStyle::RaiseLamp,
                auto_reuse: true,
                pick: 200,
                axe: 100,
                hammer: 100,
                create_tile: Some(TileId::MAX),
                place_style: 3,
                create_wall: Some(WallId::MAX),
                shoot: Some(ProjId::MAX),
                shoot_speed: 12.5,
                mana: 20,
                heal_life: 150,
                heal_mana: 100,
                buff_type: Some(BuffId::MAX),
                buff_time: 3600,
                defense: 8,
                accessory: true,
                consumable: true,
                value: 500_000,
                rare: 10,
                ammo: 1,
                use_ammo: 14,
            }],
            npcs: vec![NpcDef {
                id: NpcId::MAX,
                ai_style: 43,
                width: 92.0,
                height: 80.0,
                life_max: 3400,
                damage: 30,
                defense: 8,
                knockback_resist: 0.5,
                value: 2.5,
                boss: true,
                town_npc: true,
                friendly: true,
                no_gravity: true,
                no_tile_collide: true,
            }],
            projectiles: vec![ProjDef {
                id: ProjId::MAX,
                ai_style: 16,
                width: 8.0,
                height: 12.0,
                friendly: true,
                hostile: true,
                penetrate: -1,
                time_left: 600,
                tile_collide: true,
                extra_updates: 2,
            }],
            buffs: vec![BuffDef {
                id: BuffId::MAX,
                debuff: true,
                no_save: true,
                light_pet: true,
                vanity_pet: true,
            }],
        }
    }

    #[test]
    fn binary_round_trip_and_compact_size() {
        let catalog = edge_catalog();
        let bytes = catalog.to_bytes();
        assert_eq!(&bytes[..6], b"TRCAT1");
        assert_eq!(&bytes[6..10], &CUR_RELEASE.to_le_bytes());
        assert_eq!(bytes.len(), 10 + 6 * 4 + 23 + 5 + 66 + 33 + 22 + 3);
        assert_eq!(GameCatalog::from_bytes(&bytes).unwrap(), catalog);

        let starter = GameCatalog::starter_vanilla();
        let decoded = GameCatalog::from_bytes(&starter.to_bytes()).unwrap();
        assert_eq!(decoded, starter);
    }

    #[test]
    fn rejects_bad_header_and_release() {
        let bytes = GameCatalog::starter_vanilla().to_bytes();
        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert_eq!(
            GameCatalog::from_bytes(&bad_magic),
            Err(CatalogError::BadMagic)
        );
        assert_eq!(
            GameCatalog::from_bytes(b"TRCAT"),
            Err(CatalogError::BadMagic)
        );

        for release in [0i32, 328, 330] {
            let mut bad_release = bytes.clone();
            bad_release[6..10].copy_from_slice(&release.to_le_bytes());
            assert_eq!(
                GameCatalog::from_bytes(&bad_release),
                Err(CatalogError::UnsupportedRelease(UnsupportedRelease(
                    release
                )))
            );
        }
        assert_eq!(
            GameCatalog::from_bytes(&bytes[..bytes.len() - 1]),
            Err(CatalogError::UnexpectedEof)
        );
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(
            GameCatalog::from_bytes(&trailing),
            Err(CatalogError::TrailingBytes)
        );

        let mut oversized = CATALOG_MAGIC.to_vec();
        put_i32(&mut oversized, CUR_RELEASE);
        put_u32(&mut oversized, u32::MAX);
        assert_eq!(
            GameCatalog::from_bytes(&oversized),
            Err(CatalogError::TooManyEntries {
                section: "tiles",
                count: u32::MAX as usize
            })
        );
    }

    #[test]
    fn rejects_malformed_records() {
        let mut truncated = CATALOG_MAGIC.to_vec();
        put_i32(&mut truncated, CUR_RELEASE);
        assert_eq!(
            GameCatalog::from_bytes(&truncated),
            Err(CatalogError::UnexpectedEof)
        );

        let mut bad_flags = Vec::new();
        put_u16(&mut bad_flags, WALL_COUNT as u16);
        assert_eq!(
            WallDef::decode(&mut Reader::new(&bad_flags)),
            Err(CatalogError::UnexpectedEof)
        );

        let mut wall_bytes = Vec::new();
        put_u16(&mut wall_bytes, 0);
        wall_bytes.push(0x80);
        assert_eq!(
            WallDef::decode(&mut Reader::new(&wall_bytes)),
            Err(CatalogError::InvalidFlags)
        );

        let mut invalid_id = Vec::new();
        put_u16(&mut invalid_id, 999);
        invalid_id.push(0);
        assert!(matches!(
            TileDef::decode(&mut Reader::new(&invalid_id)),
            Err(CatalogError::InvalidId(_))
        ));
    }
}
