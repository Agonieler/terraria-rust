//! Vanilla-style biome detection and natural NPC/enemy spawning helpers.
//!
//! The scanner mirrors Terraria's local 170x125 tile window around a center
//! position, including evil-vs-hallow and graveyard cancellation. Spawn budget
//! calculation and NPC selection are deterministic and depend only on explicit
//! inputs and a caller-supplied [`SpawnerRng`].

use alloc::vec::Vec;
use core::ops::{BitOr, BitOrAssign};
use tr_core::{IVec2, NpcId, TileId, WallId};

use crate::tiles::{LiquidKind, WorldTiles};

// ---------------------------------------------------------------------------
// Verified Terraria v1.4.6.2 tile, wall, and NPC identifiers.
// ---------------------------------------------------------------------------

const TILE_CORRUPT_GRASS: u16 = 23;
const TILE_EBONSTONE: u16 = 25;
const TILE_SUNFLOWER: u16 = 27;
const TILE_METEORITE: u16 = 37;
const TILE_DUNGEON_BLUE: u16 = 41;
const TILE_DUNGEON_GREEN: u16 = 43;
const TILE_DUNGEON_PINK: u16 = 44;
const TILE_SAND: u16 = 53;
const TILE_MUD: u16 = 59;
const TILE_JUNGLE_GRASS: u16 = 60;
const TILE_MUSHROOM_GRASS: u16 = 70;
const TILE_TOMBSTONE: u16 = 85;
const TILE_HALLOW_GRASS: u16 = 109;
const TILE_EBON_SAND: u16 = 112;
const TILE_PEARL_SAND: u16 = 116;
const TILE_PEARLSTONE: u16 = 117;
const TILE_SNOW: u16 = 147;
const TILE_ICE: u16 = 161;
const TILE_CORRUPT_ICE: u16 = 163;
const TILE_HALLOW_ICE: u16 = 164;
const TILE_CRIMSON_GRASS: u16 = 199;
const TILE_CRIMSON_ICE: u16 = 200;
const TILE_CRIMSTONE: u16 = 203;
const TILE_LIHZAHRD_BRICK: u16 = 226;
const TILE_CRIM_SAND: u16 = 234;
const TILE_SANDSTONE: u16 = 396;
const TILE_HARDENED_SAND: u16 = 397;

const WALL_DUNGEON_BLUE: u16 = 7;
const WALL_DUNGEON_GREEN: u16 = 8;
const WALL_DUNGEON_PINK: u16 = 9;
const WALL_LIHZAHRD: u16 = 87;
const WALL_DUNGEON_FIRST_VARIANT: u16 = 94;
const WALL_DUNGEON_LAST_VARIANT: u16 = 99;

const NPC_BLUE_SLIME: u16 = 1;
const NPC_DEMON_EYE: u16 = 2;
const NPC_ZOMBIE: u16 = 3;
const NPC_EATER_OF_SOULS: u16 = 6;
const NPC_SKELETON: u16 = 21;
const NPC_ANGRY_BONES: u16 = 31;
const NPC_DARK_CASTER: u16 = 32;
const NPC_HORNET: u16 = 42;
const NPC_BUNNY: u16 = 46;
const NPC_LAVA_SLIME: u16 = 59;
const NPC_HELLBAT: u16 = 60;
const NPC_VULTURE: u16 = 61;
const NPC_DEMON: u16 = 62;
const NPC_ANTLION: u16 = 69;
const NPC_BIRD: u16 = 74;
const NPC_PIXIE: u16 = 75;
const NPC_MIMIC: u16 = 85;
const NPC_UNICORN: u16 = 86;
const NPC_GIANT_BAT: u16 = 93;
const NPC_CORRUPTOR: u16 = 94;
const NPC_CHAOS_ELEMENTAL: u16 = 120;
const NPC_WANDERING_EYE: u16 = 133;
const NPC_POSSESSED_ARMOR: u16 = 140;
const NPC_ICE_SLIME: u16 = 147;
const NPC_ICE_BAT: u16 = 150;
const NPC_JUNGLE_BAT: u16 = 151;
const NPC_JUNGLE_SLIME: u16 = 153;
const NPC_RED_DEVIL: u16 = 156;
const NPC_VAMPIRE: u16 = 158;
const NPC_FRANKENSTEIN: u16 = 162;
const NPC_SWAMP_THING: u16 = 166;
const NPC_CRIMERA: u16 = 173;
const NPC_HERPLING: u16 = 174;
const NPC_FACE_MONSTER: u16 = 181;
const NPC_REAPER: u16 = 253;
const NPC_SQUIRREL: u16 = 299;
const NPC_BLOOD_ZOMBIE: u16 = 489;
const NPC_DRIPPLER: u16 = 490;

/// Half-width of the vanilla biome scan window (`dx in -85..=84`).
pub const BIOME_WINDOW_HALF_WIDTH: i32 = 85;
/// Half-height of the vanilla biome scan window (`dy in -62..=62`).
pub const BIOME_WINDOW_HALF_HEIGHT: i32 = 62;

/// Minimum net corruption tiles required for the Corruption biome.
pub const CORRUPTION_THRESHOLD: u32 = 300;
/// Minimum net crimson tiles required for the Crimson biome.
pub const CRIMSON_THRESHOLD: u32 = 300;
/// Minimum net hallow tiles required for the Hallow biome.
pub const HALLOW_THRESHOLD: u32 = 125;
/// Minimum jungle tiles required for the Jungle biome.
pub const JUNGLE_THRESHOLD: u32 = 140;
/// Minimum snow/ice tiles required for the Snow biome.
pub const SNOW_THRESHOLD: u32 = 1500;
/// Minimum desert tiles required for the Desert biome.
pub const DESERT_THRESHOLD: u32 = 1500;
/// Minimum glowing mushroom grass tiles required for the Mushroom biome.
pub const MUSHROOM_THRESHOLD: u32 = 100;
/// Minimum meteorite tiles required for the Meteor biome.
pub const METEOR_THRESHOLD: u32 = 75;
/// Minimum dungeon tiles/walls required for the Dungeon biome.
pub const DUNGEON_THRESHOLD: u32 = 250;
/// Minimum net tombstones required for the Graveyard biome.
pub const GRAVEYARD_THRESHOLD: u32 = 7;
/// Minimum ocean water tiles near a world edge required for the Ocean zone.
pub const OCEAN_WATER_THRESHOLD: u32 = 50;
/// Minimum lihzahrd tiles/walls required for the Lihzahrd temple zone.
pub const LIHZAHRD_THRESHOLD: u32 = 100;

/// Bit set of detected biomes and major world zones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BiomeFlags(u32);

impl BiomeFlags {
    /// No biome flags.
    pub const EMPTY: Self = Self(0);
    /// Corruption (net of Hallow cancellation).
    pub const CORRUPTION: Self = Self(1 << 0);
    /// Crimson (net of Hallow cancellation).
    pub const CRIMSON: Self = Self(1 << 1);
    /// Hallow (net of evil cancellation).
    pub const HALLOW: Self = Self(1 << 2);
    /// Underground Jungle / Jungle Temple.
    pub const JUNGLE: Self = Self(1 << 3);
    /// Tundra / Snow / Ice.
    pub const SNOW: Self = Self(1 << 4);
    /// Underground or surface Desert.
    pub const DESERT: Self = Self(1 << 5);
    /// Glowing Mushroom biome.
    pub const MUSHROOM: Self = Self(1 << 6);
    /// Meteorite biome.
    pub const METEOR: Self = Self(1 << 7);
    /// Dungeon biome.
    pub const DUNGEON: Self = Self(1 << 8);
    /// Graveyard biome.
    pub const GRAVEYARD: Self = Self(1 << 9);
    /// Ocean biome near a world edge.
    pub const OCEAN: Self = Self(1 << 10);
    /// Lihzahrd temple.
    pub const LIHZAHRD: Self = Self(1 << 11);
    /// All defined flag bits.
    pub const ALL: Self = Self((1 << 12) - 1);

