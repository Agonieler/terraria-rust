//! Vanilla Hardmode world conversion, altar ores, biome spread, and
//! Clentaminator behavior.
//!
//! All rules are deterministic functions of the tile grid and a caller-owned
//! [`HardmodeRng`]. The module is `no_std` and uses only `alloc` and `tr-core`.

use alloc::vec::Vec;
use tr_core::{IVec2, TileId};

use crate::tiles::WorldTiles;

// Pure tiles.
const TILE_DIRT: u16 = 0;
const TILE_STONE: u16 = 1;
const TILE_GRASS: u16 = 2;
const TILE_SUNFLOWER: u16 = 27;
const TILE_SAND: u16 = 53;
const TILE_MUD: u16 = 59;
const TILE_JUNGLE_GRASS: u16 = 60;
const TILE_MUSHROOM_GRASS: u16 = 70;
const TILE_ICE: u16 = 161;
const TILE_SNOW: u16 = 147;
const TILE_SANDSTONE: u16 = 396;
const TILE_HARDENED_SAND: u16 = 397;

// Corruption.
const TILE_CORRUPT_GRASS: u16 = 23;
const TILE_EBONSTONE: u16 = 25;
const TILE_EBON_SAND: u16 = 112;
const TILE_CORRUPT_ICE: u16 = 163;
const TILE_CORRUPT_HARDENED_SAND: u16 = 398;
const TILE_CORRUPT_SANDSTONE: u16 = 400;
const TILE_CORRUPT_JUNGLE_GRASS: u16 = 661;

// Crimson.
const TILE_CRIMSON_GRASS: u16 = 199;
const TILE_CRIMSON_ICE: u16 = 200;
const TILE_CRIMSTONE: u16 = 203;
const TILE_CRIM_SAND: u16 = 234;
const TILE_CRIMSON_HARDENED_SAND: u16 = 399;
const TILE_CRIMSON_SANDSTONE: u16 = 401;
const TILE_CRIMSON_JUNGLE_GRASS: u16 = 662;

// Hallow.
const TILE_HALLOW_GRASS: u16 = 109;
const TILE_PEARL_SAND: u16 = 116;
const TILE_PEARLSTONE: u16 = 117;
const TILE_HALLOW_ICE: u16 = 164;
const TILE_HALLOW_HARDENED_SAND: u16 = 402;
const TILE_HALLOW_SANDSTONE: u16 = 403;

// Hardmode ores and jungle hardmode growth.
const TILE_COBALT: u16 = 107;
const TILE_MYTHRIL: u16 = 108;
const TILE_ADAMANTITE: u16 = 111;
const TILE_CHLOROPHYTE: u16 = 211;
const TILE_PALLADIUM: u16 = 221;
const TILE_ORICHALCUM: u16 = 222;
const TILE_TITANIUM: u16 = 223;
const TILE_LIFE_FRUIT: u16 = 236;
const TILE_PLANTERA_BULB: u16 = 238;

/// Demon/Crimson Altar tile ID.
pub const ALTAR_TILE_ID: u16 = 26;
/// Base number of ore veins attempted by each altar before diminishing.
const ALTAR_BASE_VEINS: u32 = 6;
/// Maximum number of new Chlorophyte tiles created by spreading per call.
const MAX_CHLOROPHYTE_SPREAD_PER_CALL: u32 = 2;
/// Hill/Chebyshev radius of biome infection spreading.
const BIOME_SPREAD_RADIUS: i32 = 3;
/// Radius around a Sunflower where pure grass cannot be infected.
const SUNFLOWER_PROTECTION_RADIUS: i32 = 2;

/// Deterministic SplitMix64 generator used by Hardmode systems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HardmodeRng {
    state: u64,
}

impl HardmodeRng {
    /// Create a generator from a 64-bit seed.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Advance the generator and return the next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Return the next 32 bits.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Uniform integer in `0..upper`. Returns `0` when `upper == 0`.
    pub fn range_u32(&mut self, upper: u32) -> u32 {
        if upper == 0 {
            0
        } else {
            (self.next_u64() % u64::from(upper)) as u32
        }
    }

    /// Uniform integer in `[min, max_exclusive)`.
    pub fn range_i32(&mut self, min: i32, max_exclusive: i32) -> i32 {
        if max_exclusive <= min {
            return min;
        }
        let span = (i64::from(max_exclusive) - i64::from(min)) as u64;
        (i64::from(min) + (self.next_u64() % span) as i64) as i32
    }

    /// Return `true` with probability `numerator / denominator`.
    pub fn chance(&mut self, numerator: u32, denominator: u32) -> bool {
        numerator > 0 && denominator > 0 && self.range_u32(denominator) < numerator
    }
}

fn tile(raw: u16) -> TileId {
    TileId::new(raw).expect("hardmode tile IDs are valid Terraria IDs")
}

fn raw_tile(world: &WorldTiles, pos: IVec2) -> Option<u16> {
    world.get(pos).and_then(|cell| cell.active).map(TileId::get)
}

fn has_tile_near(world: &WorldTiles, center: IVec2, raw: u16, radius: i32) -> bool {
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx == 0 && dy == 0 {
                continue;
            }
            if raw_tile(world, IVec2::new(center.x + dx, center.y + dy)) == Some(raw) {
                return true;
            }
        }
    }
    false
}

fn count_tile(world: &WorldTiles, raw: u16) -> u32 {
    world
        .cells()
        .iter()
        .filter(|cell| cell.active.map(TileId::get) == Some(raw))
        .count() as u32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BiomeKind {
    Corruption,
    Crimson,
    Hallow,
}

/// Convert a pure tile into the requested infection's counterpart.
///
/// Hallow does not convert Jungle Grass in vanilla; Corruption and Crimson
/// each have an infected Jungle Grass variant.
const fn pure_to_biome(raw: u16, biome: BiomeKind) -> Option<u16> {
    match (raw, biome) {
        (TILE_STONE, BiomeKind::Corruption) => Some(TILE_EBONSTONE),
        (TILE_STONE, BiomeKind::Crimson) => Some(TILE_CRIMSTONE),
        (TILE_STONE, BiomeKind::Hallow) => Some(TILE_PEARLSTONE),
        (TILE_GRASS, BiomeKind::Corruption) => Some(TILE_CORRUPT_GRASS),
        (TILE_GRASS, BiomeKind::Crimson) => Some(TILE_CRIMSON_GRASS),
        (TILE_GRASS, BiomeKind::Hallow) => Some(TILE_HALLOW_GRASS),
        (TILE_SAND, BiomeKind::Corruption) => Some(TILE_EBON_SAND),
        (TILE_SAND, BiomeKind::Crimson) => Some(TILE_CRIM_SAND),
        (TILE_SAND, BiomeKind::Hallow) => Some(TILE_PEARL_SAND),
        (TILE_ICE, BiomeKind::Corruption) => Some(TILE_CORRUPT_ICE),
        (TILE_ICE, BiomeKind::Crimson) => Some(TILE_CRIMSON_ICE),
        (TILE_ICE, BiomeKind::Hallow) => Some(TILE_HALLOW_ICE),
        (TILE_HARDENED_SAND, BiomeKind::Corruption) => Some(TILE_CORRUPT_HARDENED_SAND),
        (TILE_HARDENED_SAND, BiomeKind::Crimson) => Some(TILE_CRIMSON_HARDENED_SAND),
        (TILE_HARDENED_SAND, BiomeKind::Hallow) => Some(TILE_HALLOW_HARDENED_SAND),
        (TILE_SANDSTONE, BiomeKind::Corruption) => Some(TILE_CORRUPT_SANDSTONE),
        (TILE_SANDSTONE, BiomeKind::Crimson) => Some(TILE_CRIMSON_SANDSTONE),
        (TILE_SANDSTONE, BiomeKind::Hallow) => Some(TILE_HALLOW_SANDSTONE),
        (TILE_JUNGLE_GRASS, BiomeKind::Corruption) => Some(TILE_CORRUPT_JUNGLE_GRASS),
        (TILE_JUNGLE_GRASS, BiomeKind::Crimson) => Some(TILE_CRIMSON_JUNGLE_GRASS),
        _ => None,
    }
}

const fn biome_of_tile(raw: u16) -> Option<BiomeKind> {
    match raw {
        TILE_CORRUPT_GRASS
        | TILE_EBONSTONE
        | TILE_EBON_SAND
        | TILE_CORRUPT_ICE
        | TILE_CORRUPT_HARDENED_SAND
        | TILE_CORRUPT_SANDSTONE
        | TILE_CORRUPT_JUNGLE_GRASS => Some(BiomeKind::Corruption),
        TILE_CRIMSON_GRASS
        | TILE_CRIMSTONE
        | TILE_CRIM_SAND
        | TILE_CRIMSON_ICE
        | TILE_CRIMSON_HARDENED_SAND
        | TILE_CRIMSON_SANDSTONE
        | TILE_CRIMSON_JUNGLE_GRASS => Some(BiomeKind::Crimson),
        TILE_HALLOW_GRASS
        | TILE_PEARLSTONE
        | TILE_PEARL_SAND
        | TILE_HALLOW_ICE
        | TILE_HALLOW_HARDENED_SAND
        | TILE_HALLOW_SANDSTONE => Some(BiomeKind::Hallow),
        _ => None,
    }
}

/// Summary of a Wall of Flesh Hardmode V-stripe conversion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HardmodeConversionReport {
    /// Total pure tiles converted.
    pub converted: u32,
    /// Tiles converted to Hallow.
    pub hallow_converted: u32,
    /// Tiles converted to Corruption or Crimson.
    pub evil_converted: u32,
}

/// Trigger the Wall of Flesh Hardmode V-stripe.
///
/// Two diagonal bands form a giant V from the underworld center to the surface
/// corners. One arm is Hallow and the other is Corruption or Crimson based on
/// `is_crimson` and `hallow_on_right`. Only pure Stone, Grass, Sand, Ice,
/// Hardened Sand, Sandstone, and Jungle Grass tiles are converted.
pub fn trigger_hardmode_v_stripe(
    world: &mut WorldTiles,
    is_crimson: bool,
    hallow_on_right: bool,
    rng: &mut HardmodeRng,
) -> HardmodeConversionReport {
    let mut report = HardmodeConversionReport::default();
    let width = world.width() as i32;
    let height = world.height() as i32;
    if width <= 0 || height <= 0 {
        return report;
    }

    let center_x = width / 2;
    let vertical_span = (height - 1).max(1);
    let evil = if is_crimson {
        BiomeKind::Crimson
    } else {
        BiomeKind::Corruption
    };
    let (left_biome, right_biome) = if hallow_on_right {
        (evil, BiomeKind::Hallow)
    } else {
        (BiomeKind::Hallow, evil)
    };

    for y in 0..height {
        let depth_from_top = (height - 1 - y).max(0);
        let arm_offset = (center_x * depth_from_top) / vertical_span;
        let half_width = 2 + rng.range_u32(2) as i32;
        let left_arm = center_x - arm_offset;
        let right_arm = center_x + arm_offset;

        for x in 0..width {
            let near_left = (x - left_arm).abs() <= half_width;
            let near_right = (x - right_arm).abs() <= half_width;
            if !near_left && !near_right {
                continue;
            }
            let biome = if near_left && near_right {
                if x < center_x {
                    left_biome
                } else {
                    right_biome
                }
            } else if near_left {
                left_biome
            } else {
                right_biome
            };

            let pos = IVec2::new(x, y);
            let Some(raw) = raw_tile(world, pos) else {
                continue;
            };
            let Some(target) = pure_to_biome(raw, biome) else {
                continue;
            };
            if target == raw {
                continue;
            }
            if world.set_tile(pos, tile(target)) {
                report.converted += 1;
                match biome {
                    BiomeKind::Hallow => report.hallow_converted += 1,
                    BiomeKind::Corruption | BiomeKind::Crimson => report.evil_converted += 1,
                }
            }
        }
    }

    report
}

/// One of the three Hardmode ore tiers selected by the first three altars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AltarOreTier {
    /// Cobalt or Palladium.
    Tier1,
    /// Mythril or Orichalcum.
    Tier2,
    /// Adamantite or Titanium.
    Tier3,
}

impl AltarOreTier {
    /// Tiers in altar-smashing order.
    pub const ALL: [Self; 3] = [Self::Tier1, Self::Tier2, Self::Tier3];

    /// Zero-based tier index.
    pub const fn index(self) -> usize {
        match self {
            Self::Tier1 => 0,
            Self::Tier2 => 1,
            Self::Tier3 => 2,
        }
    }

    /// Recover a tier from its zero-based index.
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Tier1),
            1 => Some(Self::Tier2),
            2 => Some(Self::Tier3),
            _ => None,
        }
    }

    /// Human-readable tier name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tier1 => "Tier 1",
            Self::Tier2 => "Tier 2",
            Self::Tier3 => "Tier 3",
        }
    }
}

/// The six Hardmode ores chosen by the first three altars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HardmodeOre {
    /// Tier 1 blue ore.
    Cobalt,
    /// Tier 1 orange ore.
    Palladium,
    /// Tier 2 green ore.
    Mythril,
    /// Tier 2 pink ore.
    Orichalcum,
    /// Tier 3 red ore.
    Adamantite,
    /// Tier 3 silver-white ore.
    Titanium,
}

const TIER1_ORES: [HardmodeOre; 2] = [HardmodeOre::Cobalt, HardmodeOre::Palladium];
const TIER2_ORES: [HardmodeOre; 2] = [HardmodeOre::Mythril, HardmodeOre::Orichalcum];
const TIER3_ORES: [HardmodeOre; 2] = [HardmodeOre::Adamantite, HardmodeOre::Titanium];

impl HardmodeOre {
    /// The two possible ores for a tier.
    pub const fn choices_for_tier(tier: AltarOreTier) -> &'static [Self] {
        match tier {
            AltarOreTier::Tier1 => &TIER1_ORES,
            AltarOreTier::Tier2 => &TIER2_ORES,
            AltarOreTier::Tier3 => &TIER3_ORES,
        }
    }

    /// Tier this ore belongs to.
    pub const fn tier(self) -> AltarOreTier {
        match self {
            Self::Cobalt | Self::Palladium => AltarOreTier::Tier1,
            Self::Mythril | Self::Orichalcum => AltarOreTier::Tier2,
            Self::Adamantite | Self::Titanium => AltarOreTier::Tier3,
        }
    }

    /// Raw Terraria tile ID for this ore.
    pub const fn raw_tile_id(self) -> u16 {
        match self {
            Self::Cobalt => TILE_COBALT,
            Self::Palladium => TILE_PALLADIUM,
            Self::Mythril => TILE_MYTHRIL,
            Self::Orichalcum => TILE_ORICHALCUM,
            Self::Adamantite => TILE_ADAMANTITE,
            Self::Titanium => TILE_TITANIUM,
        }
    }

    /// Tile ID for this ore.
    pub fn tile_id(self) -> TileId {
        tile(self.raw_tile_id())
    }

    /// Human-readable ore name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cobalt => "Cobalt",
            Self::Palladium => "Palladium",
            Self::Mythril => "Mythril",
            Self::Orichalcum => "Orichalcum",
            Self::Adamantite => "Adamantite",
            Self::Titanium => "Titanium",
        }
    }
}

/// Persistent Hardmode ore selections and altar-smashing progress.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HardmodeOreState {
    /// Number of altars smashed so far.
    pub altars_smashed: u32,
    /// Ore selected for Tier 1, if the first tier has been rolled.
    pub tier1_ore: Option<HardmodeOre>,
    /// Ore selected for Tier 2, if the second tier has been rolled.
    pub tier2_ore: Option<HardmodeOre>,
    /// Ore selected for Tier 3, if the third tier has been rolled.
    pub tier3_ore: Option<HardmodeOre>,
}

impl HardmodeOreState {
    /// Empty state before any altar is smashed.
    pub const fn new() -> Self {
        Self {
            altars_smashed: 0,
            tier1_ore: None,
            tier2_ore: None,
            tier3_ore: None,
        }
    }

    /// Selected ore for a tier, if any.
    pub const fn ore_for_tier(&self, tier: AltarOreTier) -> Option<HardmodeOre> {
        match tier {
            AltarOreTier::Tier1 => self.tier1_ore,
            AltarOreTier::Tier2 => self.tier2_ore,
            AltarOreTier::Tier3 => self.tier3_ore,
        }
    }

    /// Store the selected ore for a tier.
    pub fn set_ore_for_tier(&mut self, tier: AltarOreTier, ore: Option<HardmodeOre>) {
        match tier {
            AltarOreTier::Tier1 => self.tier1_ore = ore,
            AltarOreTier::Tier2 => self.tier2_ore = ore,
            AltarOreTier::Tier3 => self.tier3_ore = ore,
        }
    }

    /// Current diminishing cycle: 0 for altars 1..=3, 1 for 4..=6, etc.
    pub const fn cycle(&self) -> u32 {
        if self.altars_smashed == 0 {
            0
        } else {
            (self.altars_smashed - 1) / 3
        }
    }
}

/// Result of smashing one Demon/Crimson Altar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AltarSmashReport {
    /// One-based altar number.
    pub altar_number: u32,
    /// Tier associated with this altar.
    pub tier: AltarOreTier,
    /// Ore placed by this altar.
    pub ore: HardmodeOre,
    /// Diminishing cycle of this altar.
    pub cycle: u32,
    /// Requested vein count after diminishing.
    pub vein_count: u32,
    /// Veins that actually placed at least one ore tile.
    pub veins_placed: u32,
    /// Total Stone tiles replaced by ore.
    pub tiles_placed: u32,
    /// Whether this altar selected a tier's ore for the first time.
    pub tier_was_new: bool,
}