    /// Raw flag bits.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Construct flags from raw bits, masking unknown bits.
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Whether no flags are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every bit in `other` is present.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether any bit in `other` is present.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Set union of two flag sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOr for BiomeFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for BiomeFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Vertical world layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DepthZone {
    /// Space / sky layer above the surface.
    Space,
    /// Surface ground and lower sky transition.
    #[default]
    Surface,
    /// Shallow underground layer.
    Underground,
    /// Deep cavern layer.
    Cavern,
    /// Underworld / hell layer.
    Underworld,
}

impl DepthZone {
    /// Classify a world tile row using vanilla-style layer fractions.
    pub fn from_y(y: i32, world_height: usize) -> Self {
        if world_height == 0 {
            return Self::Surface;
        }
        let height = world_height as i64;
        let y = i64::from(y.max(0));
        if y < height / 12 {
            Self::Space
        } else if y < height * 3 / 10 {
            Self::Surface
        } else if y < height * 2 / 5 {
            Self::Underground
        } else if y < height * 4 / 5 {
            Self::Cavern
        } else {
            Self::Underworld
        }
    }
}

/// Primary broad world zone derived from detected biome flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WorldZone {
    /// Ordinary forest / surface or cave terrain.
    #[default]
    Forest,
    /// Corruption.
    Corruption,
    /// Crimson.
    Crimson,
    /// Hallow.
    Hallow,
    /// Jungle.
    Jungle,
    /// Snow / ice.
    Snow,
    /// Desert.
    Desert,
    /// Glowing mushroom.
    Mushroom,
    /// Meteorite.
    Meteor,
    /// Dungeon.
    Dungeon,
    /// Graveyard.
    Graveyard,
    /// Ocean.
    Ocean,
    /// Lihzahrd temple.
    Lihzahrd,
}

impl WorldZone {
    /// Choose the dominant zone from a flag set using vanilla-like priority.
    pub const fn from_flags(flags: BiomeFlags) -> Self {
        if flags.contains(BiomeFlags::GRAVEYARD) {
            Self::Graveyard
        } else if flags.contains(BiomeFlags::DUNGEON) {
            Self::Dungeon
        } else if flags.contains(BiomeFlags::METEOR) {
            Self::Meteor
        } else if flags.contains(BiomeFlags::LIHZAHRD) {
            Self::Lihzahrd
        } else if flags.contains(BiomeFlags::MUSHROOM) {
            Self::Mushroom
        } else if flags.contains(BiomeFlags::CORRUPTION) {
            Self::Corruption
        } else if flags.contains(BiomeFlags::CRIMSON) {
            Self::Crimson
        } else if flags.contains(BiomeFlags::HALLOW) {
            Self::Hallow
        } else if flags.contains(BiomeFlags::JUNGLE) {
            Self::Jungle
        } else if flags.contains(BiomeFlags::SNOW) {
            Self::Snow
        } else if flags.contains(BiomeFlags::DESERT) {
            Self::Desert
        } else if flags.contains(BiomeFlags::OCEAN) {
            Self::Ocean
        } else {
            Self::Forest
        }
    }
}

/// Tile counts and derived flags for one 170x125 biome scan window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BiomeCounts {
    /// Raw corruption tile count.
    pub corruption: u32,
    /// Raw crimson tile count.
    pub crimson: u32,
    /// Raw hallow tile count.
    pub hallow: u32,
    /// Corruption remaining after mutual Hallow cancellation.
    pub net_corruption: u32,
    /// Crimson remaining after mutual Hallow cancellation.
    pub net_crimson: u32,
    /// Hallow remaining after mutual evil cancellation.
    pub net_hallow: u32,
    /// Jungle tile count.
    pub jungle: u32,
    /// Snow and ice tile count.
    pub snow: u32,
    /// Desert sand, sandstone, and hardened sand tile count.
    pub desert: u32,
    /// Mushroom grass tile count.
    pub mushroom: u32,
    /// Meteorite tile count.
    pub meteor: u32,
    /// Dungeon tile and wall count.
    pub dungeon: u32,
    /// Lihzahrd brick and wall count.
    pub lihzahrd: u32,
    /// Tombstone tile count.
    pub tombstones: u32,
    /// Sunflower tile count.
    pub sunflowers: u32,
    /// Net graveyard score: `tombstones.saturating_sub(sunflowers)`.
    pub net_tombstones: u32,
    /// Water liquid cells inside the scan window.
    pub water: u32,
    /// Whether the center is in an ocean edge zone.
    pub ocean: bool,
    /// Derived biome and zone flags.
    pub flags: BiomeFlags,
    /// Primary biome zone.
    pub zone: WorldZone,
    /// Vertical layer of the scan center.
    pub depth: DepthZone,
}

impl BiomeCounts {
    /// Derived flags, convenient for callers that treat counts as a scan result.
    pub const fn flags(&self) -> BiomeFlags {
        self.flags
    }

    /// Primary world zone.
    pub const fn world_zone(&self) -> WorldZone {
        self.zone
    }

    /// Vertical layer of the center.
    pub const fn depth_zone(&self) -> DepthZone {
        self.depth
    }

    /// Whether a given biome flag was detected.
    pub const fn has(&self, flag: BiomeFlags) -> bool {
        self.flags.contains(flag)
    }
}

fn is_dungeon_wall(wall: u16) -> bool {
    matches!(
        wall,
        WALL_DUNGEON_BLUE | WALL_DUNGEON_GREEN | WALL_DUNGEON_PINK | WALL_DUNGEON_FIRST_VARIANT
            ..=WALL_DUNGEON_LAST_VARIANT
    )
}

fn is_dungeon_tile(tile: u16) -> bool {
    matches!(
        tile,
        TILE_DUNGEON_BLUE | TILE_DUNGEON_GREEN | TILE_DUNGEON_PINK
    )
}