fn tier_depth_range(tier: AltarOreTier, rock_y: i32, underworld_y: i32) -> (i32, i32) {
    let top = rock_y;
    let bottom = underworld_y.max(top.saturating_add(1));
    let span = bottom.saturating_sub(top).max(1);
    let base = span / 3;
    let rem = span % 3;
    let len1 = base + i32::from(rem >= 1);
    let len2 = base + i32::from(rem >= 2);
    let len3 = base;
    let start1 = top;
    let start2 = start1.saturating_add(len1);
    let start3 = start2.saturating_add(len2);
    match tier {
        AltarOreTier::Tier1 => (start1, start2),
        AltarOreTier::Tier2 => (start2, start3),
        AltarOreTier::Tier3 => (start3, start3.saturating_add(len3)),
    }
}

fn find_random_stone_in_band(
    world: &WorldTiles,
    min_y: i32,
    max_y: i32,
    rng: &mut HardmodeRng,
) -> Option<IVec2> {
    if max_y <= min_y || world.width() == 0 || world.height() == 0 {
        return None;
    }
    let width = world.width() as i32;
    let height = world.height() as i32;
    let start_y = min_y.max(0);
    let end_y = max_y.min(height);
    if start_y >= end_y {
        return None;
    }
    let mut stones = Vec::new();
    for y in start_y..end_y {
        for x in 0..width {
            let pos = IVec2::new(x, y);
            if raw_tile(world, pos) == Some(TILE_STONE) {
                stones.push(pos);
            }
        }
    }
    if stones.is_empty() {
        return None;
    }
    let index = rng.range_u32(stones.len() as u32) as usize;
    stones.get(index).copied()
}

fn place_ore_vein(
    world: &mut WorldTiles,
    start: IVec2,
    ore_tile: TileId,
    min_y: i32,
    max_y: i32,
    rng: &mut HardmodeRng,
) -> u32 {
    let steps = 4 + rng.range_u32(4);
    let mut pos = start;
    let mut placed = 0;
    let width = world.width() as i32;
    for _ in 0..steps {
        if raw_tile(world, pos) == Some(TILE_STONE) && world.set_tile(pos, ore_tile) {
            placed += 1;
        }
        let dx = rng.range_i32(-1, 2);
        let dy = rng.range_i32(-1, 2);
        if dx == 0 && dy == 0 {
            continue;
        }
        let nx = pos.x.saturating_add(dx);
        let ny = pos.y.saturating_add(dy);
        if nx >= 0 && nx < width && ny >= min_y && ny < max_y {
            pos = IVec2::new(nx, ny);
        }
    }
    placed
}

/// Smash the next Demon/Crimson Altar and spawn its Hardmode ore veins.
///
/// The first three altars roll Tier 1, Tier 2, and Tier 3 ores respectively.
/// Later altars cycle through the selected ores with vein counts divided by
/// `cycle + 1` (with a minimum attempt of one vein). Depth bands use `rock_y`
/// as the underground rock line and `underworld_y` as its bottom: Tier 1 is
/// the shallow band, Tier 2 the cavern band, and Tier 3 the deep band near the
/// underworld. Only Stone is replaced.
pub fn smash_altar(
    world: &mut WorldTiles,
    state: &mut HardmodeOreState,
    rock_y: i32,
    underworld_y: i32,
    rng: &mut HardmodeRng,
) -> AltarSmashReport {
    let altar_number = state.altars_smashed.saturating_add(1);
    let tier_slot = ((altar_number - 1) % 3) as usize;
    let tier = AltarOreTier::from_index(tier_slot).unwrap_or(AltarOreTier::Tier1);
    let cycle = (altar_number - 1) / 3;
    let tier_was_new = state.ore_for_tier(tier).is_none();
    let ore = if let Some(existing) = state.ore_for_tier(tier) {
        existing
    } else {
        let choices = HardmodeOre::choices_for_tier(tier);
        let pick = choices[rng.range_u32(choices.len() as u32) as usize];
        state.set_ore_for_tier(tier, Some(pick));
        pick
    };

    let vein_count = (ALTAR_BASE_VEINS / (cycle + 1)).max(1);
    let (min_y, max_y) = tier_depth_range(tier, rock_y, underworld_y);
    let mut veins_placed = 0;
    let mut tiles_placed = 0;
    for _ in 0..vein_count {
        let Some(start) = find_random_stone_in_band(world, min_y, max_y, rng) else {
            break;
        };
        let placed = place_ore_vein(world, start, ore.tile_id(), min_y, max_y, rng);
        if placed > 0 {
            veins_placed += 1;
            tiles_placed += placed;
        }
    }

    state.altars_smashed = altar_number;
    AltarSmashReport {
        altar_number,
        tier,
        ore,
        cycle,
        vein_count,
        veins_placed,
        tiles_placed,
        tier_was_new,
    }
}

/// Summary of one biome spread simulation step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BiomeSpreadReport {
    /// Total pure tiles infected this step.
    pub converted: u32,
    /// Tiles converted to Corruption.
    pub corrupt_converted: u32,
    /// Tiles converted to Crimson.
    pub crimson_converted: u32,
    /// Tiles converted to Hallow.
    pub hallow_converted: u32,
}

/// Per-target conversion probability of biome spread.
///
/// Normal Hardmode uses `1/2`; after Plantera is defeated the speed is halved
/// to `1/4`.
pub const fn spread_probability(plantera_defeated: bool) -> (u32, u32) {
    if plantera_defeated { (1, 4) } else { (1, 2) }
}

/// Advance biome infection by one deterministic step.
///
/// Every pure convertible tile within a 3-tile Chebyshev radius of an infected
/// tile has a chance to convert to that biome. Conversion probability is
/// halved after Plantera is defeated. Converting pure surface grass is blocked
/// when a Sunflower is within 2 tiles of the target.
pub fn step_biome_spread(
    world: &mut WorldTiles,
    plantera_defeated: bool,
    rng: &mut HardmodeRng,
) -> BiomeSpreadReport {
    let mut report = BiomeSpreadReport::default();
    let width = world.width() as i32;
    let height = world.height() as i32;
    if width <= 0 || height <= 0 {
        return report;
    }

    let mut sources: Vec<(IVec2, BiomeKind)> = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let pos = IVec2::new(x, y);
            if let Some(raw) = raw_tile(world, pos) {
                if let Some(biome) = biome_of_tile(raw) {
                    sources.push((pos, biome));
                }
            }
        }
    }
    if sources.is_empty() {
        return report;
    }

    let (chance_num, chance_den) = spread_probability(plantera_defeated);
    let mut pending: Vec<(IVec2, u16, BiomeKind)> = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let pos = IVec2::new(x, y);
            let Some(raw) = raw_tile(world, pos) else {
                continue;
            };
            if biome_of_tile(raw).is_some() {
                continue;
            }
            let mut nearest: Option<(i32, BiomeKind)> = None;
            for &(source, biome) in &sources {
                let dx = source.x - pos.x;
                let dy = source.y - pos.y;
                if dx.abs() > BIOME_SPREAD_RADIUS || dy.abs() > BIOME_SPREAD_RADIUS {
                    continue;
                }
                let distance_sq = dx * dx + dy * dy;
                if nearest.is_none_or(|(best, _)| distance_sq < best) {
                    nearest = Some((distance_sq, biome));
                }
            }
            let Some((_, biome)) = nearest else {
                continue;
            };
            let Some(target) = pure_to_biome(raw, biome) else {
                continue;
            };
            if target == raw {
                continue;
            }
            if raw == TILE_GRASS
                && has_tile_near(world, pos, TILE_SUNFLOWER, SUNFLOWER_PROTECTION_RADIUS)
            {
                continue;
            }
            if !rng.chance(chance_num, chance_den) {
                continue;
            }
            pending.push((pos, target, biome));
        }
    }

    for (pos, target, biome) in pending {
        if world.set_tile(pos, tile(target)) {
            report.converted += 1;
            match biome {
                BiomeKind::Corruption => report.corrupt_converted += 1,
                BiomeKind::Crimson => report.crimson_converted += 1,
                BiomeKind::Hallow => report.hallow_converted += 1,
            }
        }
    }
    report
}

/// Clentaminator ammo solution types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClentaminatorSolution {
    /// Green Solution: restores Purity.
    Green,
    /// Blue Solution: converts terrain to Hallow.
    Blue,
    /// Purple Solution: converts terrain to Corruption.
    Purple,
    /// Red Solution: converts terrain to Crimson.
    Red,
    /// Dark Blue Solution: creates Glowing Mushroom terrain.
    DarkBlue,
    /// Yellow Solution: converts terrain to Desert.
    Yellow,
    /// White Solution: converts terrain to Snow/Ice.
    White,
}

impl ClentaminatorSolution {
    /// All solutions in catalog order.
    pub const ALL: [Self; 7] = [
        Self::Green,
        Self::Blue,
        Self::Purple,
        Self::Red,
        Self::DarkBlue,
        Self::Yellow,
        Self::White,
    ];

    /// Human-readable solution name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Red => "Red",
            Self::DarkBlue => "Dark Blue",
            Self::Yellow => "Yellow",
            Self::White => "White",
        }
    }
}

fn purify_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_EBONSTONE | TILE_CRIMSTONE | TILE_PEARLSTONE => Some(TILE_STONE),
        TILE_CORRUPT_GRASS | TILE_CRIMSON_GRASS | TILE_HALLOW_GRASS => Some(TILE_GRASS),
        TILE_EBON_SAND | TILE_CRIM_SAND | TILE_PEARL_SAND => Some(TILE_SAND),
        TILE_CORRUPT_ICE | TILE_CRIMSON_ICE | TILE_HALLOW_ICE => Some(TILE_ICE),
        TILE_CORRUPT_HARDENED_SAND | TILE_CRIMSON_HARDENED_SAND | TILE_HALLOW_HARDENED_SAND => {
            Some(TILE_HARDENED_SAND)
        }
        TILE_CORRUPT_SANDSTONE | TILE_CRIMSON_SANDSTONE | TILE_HALLOW_SANDSTONE => {
            Some(TILE_SANDSTONE)
        }
        TILE_CORRUPT_JUNGLE_GRASS | TILE_CRIMSON_JUNGLE_GRASS => Some(TILE_JUNGLE_GRASS),
        TILE_MUSHROOM_GRASS => Some(TILE_JUNGLE_GRASS),
        _ => None,
    }
}

fn hallow_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_STONE | TILE_EBONSTONE | TILE_CRIMSTONE | TILE_PEARLSTONE => Some(TILE_PEARLSTONE),
        TILE_GRASS | TILE_CORRUPT_GRASS | TILE_CRIMSON_GRASS | TILE_HALLOW_GRASS => {
            Some(TILE_HALLOW_GRASS)
        }
        TILE_SAND | TILE_EBON_SAND | TILE_CRIM_SAND | TILE_PEARL_SAND => Some(TILE_PEARL_SAND),
        TILE_ICE | TILE_CORRUPT_ICE | TILE_CRIMSON_ICE | TILE_HALLOW_ICE => Some(TILE_HALLOW_ICE),
        TILE_HARDENED_SAND
        | TILE_CORRUPT_HARDENED_SAND
        | TILE_CRIMSON_HARDENED_SAND
        | TILE_HALLOW_HARDENED_SAND => Some(TILE_HALLOW_HARDENED_SAND),
        TILE_SANDSTONE
        | TILE_CORRUPT_SANDSTONE
        | TILE_CRIMSON_SANDSTONE
        | TILE_HALLOW_SANDSTONE => Some(TILE_HALLOW_SANDSTONE),
        _ => None,
    }
}

fn corruption_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_STONE | TILE_EBONSTONE | TILE_CRIMSTONE | TILE_PEARLSTONE => Some(TILE_EBONSTONE),
        TILE_GRASS | TILE_CORRUPT_GRASS | TILE_CRIMSON_GRASS | TILE_HALLOW_GRASS => {
            Some(TILE_CORRUPT_GRASS)
        }
        TILE_SAND | TILE_EBON_SAND | TILE_CRIM_SAND | TILE_PEARL_SAND => Some(TILE_EBON_SAND),
        TILE_ICE | TILE_CORRUPT_ICE | TILE_CRIMSON_ICE | TILE_HALLOW_ICE => Some(TILE_CORRUPT_ICE),
        TILE_HARDENED_SAND
        | TILE_CORRUPT_HARDENED_SAND
        | TILE_CRIMSON_HARDENED_SAND
        | TILE_HALLOW_HARDENED_SAND => Some(TILE_CORRUPT_HARDENED_SAND),
        TILE_SANDSTONE
        | TILE_CORRUPT_SANDSTONE
        | TILE_CRIMSON_SANDSTONE
        | TILE_HALLOW_SANDSTONE => Some(TILE_CORRUPT_SANDSTONE),
        TILE_JUNGLE_GRASS | TILE_CORRUPT_JUNGLE_GRASS | TILE_CRIMSON_JUNGLE_GRASS => {
            Some(TILE_CORRUPT_JUNGLE_GRASS)
        }
        _ => None,
    }
}

fn crimson_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_STONE | TILE_EBONSTONE | TILE_CRIMSTONE | TILE_PEARLSTONE => Some(TILE_CRIMSTONE),
        TILE_GRASS | TILE_CORRUPT_GRASS | TILE_CRIMSON_GRASS | TILE_HALLOW_GRASS => {
            Some(TILE_CRIMSON_GRASS)
        }
        TILE_SAND | TILE_EBON_SAND | TILE_CRIM_SAND | TILE_PEARL_SAND => Some(TILE_CRIM_SAND),
        TILE_ICE | TILE_CORRUPT_ICE | TILE_CRIMSON_ICE | TILE_HALLOW_ICE => Some(TILE_CRIMSON_ICE),
        TILE_HARDENED_SAND
        | TILE_CORRUPT_HARDENED_SAND
        | TILE_CRIMSON_HARDENED_SAND
        | TILE_HALLOW_HARDENED_SAND => Some(TILE_CRIMSON_HARDENED_SAND),
        TILE_SANDSTONE
        | TILE_CORRUPT_SANDSTONE
        | TILE_CRIMSON_SANDSTONE
        | TILE_HALLOW_SANDSTONE => Some(TILE_CRIMSON_SANDSTONE),
        TILE_JUNGLE_GRASS | TILE_CORRUPT_JUNGLE_GRASS | TILE_CRIMSON_JUNGLE_GRASS => {
            Some(TILE_CRIMSON_JUNGLE_GRASS)
        }
        _ => None,
    }
}

fn mushroom_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_MUD | TILE_JUNGLE_GRASS | TILE_CORRUPT_JUNGLE_GRASS | TILE_CRIMSON_JUNGLE_GRASS => {
            Some(TILE_MUSHROOM_GRASS)
        }
        _ => None,
    }
}

fn desert_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_DIRT
        | TILE_GRASS
        | TILE_CORRUPT_GRASS
        | TILE_CRIMSON_GRASS
        | TILE_HALLOW_GRASS
        | TILE_JUNGLE_GRASS
        | TILE_CORRUPT_JUNGLE_GRASS
        | TILE_CRIMSON_JUNGLE_GRASS
        | TILE_MUD
        | TILE_SAND
        | TILE_EBON_SAND
        | TILE_CRIM_SAND
        | TILE_PEARL_SAND => Some(TILE_SAND),
        TILE_HARDENED_SAND
        | TILE_CORRUPT_HARDENED_SAND
        | TILE_CRIMSON_HARDENED_SAND
        | TILE_HALLOW_HARDENED_SAND => Some(TILE_HARDENED_SAND),
        TILE_SANDSTONE
        | TILE_CORRUPT_SANDSTONE
        | TILE_CRIMSON_SANDSTONE
        | TILE_HALLOW_SANDSTONE
        | TILE_STONE
        | TILE_EBONSTONE
        | TILE_CRIMSTONE
        | TILE_PEARLSTONE => Some(TILE_SANDSTONE),
        _ => None,
    }
}

fn snow_target(raw: u16) -> Option<u16> {
    match raw {
        TILE_ICE | TILE_CORRUPT_ICE | TILE_CRIMSON_ICE | TILE_HALLOW_ICE | TILE_STONE
        | TILE_EBONSTONE | TILE_CRIMSTONE | TILE_PEARLSTONE => Some(TILE_ICE),
        TILE_DIRT
        | TILE_GRASS
        | TILE_CORRUPT_GRASS
        | TILE_CRIMSON_GRASS
        | TILE_HALLOW_GRASS
        | TILE_JUNGLE_GRASS
        | TILE_CORRUPT_JUNGLE_GRASS
        | TILE_CRIMSON_JUNGLE_GRASS
        | TILE_MUD
        | TILE_MUSHROOM_GRASS
        | TILE_SAND
        | TILE_EBON_SAND
        | TILE_CRIM_SAND
        | TILE_PEARL_SAND
        | TILE_HARDENED_SAND
        | TILE_CORRUPT_HARDENED_SAND
        | TILE_CRIMSON_HARDENED_SAND
        | TILE_HALLOW_HARDENED_SAND
        | TILE_SANDSTONE
        | TILE_CORRUPT_SANDSTONE
        | TILE_CRIMSON_SANDSTONE
        | TILE_HALLOW_SANDSTONE => Some(TILE_SNOW),
        _ => None,
    }
}

fn clentaminator_target(raw: u16, solution: ClentaminatorSolution) -> Option<u16> {
    let target = match solution {
        ClentaminatorSolution::Green => purify_target(raw),
        ClentaminatorSolution::Blue => hallow_target(raw),
        ClentaminatorSolution::Purple => corruption_target(raw),
        ClentaminatorSolution::Red => crimson_target(raw),
        ClentaminatorSolution::DarkBlue => mushroom_target(raw),
        ClentaminatorSolution::Yellow => desert_target(raw),
        ClentaminatorSolution::White => snow_target(raw),
    }?;
    if target == raw { None } else { Some(target) }
}

/// Result of one Clentaminator cone application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClentaminatorReport {
    /// Tiles converted to a different tile.
    pub converted: u32,
    /// Cells lying inside the geometric cone.
    pub tiles_in_cone: u32,
}