/// Scan the vanilla `[-85..=84] x [-62..=62]` window around `center`.
///
/// Evil and hallow counts cancel each other before threshold tests, and
/// tombstones cancel against sunflowers for the graveyard score.
pub fn scan_biomes(tiles: &WorldTiles, center: IVec2) -> BiomeCounts {
    let mut counts = BiomeCounts::default();

    for dy in -BIOME_WINDOW_HALF_HEIGHT..=BIOME_WINDOW_HALF_HEIGHT {
        for dx in -BIOME_WINDOW_HALF_WIDTH..=BIOME_WINDOW_HALF_WIDTH {
            let position = IVec2::new(center.x + dx, center.y + dy);
            let Some(cell) = tiles.get(position) else {
                continue;
            };
            if cell.liquid_kind == LiquidKind::Water && cell.liquid_amount > 0 {
                counts.water = counts.water.saturating_add(1);
            }

            let tile = cell.active.map(TileId::get);
            let wall = cell.wall.map(WallId::get);

            if let Some(tile) = tile {
                // Evil and hallow tiles.
                match tile {
                    TILE_CORRUPT_GRASS | TILE_EBONSTONE | TILE_EBON_SAND | TILE_CORRUPT_ICE => {
                        counts.corruption = counts.corruption.saturating_add(1);
                    }
                    TILE_CRIMSON_GRASS | TILE_CRIMSON_ICE | TILE_CRIMSTONE | TILE_CRIM_SAND => {
                        counts.crimson = counts.crimson.saturating_add(1);
                    }
                    TILE_HALLOW_GRASS | TILE_HALLOW_ICE | TILE_PEARLSTONE | TILE_PEARL_SAND => {
                        counts.hallow = counts.hallow.saturating_add(1);
                    }
                    _ => {}
                }

                // Biome counts that overlap other categories (e.g. corrupt ice).
                match tile {
                    TILE_MUD | TILE_JUNGLE_GRASS | TILE_LIHZAHRD_BRICK => {
                        counts.jungle = counts.jungle.saturating_add(1);
                    }
                    TILE_SNOW | TILE_ICE | TILE_CORRUPT_ICE | TILE_HALLOW_ICE
                    | TILE_CRIMSON_ICE => {
                        counts.snow = counts.snow.saturating_add(1);
                    }
                    TILE_SAND | TILE_EBON_SAND | TILE_PEARL_SAND | TILE_SANDSTONE
                    | TILE_HARDENED_SAND => {
                        counts.desert = counts.desert.saturating_add(1);
                    }
                    TILE_MUSHROOM_GRASS => {
                        counts.mushroom = counts.mushroom.saturating_add(1);
                    }
                    TILE_METEORITE => {
                        counts.meteor = counts.meteor.saturating_add(1);
                    }
                    TILE_TOMBSTONE => {
                        counts.tombstones = counts.tombstones.saturating_add(1);
                    }
                    TILE_SUNFLOWER => {
                        counts.sunflowers = counts.sunflowers.saturating_add(1);
                    }
                    _ => {}
                }
            }

            if tile.is_some_and(is_dungeon_tile) || wall.is_some_and(is_dungeon_wall) {
                counts.dungeon = counts.dungeon.saturating_add(1);
            }
            if tile == Some(TILE_LIHZAHRD_BRICK) || wall == Some(WALL_LIHZAHRD) {
                counts.lihzahrd = counts.lihzahrd.saturating_add(1);
            }
        }
    }

    // Evil-vs-hallow mutual cancellation. Corruption cancels first, then
    // crimson against any hallow remaining; the total net evil is preserved.
    let (net_corruption, remaining_hallow) = if counts.corruption >= counts.hallow {
        (counts.corruption - counts.hallow, 0)
    } else {
        (0, counts.hallow - counts.corruption)
    };
    let (net_crimson, net_hallow) = if counts.crimson >= remaining_hallow {
        (counts.crimson - remaining_hallow, 0)
    } else {
        (0, remaining_hallow - counts.crimson)
    };
    counts.net_corruption = net_corruption;
    counts.net_crimson = net_crimson;
    counts.net_hallow = net_hallow;

    // Sunflowers suppress graveyard score.
    counts.net_tombstones = counts.tombstones.saturating_sub(counts.sunflowers);

    counts.depth = DepthZone::from_y(center.y, tiles.height());

    let width = tiles.width() as i32;
    let edge_band = (width / 8).clamp(16, 250);
    let near_edge = width >= 64 && (center.x < edge_band || center.x >= width - edge_band);
    counts.ocean =
        near_edge && counts.depth == DepthZone::Surface && counts.water >= OCEAN_WATER_THRESHOLD;

    let mut flags = BiomeFlags::EMPTY;
    if counts.net_corruption >= CORRUPTION_THRESHOLD {
        flags |= BiomeFlags::CORRUPTION;
    }
    if counts.net_crimson >= CRIMSON_THRESHOLD {
        flags |= BiomeFlags::CRIMSON;
    }
    if counts.net_hallow >= HALLOW_THRESHOLD {
        flags |= BiomeFlags::HALLOW;
    }
    if counts.jungle >= JUNGLE_THRESHOLD {
        flags |= BiomeFlags::JUNGLE;
    }
    if counts.snow >= SNOW_THRESHOLD {
        flags |= BiomeFlags::SNOW;
    }
    if counts.desert >= DESERT_THRESHOLD {
        flags |= BiomeFlags::DESERT;
    }
    if counts.mushroom >= MUSHROOM_THRESHOLD {
        flags |= BiomeFlags::MUSHROOM;
    }
    if counts.meteor >= METEOR_THRESHOLD {
        flags |= BiomeFlags::METEOR;
    }
    if counts.dungeon >= DUNGEON_THRESHOLD {
        flags |= BiomeFlags::DUNGEON;
    }
    if counts.net_tombstones >= GRAVEYARD_THRESHOLD {
        flags |= BiomeFlags::GRAVEYARD;
    }
    if counts.ocean {
        flags |= BiomeFlags::OCEAN;
    }
    if counts.lihzahrd >= LIHZAHRD_THRESHOLD {
        flags |= BiomeFlags::LIHZAHRD;
    }
    counts.flags = flags;
    counts.zone = WorldZone::from_flags(flags);
    counts
}

// ---------------------------------------------------------------------------
// Spawn budget.
// ---------------------------------------------------------------------------

/// Vanilla baseline spawn attempt interval in ticks.
pub const BASE_SPAWN_INTERVAL_TICKS: f32 = 600.0;
/// Water Candle interval multiplier (faster spawning).
pub const WATER_CANDLE_INTERVAL_MULTIPLIER: f32 = 0.75;
/// Peace Candle interval multiplier (slower spawning).
pub const PEACE_CANDLE_INTERVAL_MULTIPLIER: f32 = 1.3;
/// Battle Potion interval multiplier (faster spawning).
pub const BATTLE_POTION_INTERVAL_MULTIPLIER: f32 = 0.5;
/// Calming Potion interval multiplier (slower spawning).
pub const CALMING_POTION_INTERVAL_MULTIPLIER: f32 = 1.5;
/// Number of nearby town NPCs that suppresses hostile spawning.
pub const TOWN_NPC_SUPPRESSION_THRESHOLD: u32 = 3;

/// Inputs that modify the natural spawn budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpawnModifiers {
    /// Whether a nearby Water Candle is lit.
    pub water_candle: bool,
    /// Whether a nearby Peace Candle is lit.
    pub peace_candle: bool,
    /// Whether the local player has Battle Potion active.
    pub battle_potion: bool,
    /// Whether the local player has Calming Potion active.
    pub calming_potion: bool,
    /// Number of nearby town NPCs.
    pub town_npcs: u32,
    /// Whether it is night.
    pub night: bool,
    /// Whether a Blood Moon is active.
    pub blood_moon: bool,
    /// Whether a Solar Eclipse is active.
    pub eclipse: bool,
    /// Whether an invasion event is active.
    pub invasion: bool,
}

impl SpawnModifiers {
    /// Whether any event exempts the world from town NPC suppression.
    pub const fn has_event(&self) -> bool {
        self.blood_moon || self.eclipse || self.invasion
    }
}

/// Computed hostile/critter spawning rates and active spawn limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnBudget {
    /// Maximum simultaneous natural spawns allowed.
    pub max_spawns: u32,
    /// Spawn rate multiplier relative to the baseline surface day rate.
    pub spawn_rate: f32,
    /// Average ticks between natural spawn attempts.
    pub spawn_interval_ticks: f32,
    /// Whether hostile enemies may spawn.
    pub hostile_spawns: bool,
    /// Whether only harmless critters may spawn.
    pub critter_only: bool,
    /// Whether town NPC suppression is active.
    pub town_suppressed: bool,
}

fn base_depth_interval(depth: DepthZone) -> f32 {
    match depth {
        DepthZone::Space => 720.0,
        DepthZone::Surface => 600.0,
        DepthZone::Underground => 540.0,
        DepthZone::Cavern => 480.0,
        DepthZone::Underworld => 420.0,
    }
}

fn base_depth_max_spawns(depth: DepthZone) -> u32 {
    match depth {
        DepthZone::Space => 3,
        DepthZone::Surface => 5,
        DepthZone::Underground => 6,
        DepthZone::Cavern => 8,
        DepthZone::Underworld => 10,
    }
}

/// Compute the spawn budget for a depth layer and modifier set.
pub fn compute_spawn_budget(depth: DepthZone, modifiers: &SpawnModifiers) -> SpawnBudget {
    let mut interval = base_depth_interval(depth);
    let mut max_spawns = base_depth_max_spawns(depth);

    if modifiers.night {
        interval *= 0.85;
        max_spawns = max_spawns.saturating_add(1);
    }

    if modifiers.blood_moon || modifiers.eclipse {
        interval *= 0.5;
        max_spawns = max_spawns.max(11);
    } else if modifiers.invasion {
        interval *= 0.6;
        max_spawns = max_spawns.max(10);
    }

    if modifiers.water_candle {
        interval *= WATER_CANDLE_INTERVAL_MULTIPLIER;
        max_spawns = max_spawns.saturating_add(1);
    }
    if modifiers.battle_potion {
        interval *= BATTLE_POTION_INTERVAL_MULTIPLIER;
        max_spawns = max_spawns.saturating_add(1);
    }
    if modifiers.peace_candle {
        interval *= PEACE_CANDLE_INTERVAL_MULTIPLIER;
        max_spawns = max_spawns.saturating_sub(1).max(1);
    }
    if modifiers.calming_potion {
        interval *= CALMING_POTION_INTERVAL_MULTIPLIER;
        max_spawns = max_spawns.saturating_sub(1).max(1);
    }

    let event_active = modifiers.has_event();
    let town_suppressed = modifiers.town_npcs >= TOWN_NPC_SUPPRESSION_THRESHOLD && !event_active;
    if town_suppressed {
        max_spawns = max_spawns.min(1);
    }

    interval = interval.max(20.0);
    let spawn_rate = BASE_SPAWN_INTERVAL_TICKS / interval;
    SpawnBudget {
        max_spawns,
        spawn_rate,
        spawn_interval_ticks: interval,
        hostile_spawns: !town_suppressed,
        critter_only: town_suppressed,
        town_suppressed,
    }
}

// ---------------------------------------------------------------------------
// Deterministic RNG.
// ---------------------------------------------------------------------------

/// Deterministic splitmix64-seeded xorshift64* generator for spawning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnerRng {
    state: u64,
}

impl SpawnerRng {
    /// Seed and mix the generator state with splitmix64.
    pub const fn new(seed: u64) -> Self {
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let state = if z == 0 { 0x9E37_79B9_7F4A_7C15 } else { z };
        Self { state }
    }

    /// Next 64-bit pseudorandom value (xorshift64*).
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Next 32-bit pseudorandom value.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Random boolean.
    pub fn next_bool(&mut self) -> bool {
        self.next_u64() & 1 != 0
    }

    /// Uniform integer in `0..bound`; returns zero for an empty bound.
    pub fn range_u32(&mut self, bound: u32) -> u32 {
        if bound <= 1 {
            return 0;
        }
        (self.next_u64() % u64::from(bound)) as u32
    }

    /// Uniform inclusive integer in `min..=max`.
    pub fn range_i32(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        let span = (i64::from(max) - i64::from(min) + 1) as u64;
        let offset = self.next_u64() % span;
        min + offset as i32
    }

    /// True with probability `numerator / denominator`.
    pub fn chance(&mut self, numerator: u32, denominator: u32) -> bool {
        if numerator == 0 || denominator == 0 {
            return false;
        }
        if numerator >= denominator {
            return true;
        }
        self.range_u32(denominator) < numerator
    }
}

// ---------------------------------------------------------------------------
// Safe off-screen spawn tile finder.
// ---------------------------------------------------------------------------

fn spawn_band(tiles: &WorldTiles) -> (i32, i32, i32) {
    let width = i32::try_from(tiles.width()).unwrap_or(i32::MAX);
    let height = i32::try_from(tiles.height()).unwrap_or(i32::MAX);
    let max_dx = 60.min((width / 2 - 2).max(4));
    let min_dx = 36.min((max_dx / 2).max(1));
    let max_dy = 32.min((height / 3).max(2));
    (min_dx.min(max_dx), max_dx, max_dy)
}

fn valid_spawn_pocket(tiles: &WorldTiles, position: IVec2) -> bool {
    // 2 wide by 3 high air pocket with solid floor directly below.
    for dy in -2..=0 {
        for dx in 0..=1 {
            let Some(cell) = tiles.get(IVec2::new(position.x + dx, position.y + dy)) else {
                return false;
            };
            if cell.active.is_some() || cell.liquid_kind != LiquidKind::None {
                return false;
            }
        }
    }
    for dx in 0..=1 {
        let Some(floor) = tiles.get(IVec2::new(position.x + dx, position.y + 1)) else {
            return false;
        };
        if floor.active.is_none() {
            return false;
        }
    }
    true
}