/// Apply a directional Clentaminator spray cone.
///
/// `origin` is the spray origin, `direction` is any non-zero aim vector
/// (zero defaults to right), and `range` is the maximum radius in tiles. The
/// cone has a half-angle of 30 degrees and includes the origin cell when in
/// range. Tiles are converted according to `solution`; unaffected materials
/// remain unchanged.
pub fn apply_clentaminator_cone(
    world: &mut WorldTiles,
    origin: IVec2,
    direction: IVec2,
    solution: ClentaminatorSolution,
    range: i32,
) -> ClentaminatorReport {
    let mut report = ClentaminatorReport::default();
    let width = world.width() as i32;
    let height = world.height() as i32;
    if width <= 0 || height <= 0 {
        return report;
    }
    let range = range.max(0);
    let direction = if direction.x == 0 && direction.y == 0 {
        IVec2::new(1, 0)
    } else {
        direction
    };
    let dir_x = i64::from(direction.x);
    let dir_y = i64::from(direction.y);
    let range_sq = i64::from(range) * i64::from(range);

    let min_x = origin.x.saturating_sub(range).max(0);
    let max_x = origin.x.saturating_add(range).min(width - 1);
    let min_y = origin.y.saturating_sub(range).max(0);
    let max_y = origin.y.saturating_add(range).min(height - 1);
    if min_x > max_x || min_y > max_y {
        return report;
    }

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = i64::from(x - origin.x);
            let dy = i64::from(y - origin.y);
            if dx * dx + dy * dy > range_sq {
                continue;
            }
            let in_cone = if dx == 0 && dy == 0 {
                true
            } else {
                let dot = dx * dir_x + dy * dir_y;
                if dot <= 0 {
                    false
                } else {
                    let cross = dx * dir_y - dy * dir_x;
                    3 * cross * cross <= dot * dot
                }
            };
            if !in_cone {
                continue;
            }
            report.tiles_in_cone += 1;
            let pos = IVec2::new(x, y);
            let Some(raw) = raw_tile(world, pos) else {
                continue;
            };
            let Some(target) = clentaminator_target(raw, solution) else {
                continue;
            };
            if world.set_tile(pos, tile(target)) {
                report.converted += 1;
            }
        }
    }
    report
}

/// Summary of one Hardmode Jungle growth opportunity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JungleGrowthReport {
    /// Chlorophyte seeded into previously uninfected Mud.
    pub chlorophyte_seeded: u32,
    /// Chlorophyte spread into adjacent Mud.
    pub chlorophyte_spread: u32,
    /// Life Fruits spawned (requires at least one mechanical boss defeated).
    pub life_fruits: u32,
    /// Plantera's Bulbs spawned (requires all three mechanical bosses defeated).
    pub plantera_bulbs: u32,
}

fn jungle_band(rock_y: i32, underworld_y: i32) -> (i32, i32) {
    let top = rock_y.max(0);
    let bottom = underworld_y.max(top.saturating_add(1));
    (top, bottom)
}

fn place_on_jungle_grass(
    world: &mut WorldTiles,
    y_start: i32,
    y_end: i32,
    object_raw: u16,
    rng: &mut HardmodeRng,
) -> bool {
    let width = world.width() as i32;
    let mut grass_positions = Vec::new();
    for y in y_start..y_end {
        for x in 0..width {
            let pos = IVec2::new(x, y);
            if raw_tile(world, pos) == Some(TILE_JUNGLE_GRASS) {
                grass_positions.push(pos);
            }
        }
    }
    if grass_positions.is_empty() {
        return false;
    }
    let start_index = rng.range_u32(grass_positions.len() as u32) as usize;
    for pos in grass_positions
        .iter()
        .cycle()
        .skip(start_index)
        .take(grass_positions.len())
    {
        let above = IVec2::new(pos.x, pos.y - 1);
        if above.y >= 0 && raw_tile(world, above).is_none() {
            return world.set_tile(above, tile(object_raw));
        }
    }
    let fallback = grass_positions
        .get(start_index)
        .copied()
        .unwrap_or(grass_positions[0]);
    world.set_tile(fallback, tile(object_raw))
}

/// Attempt one Hardmode Jungle growth tick.
///
/// Chlorophyte seeds into Mud in the Underground Jungle when none is present,
/// then slowly spreads into adjacent Mud (at most two new tiles per call).
/// Life Fruit can spawn once at least one mechanical boss has been defeated.
/// Plantera's Bulbs can spawn once all three mechanical bosses are defeated.
/// Fruits and bulbs are placed in the air above Jungle Grass when possible,
/// falling back to replacing a Jungle Grass tile.
pub fn try_grow_jungle_hardmode(
    world: &mut WorldTiles,
    rock_y: i32,
    underworld_y: i32,
    mech_downed_count: u32,
    rng: &mut HardmodeRng,
) -> JungleGrowthReport {
    let mut report = JungleGrowthReport::default();
    let width = world.width() as i32;
    let height = world.height() as i32;
    if width <= 0 || height <= 0 {
        return report;
    }
    let (band_top, band_bottom) = jungle_band(rock_y, underworld_y);
    let y_start = band_top.clamp(0, height);
    let y_end = band_bottom.clamp(0, height);
    if y_start >= y_end {
        return report;
    }

    let mut chlorophytes = Vec::new();
    let mut muds = Vec::new();
    for y in y_start..y_end {
        for x in 0..width {
            let pos = IVec2::new(x, y);
            match raw_tile(world, pos) {
                Some(TILE_CHLOROPHYTE) => chlorophytes.push(pos),
                Some(TILE_MUD) => muds.push(pos),
                _ => {}
            }
        }
    }

    if chlorophytes.is_empty() {
        if !muds.is_empty() {
            let mut remaining = muds;
            let wanted = (3 + rng.range_u32(2)).min(remaining.len() as u32);
            for _ in 0..wanted {
                let index = rng.range_u32(remaining.len() as u32) as usize;
                let pos = remaining.swap_remove(index);
                if world.set_tile(pos, tile(TILE_CHLOROPHYTE)) {
                    report.chlorophyte_seeded += 1;
                }
            }
        }
    } else {
        let mut candidates = Vec::new();
        for &mud in &muds {
            if has_tile_near(world, mud, TILE_CHLOROPHYTE, 1) {
                candidates.push(mud);
            }
        }
        if !candidates.is_empty() {
            let desired = 1 + rng.range_u32(2);
            let count = desired
                .min(MAX_CHLOROPHYTE_SPREAD_PER_CALL)
                .min(candidates.len() as u32);
            for _ in 0..count {
                let index = rng.range_u32(candidates.len() as u32) as usize;
                let pos = candidates.swap_remove(index);
                if world.set_tile(pos, tile(TILE_CHLOROPHYTE)) {
                    report.chlorophyte_spread += 1;
                }
            }
        }
    }

    if mech_downed_count >= 1 {
        let existing = count_tile(world, TILE_LIFE_FRUIT);
        if (existing == 0 || rng.chance(1, 4))
            && place_on_jungle_grass(world, y_start, y_end, TILE_LIFE_FRUIT, rng)
        {
            report.life_fruits += 1;
        }
    }

    if mech_downed_count >= 3 {
        let existing = count_tile(world, TILE_PLANTERA_BULB);
        if (existing == 0 || rng.chance(1, 4))
            && place_on_jungle_grass(world, y_start, y_end, TILE_PLANTERA_BULB, rng)
        {
            report.plantera_bulbs += 1;
        }
    }

    report
}

/// Mechanical boss bit mask constants for [`roll_dusk_mech_warning`].
pub const MECH_DESTROYER_MASK: u8 = 1 << 0;
/// The Twins defeated bit.
pub const MECH_TWINS_MASK: u8 = 1 << 1;
/// Skeletron Prime defeated bit.
pub const MECH_SKELETRON_PRIME_MASK: u8 = 1 << 2;
/// All three mechanical bosses defeated.
pub const ALL_MECHS_MASK: u8 = MECH_DESTROYER_MASK | MECH_TWINS_MASK | MECH_SKELETRON_PRIME_MASK;

/// A mechanical boss dusk warning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MechWarning {
    /// The Destroyer.
    Destroyer,
    /// The Twins.
    Twins,
    /// Skeletron Prime.
    SkeletronPrime,
}

impl MechWarning {
    /// Every mechanical boss warning in bit order.
    pub const ALL: [Self; 3] = [Self::Destroyer, Self::Twins, Self::SkeletronPrime];

    /// Bit mask of this mechanical boss.
    pub const fn mask(self) -> u8 {
        match self {
            Self::Destroyer => MECH_DESTROYER_MASK,
            Self::Twins => MECH_TWINS_MASK,
            Self::SkeletronPrime => MECH_SKELETRON_PRIME_MASK,
        }
    }

    /// Human-readable name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Destroyer => "The Destroyer",
            Self::Twins => "The Twins",
            Self::SkeletronPrime => "Skeletron Prime",
        }
    }
}