/// Find a deterministic off-screen spawn floor tile around `center`.
///
/// The returned coordinate is the lower-left air tile of a 2x3 air pocket
/// standing on a solid floor. The search band is `|dx| in 36..=60` and
/// `dy in -32..=32`, scaled down for small worlds. Random probing is followed
/// by an exhaustive deterministic fallback so an existing pocket is found.
pub fn find_spawn_tile(tiles: &WorldTiles, center: IVec2, rng: &mut SpawnerRng) -> Option<IVec2> {
    if tiles.width() < 2 || tiles.height() < 4 {
        return None;
    }
    let (min_dx, max_dx, max_dy) = spawn_band(tiles);

    for _ in 0..512 {
        let distance = rng.range_i32(min_dx, max_dx);
        let dx = if rng.next_bool() { distance } else { -distance };
        let dy = rng.range_i32(-max_dy, max_dy);
        let candidate = IVec2::new(center.x + dx, center.y + dy);
        if valid_spawn_pocket(tiles, candidate) {
            return Some(candidate);
        }
    }

    // Exhaustive fallback for dense or mostly-solid worlds.
    for distance in min_dx..=max_dx {
        for dx in [-distance, distance] {
            for dy in -max_dy..=max_dy {
                let candidate = IVec2::new(center.x + dx, center.y + dy);
                if valid_spawn_pocket(tiles, candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Biome-aware NPC selection.
// ---------------------------------------------------------------------------

/// One weighted candidate in a natural spawn pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnCandidate {
    /// Verified NPC identifier.
    pub npc_id: NpcId,
    /// Selection weight in the active pool.
    pub weight: u32,
    /// Whether the NPC is a harmless critter.
    pub is_critter: bool,
}

/// Day/night time selector for natural spawns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpawnTime {
    /// Daytime.
    #[default]
    Day,
    /// Nighttime.
    Night,
}

/// Active world event overriding normal biome spawning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpawnEvent {
    /// No event.
    #[default]
    None,
    /// Blood Moon (overrides town NPC suppression).
    BloodMoon,
    /// Solar Eclipse (overrides town NPC suppression).
    Eclipse,
    /// Invasion (overrides town NPC suppression).
    Invasion,
}

/// Complete input for a biome-aware natural spawn selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpawnConditions {
    /// Biome flags from [`scan_biomes`].
    pub flags: BiomeFlags,
    /// Vertical depth layer.
    pub depth: DepthZone,
    /// Day or night.
    pub time: SpawnTime,
    /// Whether the world is in Hardmode.
    pub hardmode: bool,
    /// Active world event.
    pub event: SpawnEvent,
    /// Town NPC suppression forces critters only.
    pub critters_only: bool,
}

impl SpawnConditions {
    /// Build conditions from a biome scan; time is day and Hardmode is off.
    pub fn from_biome_counts(counts: &BiomeCounts) -> Self {
        Self {
            flags: counts.flags,
            depth: counts.depth,
            ..Self::default()
        }
    }
}

type PoolEntry = (u16, u32, bool);

const CRITTER_POOL: &[PoolEntry] = &[
    (NPC_BUNNY, 4, true),
    (NPC_BIRD, 4, true),
    (NPC_SQUIRREL, 3, true),
];

const BLOOD_MOON_POOL: &[PoolEntry] = &[
    (NPC_BLOOD_ZOMBIE, 5, false),
    (NPC_DRIPPLER, 5, false),
    (NPC_ZOMBIE, 3, false),
    (NPC_DEMON_EYE, 2, false),
];

const ECLIPSE_POOL: &[PoolEntry] = &[
    (NPC_FRANKENSTEIN, 5, false),
    (NPC_SWAMP_THING, 4, false),
    (NPC_VAMPIRE, 4, false),
    (NPC_REAPER, 3, false),
    (NPC_CHAOS_ELEMENTAL, 2, false),
];

const INVASION_POOL: &[PoolEntry] = &[
    (NPC_ZOMBIE, 4, false),
    (NPC_DEMON_EYE, 3, false),
    (NPC_SKELETON, 3, false),
    (NPC_POSSESSED_ARMOR, 2, false),
];

const DUNGEON_PRE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_SKELETON, 4, false),
    (NPC_ANGRY_BONES, 4, false),
    (NPC_DARK_CASTER, 3, false),
];

const DUNGEON_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_SKELETON, 3, false),
    (NPC_ANGRY_BONES, 3, false),
    (NPC_DARK_CASTER, 3, false),
    (NPC_POSSESSED_ARMOR, 2, false),
];

const UNDERWORLD_PRE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_LAVA_SLIME, 4, false),
    (NPC_HELLBAT, 4, false),
    (NPC_DEMON, 3, false),
];

const UNDERWORLD_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_LAVA_SLIME, 4, false),
    (NPC_HELLBAT, 4, false),
    (NPC_DEMON, 3, false),
    (NPC_RED_DEVIL, 4, false),
];

const CORRUPTION_PRE_HARDMODE_POOL: &[PoolEntry] =
    &[(NPC_EATER_OF_SOULS, 5, false), (NPC_BLUE_SLIME, 1, false)];

const CORRUPTION_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_CORRUPTOR, 4, false),
    (NPC_EATER_OF_SOULS, 3, false),
    (NPC_DEMON_EYE, 1, false),
];

const CRIMSON_PRE_HARDMODE_POOL: &[PoolEntry] =
    &[(NPC_CRIMERA, 5, false), (NPC_FACE_MONSTER, 2, false)];

const CRIMSON_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_HERPLING, 4, false),
    (NPC_CRIMERA, 4, false),
    (NPC_FACE_MONSTER, 3, false),
];

const HALLOW_POOL: &[PoolEntry] = &[(NPC_PIXIE, 4, false), (NPC_UNICORN, 4, false)];
const HALLOW_CAVE_POOL: &[PoolEntry] = &[(NPC_CHAOS_ELEMENTAL, 3, false)];

const JUNGLE_PRE_HARDMODE_POOL: &[PoolEntry] =
    &[(NPC_JUNGLE_SLIME, 4, false), (NPC_HORNET, 4, false)];

const JUNGLE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_JUNGLE_SLIME, 3, false),
    (NPC_HORNET, 3, false),
    (NPC_JUNGLE_BAT, 3, false),
];

const SNOW_PRE_HARDMODE_POOL: &[PoolEntry] = &[(NPC_ICE_SLIME, 4, false), (NPC_ICE_BAT, 3, false)];

const SNOW_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_ICE_SLIME, 3, false),
    (NPC_ICE_BAT, 3, false),
    (NPC_GIANT_BAT, 2, false),
];

const DESERT_POOL: &[PoolEntry] = &[(NPC_ANTLION, 4, false), (NPC_VULTURE, 3, false)];

const MUSHROOM_PRE_HARDMODE_POOL: &[PoolEntry] =
    &[(NPC_BLUE_SLIME, 3, false), (NPC_GIANT_BAT, 3, false)];

const MUSHROOM_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_GIANT_BAT, 4, false),
    (NPC_POSSESSED_ARMOR, 3, false),
    (NPC_BLUE_SLIME, 2, false),
];

const METEOR_POOL: &[PoolEntry] = &[(NPC_DEMON_EYE, 4, false), (NPC_BLUE_SLIME, 2, false)];
const OCEAN_POOL: &[PoolEntry] = &[(NPC_BLUE_SLIME, 4, false), (NPC_VULTURE, 2, false)];

const GRAVEYARD_PRE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_ZOMBIE, 4, false),
    (NPC_DEMON_EYE, 3, false),
    (NPC_SKELETON, 2, false),
];

const GRAVEYARD_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_POSSESSED_ARMOR, 4, false),
    (NPC_WANDERING_EYE, 3, false),
    (NPC_ZOMBIE, 2, false),
];

const CAVE_PRE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_BLUE_SLIME, 4, false),
    (NPC_SKELETON, 3, false),
    (NPC_GIANT_BAT, 3, false),
];

const CAVE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_POSSESSED_ARMOR, 4, false),
    (NPC_GIANT_BAT, 3, false),
    (NPC_SKELETON, 2, false),
    (NPC_BLUE_SLIME, 2, false),
    (NPC_MIMIC, 1, false),
];

const SURFACE_DAY_PRE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_BLUE_SLIME, 5, false),
    (NPC_BUNNY, 1, true),
    (NPC_BIRD, 1, true),
    (NPC_SQUIRREL, 1, true),
];

const SURFACE_NIGHT_PRE_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_ZOMBIE, 4, false),
    (NPC_DEMON_EYE, 4, false),
    (NPC_BLUE_SLIME, 2, false),
];

const SURFACE_DAY_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_POSSESSED_ARMOR, 3, false),
    (NPC_WANDERING_EYE, 2, false),
    (NPC_BLUE_SLIME, 3, false),
    (NPC_BUNNY, 1, true),
    (NPC_BIRD, 1, true),
    (NPC_SQUIRREL, 1, true),
];

const SURFACE_NIGHT_HARDMODE_POOL: &[PoolEntry] = &[
    (NPC_WANDERING_EYE, 4, false),
    (NPC_ZOMBIE, 3, false),
    (NPC_POSSESSED_ARMOR, 3, false),
    (NPC_DEMON_EYE, 2, false),
    (NPC_GIANT_BAT, 2, false),
];

fn extend_pool(pool: &mut Vec<PoolEntry>, entries: &[PoolEntry]) {
    pool.extend_from_slice(entries);
}

fn surface_pool(conditions: &SpawnConditions) -> &'static [PoolEntry] {
    match (conditions.hardmode, conditions.time) {
        (false, SpawnTime::Day) => SURFACE_DAY_PRE_HARDMODE_POOL,
        (false, SpawnTime::Night) => SURFACE_NIGHT_PRE_HARDMODE_POOL,
        (true, SpawnTime::Day) => SURFACE_DAY_HARDMODE_POOL,
        (true, SpawnTime::Night) => SURFACE_NIGHT_HARDMODE_POOL,
    }
}

fn build_spawn_pool(conditions: &SpawnConditions) -> Vec<PoolEntry> {
    let mut pool = Vec::new();
    let flags = conditions.flags;
    let deep = matches!(conditions.depth, DepthZone::Underground | DepthZone::Cavern);

    // Events override normal biome and town suppression behavior.
    match conditions.event {
        SpawnEvent::BloodMoon => {
            extend_pool(&mut pool, BLOOD_MOON_POOL);
            if conditions.hardmode {
                extend_pool(
                    &mut pool,
                    &[
                        (NPC_WANDERING_EYE, 2, false),
                        (NPC_POSSESSED_ARMOR, 2, false),
                    ],
                );
            }
            return pool;
        }
        SpawnEvent::Eclipse => {
            extend_pool(&mut pool, ECLIPSE_POOL);
            return pool;
        }
        SpawnEvent::Invasion => {
            extend_pool(&mut pool, INVASION_POOL);
            return pool;
        }
        SpawnEvent::None => {}
    }

    if conditions.critters_only {
        extend_pool(&mut pool, CRITTER_POOL);
        return pool;
    }

    if flags.contains(BiomeFlags::DUNGEON) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                DUNGEON_HARDMODE_POOL
            } else {
                DUNGEON_PRE_HARDMODE_POOL
            },
        );
    } else if conditions.depth == DepthZone::Underworld {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                UNDERWORLD_HARDMODE_POOL
            } else {
                UNDERWORLD_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::GRAVEYARD) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                GRAVEYARD_HARDMODE_POOL
            } else {
                GRAVEYARD_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::CORRUPTION) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                CORRUPTION_HARDMODE_POOL
            } else {
                CORRUPTION_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::CRIMSON) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                CRIMSON_HARDMODE_POOL
            } else {
                CRIMSON_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::HALLOW) && conditions.hardmode {
        extend_pool(&mut pool, HALLOW_POOL);
        if deep {
            extend_pool(&mut pool, HALLOW_CAVE_POOL);
        }
    } else if flags.contains(BiomeFlags::JUNGLE) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                JUNGLE_HARDMODE_POOL
            } else {
                JUNGLE_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::SNOW) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                SNOW_HARDMODE_POOL
            } else {
                SNOW_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::DESERT) {
        extend_pool(&mut pool, DESERT_POOL);
    } else if flags.contains(BiomeFlags::MUSHROOM) {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                MUSHROOM_HARDMODE_POOL
            } else {
                MUSHROOM_PRE_HARDMODE_POOL
            },
        );
    } else if flags.contains(BiomeFlags::METEOR) {
        extend_pool(&mut pool, METEOR_POOL);
    } else if flags.contains(BiomeFlags::OCEAN) {
        extend_pool(&mut pool, OCEAN_POOL);
    } else if deep {
        extend_pool(
            &mut pool,
            if conditions.hardmode {
                CAVE_HARDMODE_POOL
            } else {
                CAVE_PRE_HARDMODE_POOL
            },
        );
    } else {
        extend_pool(&mut pool, surface_pool(conditions));
    }

    if pool.is_empty() {
        extend_pool(&mut pool, surface_pool(conditions));
    }
    pool
}