/// Roll the 10% dusk mechanical boss warning.
///
/// Returns `None` when no altar has been smashed or all three mechanical
/// bosses are already defeated in `mech_downed_mask`. Otherwise there is a
/// 10% chance to return one uniformly chosen undefeated mechanical boss.
pub fn roll_dusk_mech_warning(
    mech_downed_mask: u8,
    altar_smashed: bool,
    rng: &mut HardmodeRng,
) -> Option<MechWarning> {
    if !altar_smashed {
        return None;
    }
    let mask = mech_downed_mask & ALL_MECHS_MASK;
    if mask == ALL_MECHS_MASK {
        return None;
    }
    if rng.range_u32(10) != 0 {
        return None;
    }
    let mut available = [MechWarning::Destroyer; 3];
    let mut len = 0usize;
    for warning in MechWarning::ALL {
        if mask & warning.mask() == 0 {
            available[len] = warning;
            len += 1;
        }
    }
    if len == 0 {
        return None;
    }
    let index = rng.range_u32(len as u32) as usize;
    available.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled_world(width: usize, height: usize, raw: u16) -> WorldTiles {
        let mut world = WorldTiles::new(width, height);
        let id = tile(raw);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                world.set_tile(IVec2::new(x, y), id);
            }
        }
        world
    }

    fn set_raw(world: &mut WorldTiles, x: i32, y: i32, raw: u16) {
        world.set_tile(IVec2::new(x, y), tile(raw));
    }

    fn raw_at(world: &WorldTiles, x: i32, y: i32) -> Option<u16> {
        raw_tile(world, IVec2::new(x, y))
    }

    fn count_raw(world: &WorldTiles, raw: u16) -> u32 {
        count_tile(world, raw)
    }

    #[test]
    fn rng_is_deterministic_and_seed_sensitive() {
        let mut a = HardmodeRng::new(123456789);
        let mut b = HardmodeRng::new(123456789);
        let mut c = HardmodeRng::new(987654321);
        let mut same = true;
        let mut differ = false;
        for _ in 0..32 {
            let x = a.next_u64();
            let y = b.next_u64();
            let z = c.next_u64();
            same &= x == y;
            differ |= x != z;
        }
        assert!(same);
        assert!(differ);
        assert_eq!(HardmodeRng::new(5).range_u32(0), 0);
        assert_eq!(HardmodeRng::new(5).range_i32(4, 4), 4);
        assert!(!HardmodeRng::new(5).chance(0, 10));
    }

    #[test]
    fn v_stripe_hallow_and_corruption_cover_all_materials() {
        let mut world = filled_world(60, 40, TILE_STONE);
        let rows = [
            TILE_GRASS,
            TILE_SAND,
            TILE_ICE,
            TILE_HARDENED_SAND,
            TILE_SANDSTONE,
            TILE_JUNGLE_GRASS,
        ];
        for (offset, raw) in rows.iter().enumerate() {
            let y = 18 + offset as i32;
            for x in 0..60 {
                set_raw(&mut world, x, y, *raw);
            }
        }
        let original = world.clone();
        let mut rng = HardmodeRng::new(42);
        let report = trigger_hardmode_v_stripe(&mut world, false, true, &mut rng);
        assert!(report.converted > 0);
        assert_eq!(
            report.converted,
            report.hallow_converted + report.evil_converted
        );
        assert!(report.hallow_converted > 0);
        assert!(report.evil_converted > 0);

        let expected_hallow = [
            TILE_PEARLSTONE,
            TILE_HALLOW_GRASS,
            TILE_PEARL_SAND,
            TILE_HALLOW_ICE,
            TILE_HALLOW_HARDENED_SAND,
            TILE_HALLOW_SANDSTONE,
        ];
        let expected_evil = [
            TILE_EBONSTONE,
            TILE_CORRUPT_GRASS,
            TILE_EBON_SAND,
            TILE_CORRUPT_ICE,
            TILE_CORRUPT_HARDENED_SAND,
            TILE_CORRUPT_SANDSTONE,
            TILE_CORRUPT_JUNGLE_GRASS,
        ];
        for raw in expected_hallow {
            assert!(count_raw(&world, raw) > 0, "missing hallow tile {raw}");
        }
        for raw in expected_evil {
            assert!(count_raw(&world, raw) > 0, "missing corrupt tile {raw}");
        }
        assert_eq!(count_raw(&world, TILE_CRIMSTONE), 0);
        assert_eq!(count_raw(&world, TILE_CRIMSON_GRASS), 0);

        let mut converted = 0;
        for y in 0..40 {
            for x in 0..60 {
                let pos = IVec2::new(x, y);
                let before = original.get(pos).and_then(|c| c.active).map(TileId::get);
                let after = raw_at(&world, x, y);
                if before == after {
                    continue;
                }
                converted += 1;
                let after_raw = after.expect("converted tile exists");
                if x < 30 {
                    assert!(
                        matches!(
                            after_raw,
                            TILE_EBONSTONE
                                | TILE_CORRUPT_GRASS
                                | TILE_EBON_SAND
                                | TILE_CORRUPT_ICE
                                | TILE_CORRUPT_HARDENED_SAND
                                | TILE_CORRUPT_SANDSTONE
                                | TILE_CORRUPT_JUNGLE_GRASS
                        ),
                        "left side converted to {after_raw}"
                    );
                } else {
                    assert!(
                        matches!(
                            after_raw,
                            TILE_PEARLSTONE
                                | TILE_HALLOW_GRASS
                                | TILE_PEARL_SAND
                                | TILE_HALLOW_ICE
                                | TILE_HALLOW_HARDENED_SAND
                                | TILE_HALLOW_SANDSTONE
                        ),
                        "right side converted to {after_raw}"
                    );
                }
            }
        }
        assert_eq!(converted, report.converted);

        let mut deterministic = original;
        let report_again =
            trigger_hardmode_v_stripe(&mut deterministic, false, true, &mut HardmodeRng::new(42));
        assert_eq!(report, report_again);
        assert_eq!(world, deterministic);
    }

    #[test]
    fn v_stripe_crimson_and_swapped_hallow_side() {
        let mut world = filled_world(60, 40, TILE_STONE);
        for y in 18..24 {
            for x in 0..60 {
                set_raw(&mut world, x, y, TILE_JUNGLE_GRASS);
            }
        }
        let mut rng = HardmodeRng::new(7);
        let report = trigger_hardmode_v_stripe(&mut world, true, false, &mut rng);
        assert!(report.converted > 0);
        assert!(count_raw(&world, TILE_CRIMSTONE) > 0);
        assert!(count_raw(&world, TILE_CRIMSON_JUNGLE_GRASS) > 0);
        assert!(count_raw(&world, TILE_PEARLSTONE) > 0);
        assert_eq!(count_raw(&world, TILE_EBONSTONE), 0);
        assert_eq!(count_raw(&world, TILE_CORRUPT_JUNGLE_GRASS), 0);
        for y in 0..40 {
            for x in 0..60 {
                let Some(raw) = raw_at(&world, x, y) else {
                    continue;
                };
                if x < 30 {
                    assert!(
                        !matches!(
                            raw,
                            TILE_CRIMSTONE | TILE_CRIMSON_GRASS | TILE_CRIMSON_JUNGLE_GRASS
                        ),
                        "crimson spread to hallow side at ({x},{y})"
                    );
                } else {
                    assert!(
                        !matches!(
                            raw,
                            TILE_PEARLSTONE
                                | TILE_HALLOW_GRASS
                                | TILE_PEARL_SAND
                                | TILE_HALLOW_ICE
                                | TILE_HALLOW_HARDENED_SAND
                                | TILE_HALLOW_SANDSTONE
                        ),
                        "hallow spread to crimson side at ({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn altars_pick_tiers_and_diminish_after_three() {
        let mut world = filled_world(80, 100, TILE_STONE);
        let mut state = HardmodeOreState::new();
        let mut rng = HardmodeRng::new(99);
        let mut reports = Vec::new();
        for _ in 0..6 {
            reports.push(smash_altar(&mut world, &mut state, 20, 90, &mut rng));
        }
        assert_eq!(state.altars_smashed, 6);
        assert_eq!(reports[0].tier, AltarOreTier::Tier1);
        assert_eq!(reports[1].tier, AltarOreTier::Tier2);
        assert_eq!(reports[2].tier, AltarOreTier::Tier3);
        assert_eq!(reports[3].tier, AltarOreTier::Tier1);
        assert_eq!(reports[4].tier, AltarOreTier::Tier2);
        assert_eq!(reports[5].tier, AltarOreTier::Tier3);
        assert!(reports[0].tier_was_new);
        assert!(reports[1].tier_was_new);
        assert!(reports[2].tier_was_new);
        assert!(!reports[3].tier_was_new);
        assert_eq!(
            state.tier1_ore,
            Some(reports[0].ore),
            "later tier-1 altars reuse selected ore"
        );
        assert_eq!(reports[3].ore, reports[0].ore);
        assert_eq!(reports[4].ore, reports[1].ore);
        assert_eq!(reports[5].ore, reports[2].ore);
        assert_eq!(reports[0].cycle, 0);
        assert_eq!(reports[3].cycle, 1);
        assert_eq!(reports[0].vein_count, ALTAR_BASE_VEINS);
        assert_eq!(reports[3].vein_count, ALTAR_BASE_VEINS / 2);
        assert!(reports[3].vein_count < reports[0].vein_count);
        assert_eq!(state.cycle(), 1);
        let total_placed: u32 = reports.iter().map(|r| r.tiles_placed).sum();
        assert!(total_placed > 0);
        let ore_tiles: u32 = [
            TILE_COBALT,
            TILE_PALLADIUM,
            TILE_MYTHRIL,
            TILE_ORICHALCUM,
            TILE_ADAMANTITE,
            TILE_TITANIUM,
        ]
        .iter()
        .map(|raw| count_raw(&world, *raw))
        .sum();
        assert_eq!(ore_tiles, total_placed);
        assert_eq!(count_raw(&world, TILE_STONE) + total_placed, 80 * 100);
    }

    #[test]
    fn altar_ores_follow_depth_bands() {
        let width = 80;
        let height = 100;
        let mut tier1_world = filled_world(width, height, TILE_STONE);
        let mut state = HardmodeOreState::new();
        let mut rng = HardmodeRng::new(11);
        let first = smash_altar(&mut tier1_world, &mut state, 20, 90, &mut rng);
        assert_eq!(first.tier, AltarOreTier::Tier1);
        assert!(first.tiles_placed > 0);
        let (t1_min, t1_max) = tier_depth_range(AltarOreTier::Tier1, 20, 90);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                if raw_at(&tier1_world, x, y) == Some(first.ore.raw_tile_id()) {
                    assert!((t1_min..t1_max).contains(&y), "tier1 ore at y={y}");
                }
            }
        }

        let mut tier2_world = filled_world(width, height, TILE_STONE);
        let mut state2 = HardmodeOreState::new();
        let mut rng2 = HardmodeRng::new(12);
        let _ = smash_altar(&mut tier2_world, &mut state2, 20, 90, &mut rng2);
        let second = smash_altar(&mut tier2_world, &mut state2, 20, 90, &mut rng2);
        assert_eq!(second.tier, AltarOreTier::Tier2);
        let (t2_min, t2_max) = tier_depth_range(AltarOreTier::Tier2, 20, 90);
        assert!(t2_min >= t1_max);
        assert!(second.tiles_placed > 0);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                if raw_at(&tier2_world, x, y) == Some(second.ore.raw_tile_id()) {
                    assert!((t2_min..t2_max).contains(&y), "tier2 ore at y={y}");
                }
            }
        }

        let mut tier3_world = filled_world(width, height, TILE_STONE);
        let mut state3 = HardmodeOreState::new();
        let mut rng3 = HardmodeRng::new(13);
        let _ = smash_altar(&mut tier3_world, &mut state3, 20, 90, &mut rng3);
        let _ = smash_altar(&mut tier3_world, &mut state3, 20, 90, &mut rng3);
        let third = smash_altar(&mut tier3_world, &mut state3, 20, 90, &mut rng3);
        assert_eq!(third.tier, AltarOreTier::Tier3);
        let (t3_min, t3_max) = tier_depth_range(AltarOreTier::Tier3, 20, 90);
        assert!(t3_min >= t2_max);
        assert_eq!(t3_max, 90);
        assert!(third.tiles_placed > 0);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                if raw_at(&tier3_world, x, y) == Some(third.ore.raw_tile_id()) {
                    assert!((t3_min..t3_max).contains(&y), "tier3 ore at y={y}");
                }
            }
        }
    }

    #[test]
    fn biome_spread_respects_three_tile_radius() {
        let mut saw_radius_three = false;
        for seed in 0..32 {
            let mut world = filled_world(21, 21, TILE_STONE);
            set_raw(&mut world, 10, 10, TILE_CORRUPT_GRASS);
            let mut rng = HardmodeRng::new(seed);
            let report = step_biome_spread(&mut world, false, &mut rng);
            assert!(report.converted > 0, "seed {seed} converted nothing");
            assert_eq!(report.converted, report.corrupt_converted);
            let mut max_radius = 0;
            for y in 0..21 {
                for x in 0..21 {
                    if raw_at(&world, x, y) == Some(TILE_EBONSTONE) {
                        let radius = (x - 10).abs().max((y - 10).abs());
                        assert!(radius <= 3, "converted outside 3-tile radius: {radius}");
                        max_radius = max_radius.max(radius);
                    }
                }
            }
            saw_radius_three |= max_radius == 3;
        }
        assert!(saw_radius_three, "radius-3 ring was never reached");
    }

    #[test]
    fn sunflower_blocks_surface_grass_spread_within_two_tiles() {
        let mut blocked = filled_world(15, 15, TILE_STONE);
        set_raw(&mut blocked, 4, 7, TILE_CORRUPT_GRASS);
        set_raw(&mut blocked, 6, 7, TILE_GRASS);
        set_raw(&mut blocked, 7, 7, TILE_SUNFLOWER);
        set_raw(&mut blocked, 8, 7, TILE_GRASS);

        let mut control = blocked.clone();
        set_raw(&mut control, 7, 7, TILE_STONE);

        for _ in 0..12 {
            let mut rng_a = HardmodeRng::new(1234);
            let mut rng_b = HardmodeRng::new(1234);
            let _ = step_biome_spread(&mut blocked, false, &mut rng_a);
            let _ = step_biome_spread(&mut control, false, &mut rng_b);
        }
        assert_eq!(raw_at(&blocked, 6, 7), Some(TILE_GRASS));
        assert_eq!(raw_at(&blocked, 8, 7), Some(TILE_GRASS));
        assert_eq!(raw_at(&control, 6, 7), Some(TILE_CORRUPT_GRASS));
        assert_eq!(raw_at(&blocked, 7, 7), Some(TILE_SUNFLOWER));

        let mut far = filled_world(15, 15, TILE_STONE);
        set_raw(&mut far, 4, 7, TILE_CORRUPT_GRASS);
        set_raw(&mut far, 6, 7, TILE_GRASS);
        set_raw(&mut far, 9, 7, TILE_SUNFLOWER);
        for _ in 0..12 {
            let mut rng = HardmodeRng::new(1234);
            let _ = step_biome_spread(&mut far, false, &mut rng);
        }
        assert_eq!(raw_at(&far, 6, 7), Some(TILE_CORRUPT_GRASS));
    }

    #[test]
    fn plantera_halves_biome_spread_speed() {
        assert_eq!(spread_probability(false), (1, 2));
        assert_eq!(spread_probability(true), (1, 4));

        let base = {
            let mut world = filled_world(31, 31, TILE_STONE);
            set_raw(&mut world, 15, 15, TILE_CRIMSON_GRASS);
            world
        };
        let mut normal = base.clone();
        let mut slowed = base;
        let normal_report = step_biome_spread(&mut normal, false, &mut HardmodeRng::new(777));
        let slowed_report = step_biome_spread(&mut slowed, true, &mut HardmodeRng::new(777));
        assert!(normal_report.converted > 0);
        assert!(slowed_report.converted > 0);
        assert!(slowed_report.converted < normal_report.converted);
        assert_eq!(normal_report.crimson_converted, normal_report.converted);
        assert_eq!(slowed_report.crimson_converted, slowed_report.converted);
    }

    #[test]
    fn clentaminator_green_cleanses_back_to_purity_in_a_cone() {
        let mut world = filled_world(40, 21, TILE_STONE);
        let y = 10;
        let origin_x = 4;
        let corrupted = [
            (6, TILE_EBONSTONE, TILE_STONE),
            (7, TILE_CORRUPT_GRASS, TILE_GRASS),
            (8, TILE_EBON_SAND, TILE_SAND),
            (9, TILE_CORRUPT_ICE, TILE_ICE),
            (10, TILE_CORRUPT_HARDENED_SAND, TILE_HARDENED_SAND),
            (11, TILE_CORRUPT_SANDSTONE, TILE_SANDSTONE),
            (12, TILE_CORRUPT_JUNGLE_GRASS, TILE_JUNGLE_GRASS),
            (13, TILE_CRIMSTONE, TILE_STONE),
            (14, TILE_CRIMSON_GRASS, TILE_GRASS),
            (15, TILE_PEARLSTONE, TILE_STONE),
            (16, TILE_HALLOW_GRASS, TILE_GRASS),
        ];
        for &(x, raw, _) in &corrupted {
            set_raw(&mut world, x, y, raw);
        }
        let behind_origin_x = 2;
        set_raw(&mut world, behind_origin_x, y, TILE_EBONSTONE);
        // Outside the 30-degree cone: (dx=2, dy=2) has a 45-degree angle.
        set_raw(&mut world, origin_x + 2, y + 2, TILE_EBONSTONE);

        let report = apply_clentaminator_cone(
            &mut world,
            IVec2::new(origin_x, y),
            IVec2::new(1, 0),
            ClentaminatorSolution::Green,
            20,
        );
        assert!(report.converted >= corrupted.len() as u32);
        for &(x, _, expected) in &corrupted {
            assert_eq!(
                raw_at(&world, x, y),
                Some(expected),
                "tile at x={x} was not cleansed"
            );
        }
        assert_eq!(raw_at(&world, behind_origin_x, y), Some(TILE_EBONSTONE));
        assert_eq!(raw_at(&world, origin_x + 2, y + 2), Some(TILE_EBONSTONE));
    }

    #[test]
    fn clentaminator_each_solution_converts_its_theme() {
        let mut blue = filled_world(9, 9, TILE_STONE);
        set_raw(&mut blue, 4, 4, TILE_GRASS);
        let blue_report = apply_clentaminator_cone(
            &mut blue,
            IVec2::new(4, 4),
            IVec2::new(1, 0),
            ClentaminatorSolution::Blue,
            4,
        );
        assert!(blue_report.converted >= 2);
        assert_eq!(raw_at(&blue, 4, 4), Some(TILE_HALLOW_GRASS));
        assert_eq!(raw_at(&blue, 7, 4), Some(TILE_PEARLSTONE));

        let mut purple = filled_world(9, 9, TILE_STONE);
        set_raw(&mut purple, 4, 4, TILE_JUNGLE_GRASS);
        let _ = apply_clentaminator_cone(
            &mut purple,
            IVec2::new(4, 4),
            IVec2::new(1, 0),
            ClentaminatorSolution::Purple,
            4,
        );
        assert_eq!(raw_at(&purple, 4, 4), Some(TILE_CORRUPT_JUNGLE_GRASS));
        assert_eq!(raw_at(&purple, 7, 4), Some(TILE_EBONSTONE));

        let mut red = filled_world(9, 9, TILE_STONE);
        let _ = apply_clentaminator_cone(
            &mut red,
            IVec2::new(4, 4),
            IVec2::new(1, 0),
            ClentaminatorSolution::Red,
            4,
        );
        assert_eq!(raw_at(&red, 7, 4), Some(TILE_CRIMSTONE));

        let mut dark_blue = filled_world(9, 9, TILE_MUD);
        set_raw(&mut dark_blue, 4, 4, TILE_JUNGLE_GRASS);
        let _ = apply_clentaminator_cone(
            &mut dark_blue,
            IVec2::new(4, 4),
            IVec2::new(1, 0),
            ClentaminatorSolution::DarkBlue,
            4,
        );
        assert_eq!(raw_at(&dark_blue, 4, 4), Some(TILE_MUSHROOM_GRASS));
        assert_eq!(raw_at(&dark_blue, 6, 4), Some(TILE_MUSHROOM_GRASS));

        let mut yellow = filled_world(9, 9, TILE_DIRT);
        set_raw(&mut yellow, 4, 4, TILE_STONE);
        let _ = apply_clentaminator_cone(
            &mut yellow,
            IVec2::new(4, 4),
            IVec2::new(1, 0),
            ClentaminatorSolution::Yellow,
            4,
        );
        assert_eq!(raw_at(&yellow, 4, 4), Some(TILE_SANDSTONE));
        assert_eq!(raw_at(&yellow, 6, 4), Some(TILE_SAND));

        let mut white = filled_world(9, 9, TILE_DIRT);
        set_raw(&mut white, 4, 4, TILE_CORRUPT_ICE);
        set_raw(&mut white, 5, 4, TILE_EBONSTONE);
        let _ = apply_clentaminator_cone(
            &mut white,
            IVec2::new(4, 4),
            IVec2::new(1, 0),
            ClentaminatorSolution::White,
            4,
        );
        assert_eq!(raw_at(&white, 4, 4), Some(TILE_ICE));
        assert_eq!(raw_at(&white, 5, 4), Some(TILE_ICE));
        assert_eq!(raw_at(&white, 6, 4), Some(TILE_SNOW));
    }

    #[test]
    fn jungle_growth_gates_fruit_and_bulbs_by_mechs() {
        let build = || {
            let mut world = filled_world(40, 60, TILE_STONE);
            for y in 20..50 {
                for x in 0..40 {
                    set_raw(&mut world, x, y, TILE_MUD);
                }
            }
            for y in 30..40 {
                for x in 4..36 {
                    set_raw(&mut world, x, y, TILE_JUNGLE_GRASS);
                }
            }
            world
        };

        let mut zero = build();
        let zero_report =
            try_grow_jungle_hardmode(&mut zero, 10, 50, 0, &mut HardmodeRng::new(101));
        assert!(zero_report.chlorophyte_seeded > 0);
        assert_eq!(zero_report.life_fruits, 0);
        assert_eq!(zero_report.plantera_bulbs, 0);
        assert_eq!(count_raw(&zero, TILE_LIFE_FRUIT), 0);
        assert_eq!(count_raw(&zero, TILE_PLANTERA_BULB), 0);

        let mut one = build();
        let one_report = try_grow_jungle_hardmode(&mut one, 10, 50, 1, &mut HardmodeRng::new(102));
        assert!(one_report.life_fruits > 0);
        assert_eq!(one_report.plantera_bulbs, 0);
        assert!(count_raw(&one, TILE_LIFE_FRUIT) > 0);
        assert_eq!(count_raw(&one, TILE_PLANTERA_BULB), 0);

        let mut three = build();
        let three_report =
            try_grow_jungle_hardmode(&mut three, 10, 50, 3, &mut HardmodeRng::new(103));
        assert!(three_report.life_fruits > 0);
        assert!(three_report.plantera_bulbs > 0);
        assert!(count_raw(&three, TILE_LIFE_FRUIT) > 0);
        assert!(count_raw(&three, TILE_PLANTERA_BULB) > 0);
    }

    #[test]
    fn jungle_chlorophyte_seeds_and_spreads_slowly_in_mud() {
        let mut world = filled_world(15, 15, TILE_MUD);
        let first = try_grow_jungle_hardmode(&mut world, 0, 15, 0, &mut HardmodeRng::new(55));
        assert!(first.chlorophyte_seeded >= 3);
        let initial = count_raw(&world, TILE_CHLOROPHYTE);
        assert_eq!(initial, first.chlorophyte_seeded);

        let mut rng = HardmodeRng::new(56);
        let spread = try_grow_jungle_hardmode(&mut world, 0, 15, 0, &mut rng);
        assert!(spread.chlorophyte_spread > 0);
        assert!(spread.chlorophyte_spread <= MAX_CHLOROPHYTE_SPREAD_PER_CALL);
        assert_eq!(
            count_raw(&world, TILE_CHLOROPHYTE),
            initial + spread.chlorophyte_spread
        );

        let mut total_growth = 0;
        for _ in 0..20 {
            let r = try_grow_jungle_hardmode(&mut world, 0, 15, 0, &mut rng);
            total_growth += r.chlorophyte_spread;
        }
        assert!(total_growth > 0);
        assert!(count_raw(&world, TILE_CHLOROPHYTE) < 15 * 15);
    }

    #[test]
    fn jungle_growth_is_deterministic() {
        let build = || {
            let mut world = filled_world(30, 45, TILE_STONE);
            for y in 15..40 {
                for x in 0..30 {
                    set_raw(&mut world, x, y, TILE_MUD);
                }
            }
            for y in 25..35 {
                for x in 2..28 {
                    set_raw(&mut world, x, y, TILE_JUNGLE_GRASS);
                }
            }
            world
        };
        let mut a = build();
        let mut b = build();
        let report_a = try_grow_jungle_hardmode(&mut a, 5, 40, 3, &mut HardmodeRng::new(2024));
        let report_b = try_grow_jungle_hardmode(&mut b, 5, 40, 3, &mut HardmodeRng::new(2024));
        assert_eq!(report_a, report_b);
        assert_eq!(a, b);
    }

    #[test]
    fn dusk_mech_warning_gates_and_rolls_ten_percent() {
        for seed in 0..500 {
            assert_eq!(
                roll_dusk_mech_warning(0, false, &mut HardmodeRng::new(seed)),
                None
            );
        }
        for seed in 0..500 {
            assert_eq!(
                roll_dusk_mech_warning(ALL_MECHS_MASK, true, &mut HardmodeRng::new(seed)),
                None
            );
        }

        let mut warnings = 0;
        let mut destroyer = false;
        let mut twins = false;
        let mut prime = false;
        for seed in 0..10_000 {
            let result = roll_dusk_mech_warning(0, true, &mut HardmodeRng::new(seed));
            if let Some(warning) = result {
                warnings += 1;
                match warning {
                    MechWarning::Destroyer => destroyer = true,
                    MechWarning::Twins => twins = true,
                    MechWarning::SkeletronPrime => prime = true,
                }
            }
        }
        assert!(warnings > 800 && warnings < 1200, "warnings={warnings}");
        assert!(destroyer && twins && prime);

        for seed in 0..2_000 {
            if let Some(warning) =
                roll_dusk_mech_warning(MECH_DESTROYER_MASK, true, &mut HardmodeRng::new(seed))
            {
                assert_ne!(warning, MechWarning::Destroyer);
            }
        }

        assert_eq!(
            roll_dusk_mech_warning(0, true, &mut HardmodeRng::new(12345)),
            roll_dusk_mech_warning(0, true, &mut HardmodeRng::new(12345))
        );
    }
}