/// Select a weighted biome-appropriate natural spawn from the active pool.
///
/// Selection is deterministic for a given condition set and RNG state.
pub fn select_spawn_npc(
    conditions: &SpawnConditions,
    rng: &mut SpawnerRng,
) -> Option<SpawnCandidate> {
    let pool = build_spawn_pool(conditions);
    let total: u32 = pool.iter().map(|entry| entry.1).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.range_u32(total);
    let mut chosen = pool.first().copied()?;
    for &entry in &pool {
        if roll < entry.1 {
            chosen = entry;
            break;
        }
        roll -= entry.1;
    }
    let npc_id = NpcId::new(chosen.0).ok()?;
    Some(SpawnCandidate {
        npc_id,
        weight: chosen.1,
        is_critter: chosen.2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{TileId, WallId};

    const TILE_STONE: u16 = 1;

    fn test_world() -> WorldTiles {
        WorldTiles::new(170, 125)
    }

    fn window_center() -> IVec2 {
        IVec2::new(85, 62)
    }

    fn place_tile(world: &mut WorldTiles, position: IVec2, raw_id: u16) {
        let tile = TileId::new(raw_id).expect("valid tile ID");
        assert!(world.set_tile(position, tile));
    }

    fn fill_tiles(world: &mut WorldTiles, count: u32, raw_id: u16) {
        let width = world.width() as u32;
        for i in 0..count {
            let x = (i % width) as i32;
            let y = (i / width) as i32;
            place_tile(world, IVec2::new(x, y), raw_id);
        }
    }

    #[test]
    fn evil_and_hallow_cancel_before_thresholds() {
        // 300 corruption + 125 hallow: net corruption 175, net hallow 0.
        let mut world = test_world();
        fill_tiles(&mut world, 300, TILE_CORRUPT_GRASS);
        fill_tiles_offset(&mut world, 300, 125, TILE_HALLOW_GRASS);
        let counts = scan_biomes(&world, window_center());
        assert_eq!(counts.corruption, 300);
        assert_eq!(counts.hallow, 125);
        assert_eq!(counts.net_corruption, 175);
        assert_eq!(counts.net_hallow, 0);
        assert!(!counts.flags.contains(BiomeFlags::CORRUPTION));
        assert!(!counts.flags.contains(BiomeFlags::HALLOW));

        // 425 corruption + 125 hallow leaves net 300 corruption.
        let mut world2 = test_world();
        fill_tiles(&mut world2, 425, TILE_EBONSTONE);
        fill_tiles_offset(&mut world2, 425, 125, TILE_HALLOW_GRASS);
        let counts2 = scan_biomes(&world2, window_center());
        assert_eq!(counts2.net_corruption, 300);
        assert_eq!(counts2.net_hallow, 0);
        assert!(counts2.flags.contains(BiomeFlags::CORRUPTION));
        assert!(!counts2.flags.contains(BiomeFlags::HALLOW));

        // Hallow beyond crimson: 200 crimson canceled by 325 hallow => 125 net.
        let mut world3 = test_world();
        fill_tiles(&mut world3, 200, TILE_CRIMSON_GRASS);
        fill_tiles_offset(&mut world3, 200, 325, TILE_PEARLSTONE);
        let counts3 = scan_biomes(&world3, window_center());
        assert_eq!(counts3.net_crimson, 0);
        assert_eq!(counts3.net_hallow, 125);
        assert!(counts3.flags.contains(BiomeFlags::HALLOW));
        assert!(!counts3.flags.contains(BiomeFlags::CRIMSON));
    }

    fn fill_tiles_offset(world: &mut WorldTiles, start: u32, count: u32, raw_id: u16) {
        let width = world.width() as u32;
        for i in start..start + count {
            let x = (i % width) as i32;
            let y = (i / width) as i32;
            place_tile(world, IVec2::new(x, y), raw_id);
        }
    }

    #[test]
    fn sunflowers_cancel_tombstones_for_graveyard() {
        let mut world = test_world();
        fill_tiles(&mut world, 10, TILE_TOMBSTONE);
        fill_tiles_offset(&mut world, 10, 4, TILE_SUNFLOWER);
        let counts = scan_biomes(&world, window_center());
        assert_eq!(counts.tombstones, 10);
        assert_eq!(counts.sunflowers, 4);
        assert_eq!(counts.net_tombstones, 6);
        assert!(!counts.flags.contains(BiomeFlags::GRAVEYARD));

        let mut world2 = test_world();
        fill_tiles(&mut world2, 10, TILE_TOMBSTONE);
        fill_tiles_offset(&mut world2, 10, 3, TILE_SUNFLOWER);
        let counts2 = scan_biomes(&world2, window_center());
        assert_eq!(counts2.net_tombstones, 7);
        assert!(counts2.flags.contains(BiomeFlags::GRAVEYARD));
        assert_eq!(counts2.zone, WorldZone::Graveyard);
    }

    fn check_threshold(tile: u16, threshold: u32, flag: BiomeFlags) {
        let mut below = test_world();
        fill_tiles(&mut below, threshold - 1, tile);
        let below_counts = scan_biomes(&below, window_center());
        assert!(
            !below_counts.flags.contains(flag),
            "flag {flag:?} triggered below threshold {threshold}"
        );

        let mut at = test_world();
        fill_tiles(&mut at, threshold, tile);
        let at_counts = scan_biomes(&at, window_center());
        assert!(
            at_counts.flags.contains(flag),
            "flag {flag:?} missing at threshold {threshold}"
        );
    }

    #[test]
    fn biome_thresholds_match_vanilla_values() {
        check_threshold(TILE_CORRUPT_GRASS, 300, BiomeFlags::CORRUPTION);
        check_threshold(TILE_CRIMSTONE, 300, BiomeFlags::CRIMSON);
        check_threshold(TILE_HALLOW_GRASS, 125, BiomeFlags::HALLOW);
        check_threshold(TILE_JUNGLE_GRASS, 140, BiomeFlags::JUNGLE);
        check_threshold(TILE_MUSHROOM_GRASS, 100, BiomeFlags::MUSHROOM);
        check_threshold(TILE_METEORITE, 75, BiomeFlags::METEOR);
        // Large thresholds fit in the 170x125 window (21,250 cells).
        check_threshold(TILE_SNOW, 1500, BiomeFlags::SNOW);
        check_threshold(TILE_SAND, 1500, BiomeFlags::DESERT);
        check_threshold(TILE_TOMBSTONE, 7, BiomeFlags::GRAVEYARD);
    }

    #[test]
    fn dungeon_tiles_and_walls_count_toward_dungeon() {
        let mut world = test_world();
        fill_tiles(&mut world, 150, TILE_DUNGEON_BLUE);
        let wall = WallId::new(WALL_DUNGEON_BLUE).expect("valid wall ID");
        for i in 150..250 {
            let x = i % 170;
            let y = i / 170;
            assert!(world.set_wall(IVec2::new(x, y), Some(wall)));
        }
        let counts = scan_biomes(&world, window_center());
        assert_eq!(counts.dungeon, 250);
        assert!(counts.flags.contains(BiomeFlags::DUNGEON));
        assert_eq!(counts.zone, WorldZone::Dungeon);

        // Variable dungeon walls 94..=99 are recognized too.
        let mut variant = test_world();
        let wall_variant = WallId::new(97).expect("valid wall ID");
        for i in 0..250 {
            let x = i % 170;
            let y = i / 170;
            assert!(variant.set_wall(IVec2::new(x, y), Some(wall_variant)));
        }
        assert!(
            scan_biomes(&variant, window_center())
                .flags
                .contains(BiomeFlags::DUNGEON)
        );
    }

    #[test]
    fn depth_zones_and_ocean_detection() {
        assert_eq!(DepthZone::from_y(50, 1200), DepthZone::Space);
        assert_eq!(DepthZone::from_y(200, 1200), DepthZone::Surface);
        assert_eq!(DepthZone::from_y(400, 1200), DepthZone::Underground);
        assert_eq!(DepthZone::from_y(700, 1200), DepthZone::Cavern);
        assert_eq!(DepthZone::from_y(1000, 1200), DepthZone::Underworld);

        let mut ocean_world = WorldTiles::new(400, 200);
        let center = IVec2::new(15, 30);
        for i in 0..OCEAN_WATER_THRESHOLD {
            let pos = IVec2::new(5 + (i % 20) as i32, 25 + (i / 20) as i32);
            assert!(ocean_world.set_liquid(pos, LiquidKind::Water, 255));
        }
        let counts = scan_biomes(&ocean_world, center);
        assert_eq!(counts.depth, DepthZone::Surface);
        assert!(counts.ocean);
        assert!(counts.flags.contains(BiomeFlags::OCEAN));
        assert_eq!(counts.zone, WorldZone::Ocean);
    }

    #[test]
    fn town_npcs_suppress_hostiles_unless_event_active() {
        let base = SpawnModifiers {
            town_npcs: 2,
            ..SpawnModifiers::default()
        };
        let normal = compute_spawn_budget(DepthZone::Surface, &base);
        assert!(normal.hostile_spawns);
        assert!(!normal.critter_only);
        assert!(!normal.town_suppressed);

        let town = SpawnModifiers {
            town_npcs: 3,
            ..SpawnModifiers::default()
        };
        let suppressed = compute_spawn_budget(DepthZone::Surface, &town);
        assert!(!suppressed.hostile_spawns);
        assert!(suppressed.critter_only);
        assert!(suppressed.town_suppressed);

        for event_modifiers in [
            SpawnModifiers {
                blood_moon: true,
                ..town
            },
            SpawnModifiers {
                eclipse: true,
                ..town
            },
            SpawnModifiers {
                invasion: true,
                ..town
            },
        ] {
            let event_budget = compute_spawn_budget(DepthZone::Surface, &event_modifiers);
            assert!(event_budget.hostile_spawns);
            assert!(!event_budget.critter_only);
            assert!(!event_budget.town_suppressed);
        }
    }

    #[test]
    fn water_candle_and_battle_potion_multiply_spawn_rate() {
        let base = compute_spawn_budget(DepthZone::Surface, &SpawnModifiers::default());
        assert!((base.spawn_rate - 1.0).abs() < 1e-6);
        assert!((base.spawn_interval_ticks - BASE_SPAWN_INTERVAL_TICKS).abs() < 1e-3);
        assert_eq!(base.max_spawns, 5);

        let water_mods = SpawnModifiers {
            water_candle: true,
            ..SpawnModifiers::default()
        };
        let water = compute_spawn_budget(DepthZone::Surface, &water_mods);
        assert!(water.spawn_rate > base.spawn_rate);
        assert!(
            (water.spawn_rate / base.spawn_rate - 1.0 / WATER_CANDLE_INTERVAL_MULTIPLIER).abs()
                < 1e-4
        );
        assert_eq!(water.max_spawns, base.max_spawns + 1);

        let battle_mods = SpawnModifiers {
            battle_potion: true,
            ..SpawnModifiers::default()
        };
        let battle = compute_spawn_budget(DepthZone::Surface, &battle_mods);
        assert!(
            (battle.spawn_rate / base.spawn_rate - 1.0 / BATTLE_POTION_INTERVAL_MULTIPLIER).abs()
                < 1e-4
        );
        assert_eq!(battle.max_spawns, base.max_spawns + 1);

        let combined_mods = SpawnModifiers {
            water_candle: true,
            battle_potion: true,
            ..SpawnModifiers::default()
        };
        let combined = compute_spawn_budget(DepthZone::Surface, &combined_mods);
        let expected = 1.0 / (WATER_CANDLE_INTERVAL_MULTIPLIER * BATTLE_POTION_INTERVAL_MULTIPLIER);
        assert!((combined.spawn_rate / base.spawn_rate - expected).abs() < 1e-4);
        assert!(combined.spawn_rate > battle.spawn_rate);

        let peace = compute_spawn_budget(
            DepthZone::Surface,
            &SpawnModifiers {
                peace_candle: true,
                ..SpawnModifiers::default()
            },
        );
        let calming = compute_spawn_budget(
            DepthZone::Surface,
            &SpawnModifiers {
                calming_potion: true,
                ..SpawnModifiers::default()
            },
        );
        assert!(peace.spawn_rate < base.spawn_rate);
        assert!(calming.spawn_rate < base.spawn_rate);
    }

    #[test]
    fn budget_scales_with_depth_and_events() {
        let surface = compute_spawn_budget(DepthZone::Surface, &SpawnModifiers::default());
        let cavern = compute_spawn_budget(DepthZone::Cavern, &SpawnModifiers::default());
        let underworld = compute_spawn_budget(DepthZone::Underworld, &SpawnModifiers::default());
        assert!(cavern.spawn_rate > surface.spawn_rate);
        assert!(underworld.spawn_rate > cavern.spawn_rate);
        assert!(underworld.max_spawns > surface.max_spawns);

        let night = compute_spawn_budget(
            DepthZone::Surface,
            &SpawnModifiers {
                night: true,
                ..SpawnModifiers::default()
            },
        );
        assert!(night.spawn_rate > surface.spawn_rate);
        assert!(night.max_spawns > surface.max_spawns);

        let blood_moon = compute_spawn_budget(
            DepthZone::Surface,
            &SpawnModifiers {
                blood_moon: true,
                ..SpawnModifiers::default()
            },
        );
        assert!(blood_moon.spawn_rate > night.spawn_rate);
        assert!(blood_moon.max_spawns >= 11);
    }

    #[test]
    fn find_spawn_tile_returns_walled_air_pocket_and_is_deterministic() {
        let mut world = WorldTiles::new(240, 160);
        let center = IVec2::new(120, 80);
        let floor_y = 100;
        for x in 0..240 {
            place_tile(&mut world, IVec2::new(x, floor_y), TILE_STONE);
        }

        let mut rng_a = SpawnerRng::new(42);
        let found = find_spawn_tile(&world, center, &mut rng_a).expect("spawn floor exists");
        assert_eq!(found.y, floor_y - 1);
        let dx = (found.x - center.x).abs();
        assert!((36..=60).contains(&dx));

        // Returned pocket is 2 wide x 3 high with two solid floor tiles.
        for dy in -2..=0 {
            for dx in 0..=1 {
                let cell = world
                    .get(IVec2::new(found.x + dx, found.y + dy))
                    .expect("pocket in bounds");
                assert!(cell.active.is_none());
            }
        }
        for dx in 0..=1 {
            let floor = world
                .get(IVec2::new(found.x + dx, found.y + 1))
                .expect("floor in bounds");
            assert!(floor.active.is_some());
        }

        let mut rng_b = SpawnerRng::new(42);
        let found_again = find_spawn_tile(&world, center, &mut rng_b).expect("spawn floor exists");
        assert_eq!(found, found_again);

        // Liquid inside a candidate pocket disqualifies it.
        let mut flooded = world.clone();
        let water_tile = IVec2::new(found.x, found.y);
        assert!(flooded.set_liquid(water_tile, LiquidKind::Water, 255));
        assert!(!valid_spawn_pocket(&flooded, found));

        // Empty sky world has no valid floor pocket.
        let empty = WorldTiles::new(240, 160);
        let mut rng_c = SpawnerRng::new(7);
        assert!(find_spawn_tile(&empty, center, &mut rng_c).is_none());
    }

    #[test]
    fn rng_is_deterministic_and_ranges_are_bounded() {
        let mut a = SpawnerRng::new(1234);
        let mut b = SpawnerRng::new(1234);
        for _ in 0..64 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        let mut rng = SpawnerRng::new(99);
        for _ in 0..256 {
            let value = rng.range_i32(-32, 32);
            assert!((-32..=32).contains(&value));
            assert!(rng.range_u32(7) < 7);
        }
    }

    #[test]
    fn selection_is_deterministic_and_biome_appropriate() {
        let mut conditions = SpawnConditions {
            flags: BiomeFlags::CORRUPTION,
            depth: DepthZone::Surface,
            time: SpawnTime::Night,
            hardmode: false,
            event: SpawnEvent::None,
            critters_only: false,
        };
        let first = select_spawn_npc(&conditions, &mut SpawnerRng::new(55)).expect("candidate");
        let second = select_spawn_npc(&conditions, &mut SpawnerRng::new(55)).expect("candidate");
        assert_eq!(first, second);
        assert!(matches!(first.npc_id.get(), 6 | 1));

        conditions.hardmode = true;
        for seed in 0..32 {
            let candidate =
                select_spawn_npc(&conditions, &mut SpawnerRng::new(seed)).expect("candidate");
            assert!(matches!(candidate.npc_id.get(), 94 | 6 | 2));
            assert!(!candidate.is_critter);
        }

        // Town suppression selects only critters.
        let critter_conditions = SpawnConditions {
            critters_only: true,
            ..SpawnConditions::default()
        };
        for seed in 0..32 {
            let candidate = select_spawn_npc(&critter_conditions, &mut SpawnerRng::new(seed))
                .expect("critter candidate");
            assert!(candidate.is_critter);
            assert!(matches!(candidate.npc_id.get(), 46 | 74 | 299));
        }

        // Blood Moon overrides critters-only and uses blood moon enemies.
        let blood_moon = SpawnConditions {
            event: SpawnEvent::BloodMoon,
            critters_only: true,
            ..SpawnConditions::default()
        };
        for seed in 0..32 {
            let candidate =
                select_spawn_npc(&blood_moon, &mut SpawnerRng::new(seed)).expect("candidate");
            assert!(!candidate.is_critter);
            assert!(matches!(candidate.npc_id.get(), 489 | 490 | 3 | 2));
        }

        // Hardmode Hallow and Underworld use their own pools.
        let hallow = SpawnConditions {
            flags: BiomeFlags::HALLOW,
            hardmode: true,
            ..SpawnConditions::default()
        };
        for seed in 0..32 {
            let candidate =
                select_spawn_npc(&hallow, &mut SpawnerRng::new(seed)).expect("candidate");
            assert!(matches!(candidate.npc_id.get(), 75 | 86));
        }
        let underworld = SpawnConditions {
            depth: DepthZone::Underworld,
            hardmode: true,
            ..SpawnConditions::default()
        };
        for seed in 0..32 {
            let candidate =
                select_spawn_npc(&underworld, &mut SpawnerRng::new(seed)).expect("candidate");
            assert!(matches!(candidate.npc_id.get(), 59 | 60 | 62 | 156));
        }

        let eclipse = SpawnConditions {
            event: SpawnEvent::Eclipse,
            ..SpawnConditions::default()
        };
        for seed in 0..32 {
            let candidate =
                select_spawn_npc(&eclipse, &mut SpawnerRng::new(seed)).expect("candidate");
            assert!(matches!(
                candidate.npc_id.get(),
                162 | 166 | 158 | 253 | 120
            ));
        }
    }
}
