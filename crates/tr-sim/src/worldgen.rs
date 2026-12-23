//! Deterministic, clean-room multi-pass world generation.
//!
//! The generator is intentionally self-contained and runs in a fixed pass
//! order from a single seed. Every pass derives its own stream from that seed
//! so changing one pass does not perturb another.

use crate::structures::{PlacedChest, StructureKind, StructurePlacement};
use crate::tiles::{LiquidKind, WorldTiles};
use alloc::vec::Vec;
use tr_core::{IVec2, Rect, TileId, WallId};

// ---------------------------------------------------------------------------
// Public configuration and output types
// ---------------------------------------------------------------------------

/// Vanilla-compatible world dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorldSize {
    /// Small world, 4200 by 1200 tiles.
    Small,
    /// Medium world, 6400 by 1800 tiles.
    Medium,
    /// Large world, 8400 by 2400 tiles.
    Large,
    /// Explicit dimensions, useful for fast tests.
    Custom {
        /// Grid width in tiles.
        width: u32,
        /// Grid height in tiles.
        height: u32,
    },
}

impl WorldSize {
    /// Small world width in tiles.
    pub const SMALL_WIDTH: u32 = 4200;
    /// Small world height in tiles.
    pub const SMALL_HEIGHT: u32 = 1200;
    /// Medium world width in tiles.
    pub const MEDIUM_WIDTH: u32 = 6400;
    /// Medium world height in tiles.
    pub const MEDIUM_HEIGHT: u32 = 1800;
    /// Large world width in tiles.
    pub const LARGE_WIDTH: u32 = 8400;
    /// Large world height in tiles.
    pub const LARGE_HEIGHT: u32 = 2400;

    /// Return `(width, height)` in tiles.
    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Small => (Self::SMALL_WIDTH, Self::SMALL_HEIGHT),
            Self::Medium => (Self::MEDIUM_WIDTH, Self::MEDIUM_HEIGHT),
            Self::Large => (Self::LARGE_WIDTH, Self::LARGE_HEIGHT),
            Self::Custom { width, height } => (width, height),
        }
    }

    /// Return the grid width in tiles.
    pub const fn width(self) -> u32 {
        self.dimensions().0
    }

    /// Return the grid height in tiles.
    pub const fn height(self) -> u32 {
        self.dimensions().1
    }
}

/// Which evil biome is generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EvilKind {
    /// Corruption: ebonstone and corrupt grass.
    Corruption,
    /// Crimson: crimstone and crimson grass.
    Crimson,
}

/// Inputs for a world generation run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorldGenConfig {
    /// Deterministic master seed.
    pub seed: u64,
    /// World dimensions.
    pub size: WorldSize,
    /// Evil biome variant.
    pub evil: EvilKind,
}

impl WorldGenConfig {
    /// Construct a generation configuration.
    pub const fn new(seed: u64, size: WorldSize, evil: EvilKind) -> Self {
        Self { seed, size, evil }
    }
}

/// Generated tile grid plus its key landmark coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedWorld {
    /// Mutable tile grid populated by all generation passes.
    pub tiles: WorldTiles,
    /// Safe, grounded spawn tile coordinate.
    pub spawn: IVec2,
    /// Nominal surface layer row.
    pub surface_y: i32,
    /// Nominal rock/cavern layer row.
    pub rock_y: i32,
    /// Nominal underworld layer row.
    pub underworld_y: i32,
    /// Dungeon side: `-1` for left, `1` for right.
    pub dungeon_side: i8,
    /// Evil biome that was generated.
    pub evil: EvilKind,
    /// Master seed used for this world.
    pub seed: u64,
    /// Vanilla structures placed during world generation.
    pub structures: Vec<StructurePlacement>,
}

impl GeneratedWorld {
    /// Number of structures placed while generating this world.
    pub fn structure_count(&self) -> usize {
        self.structures.len()
    }

    /// Number of placed structures of a particular family.
    pub fn structure_count_of(&self, kind: StructureKind) -> usize {
        self.structures
            .iter()
            .filter(|placement| placement.kind == kind)
            .count()
    }

    /// All loot chests placed by generated structures.
    pub fn placed_chests(&self) -> Vec<&PlacedChest> {
        self.structures
            .iter()
            .flat_map(|placement| placement.chests.iter())
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Deterministic PRNG and smooth value noise
// ---------------------------------------------------------------------------

/// SplitMix64 pseudo-random number generator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldRng {
    state: u64,
}

impl WorldRng {
    /// Create a deterministic stream from `seed`.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Return the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix64(self.state)
    }

    /// Return a uniform float in `[0, 1)`.
    pub fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        bits as f32 * (1.0 / 16_777_216.0)
    }

    /// Return a uniform integer in `[min, max)`.
    ///
    /// If `max <= min`, returns `min`.
    pub fn range_i32(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        let span = (i64::from(max) - i64::from(min)) as u64;
        let offset = self.next_u64() % span;
        (i64::from(min) + offset as i64) as i32
    }

    /// Return `true` with the given probability.
    pub fn chance(&mut self, probability: f32) -> bool {
        if probability <= 0.0 {
            return false;
        }
        if probability >= 1.0 {
            return true;
        }
        self.next_f32() < probability
    }
}

fn mix64(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn hash_2d(seed: u64, x: i64, y: i64) -> u64 {
    let mut hash = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    hash = mix64(hash);
    hash
}

fn hash_lattice(seed: u64, x: i64, y: i64) -> f32 {
    let hash = hash_2d(seed, x, y);
    let unit = ((hash >> 40) as u32) as f32 * (1.0 / 16_777_216.0);
    unit * 2.0 - 1.0
}

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if (truncated as f32) > value {
        truncated - 1
    } else {
        truncated
    }
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Smooth lattice value noise returning values in `[-1, 1]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueNoise {
    seed: u64,
}

impl ValueNoise {
    /// Create a noise field from `seed`.
    pub const fn new(seed: u64) -> Self {
        Self { seed }
    }

    /// Sample smooth 1D value noise at `x`.
    pub fn sample_1d(&self, x: f32) -> f32 {
        let ix = floor_to_i32(x);
        let frac = x - ix as f32;
        let a = hash_lattice(self.seed, i64::from(ix), 0);
        let b = hash_lattice(self.seed, i64::from(ix) + 1, 0);
        let t = smoothstep(frac);
        a + (b - a) * t
    }

    /// Sample smooth 2D value noise at `(x, y)`.
    pub fn sample_2d(&self, x: f32, y: f32) -> f32 {
        let ix = floor_to_i32(x);
        let iy = floor_to_i32(y);
        let fx = smoothstep(x - ix as f32);
        let fy = smoothstep(y - iy as f32);
        let x0 = i64::from(ix);
        let y0 = i64::from(iy);
        let a = hash_lattice(self.seed, x0, y0);
        let b = hash_lattice(self.seed, x0 + 1, y0);
        let c = hash_lattice(self.seed, x0, y0 + 1);
        let d = hash_lattice(self.seed, x0 + 1, y0 + 1);
        let top = a + (b - a) * fx;
        let bottom = c + (d - c) * fx;
        top + (bottom - top) * fy
    }
}

// ---------------------------------------------------------------------------
// Tile and wall IDs (public Terraria 1.4 format IDs)
// ---------------------------------------------------------------------------

const fn make_tile(id: u16) -> TileId {
    match TileId::new(id) {
        Ok(tile) => tile,
        Err(_) => panic!("invalid tile ID"),
    }
}

const fn make_wall(id: u16) -> WallId {
    match WallId::new(id) {
        Ok(wall) => wall,
        Err(_) => panic!("invalid wall ID"),
    }
}

const TID_DIRT: TileId = make_tile(0);
const TID_STONE: TileId = make_tile(1);
const TID_GRASS: TileId = make_tile(2);
const TID_IRON_ORE: TileId = make_tile(6);
const TID_COPPER_ORE: TileId = make_tile(7);
const TID_GOLD_ORE: TileId = make_tile(8);
const TID_SILVER_ORE: TileId = make_tile(9);
const TID_CORRUPT_GRASS: TileId = make_tile(23);
const TID_EBONSTONE: TileId = make_tile(24);
const TID_CRIMSON_GRASS: TileId = make_tile(25);
const TID_CRIMSTONE: TileId = make_tile(26);
const TID_SAND: TileId = make_tile(28);
const TID_ASH: TileId = make_tile(31);
const TID_OBSIDIAN: TileId = make_tile(32);
const TID_MUD: TileId = make_tile(34);
const TID_JUNGLE_GRASS: TileId = make_tile(35);
const TID_GRAY_BRICK: TileId = make_tile(37);
const TID_SNOW_BLOCK: TileId = make_tile(147);
const TID_ICE_BLOCK: TileId = make_tile(148);
const TID_SANDSTONE: TileId = make_tile(151);
const TID_WOOD: TileId = make_tile(30);

const WID_STONE: WallId = make_wall(1);
const WID_DIRT: WallId = make_wall(2);
const WID_WOOD: WallId = make_wall(4);

// ---------------------------------------------------------------------------
// Layout helpers
// ---------------------------------------------------------------------------

const TERRAIN_SEED: u64 = 0x51A7_3F21_9C4D_0011;
const BIOME_SEED: u64 = 0xA83D_1F5E_6B29_0022;
const CAVE_SEED: u64 = 0xC41B_7D92_55EF_0033;
const CAVE_DETAIL_SEED: u64 = 0x1D6F_2B8A_7C31_0044;
const TUNNEL_SEED: u64 = 0x7E2C_91A4_0B5F_0055;
const POCKET_SEED: u64 = 0x3B9A_C2D1_84E7_0066;
const ORE_SEED: u64 = 0x6F8D_0A17_3C95_0077;
const DUNGEON_SEED: u64 = 0x92C4_5E71_0D3B_0088;
const LANDMARK_SEED: u64 = 0xD5A1_4B83_6F09_0099;
const HOUSE_SEED: u64 = 0x4C8E_137A_B6D2_00AA;
const ISLAND_STRUCT_SEED: u64 = 0x1A2B_3C4D_5E6F_00D1;
const TREE_STRUCT_SEED: u64 = 0x2B3C_4D5E_6F70_00D2;
const DUNGEON_STRUCT_SEED: u64 = 0x3C4D_5E6F_7081_00D3;
const TEMPLE_STRUCT_SEED: u64 = 0x4D5E_6F70_8192_00D4;
const AETHER_STRUCT_SEED: u64 = 0x5E6F_7081_92A3_00D5;
const PYRAMID_STRUCT_SEED: u64 = 0x6F70_8192_A3B4_00D6;
const CABIN_STRUCT_SEED: u64 = 0x7081_92A3_B4C5_00D7;
const RUIN_STRUCT_SEED: u64 = 0x8192_A3B4_C5D6_00D8;

const TAG_TERRAIN_VARIANT: u64 = 0x1357_9BDF_2468_ACE1;
const TAG_SNOW: u64 = 0x2468_ACE0_1357_9BDF;
const TAG_DESERT: u64 = 0x9BDF_1357_ACE0_2468;
const TAG_JUNGLE: u64 = 0xACE0_2468_9BDF_1357;
const TAG_EVIL: u64 = 0xDF13_57AC_E024_689B;

#[derive(Clone, Copy, Debug)]
struct Layout {
    width: i32,
    height: i32,
    surface_y: i32,
    rock_y: i32,
    underworld_y: i32,
    dirt_depth: i32,
    lava_depth: i32,
}

impl Layout {
    fn new(width: i32, height: i32) -> Self {
        let surface_y = (((i64::from(height) * 30) / 100) as i32).clamp(1, (height / 2).max(1));
        let rock_y = (((i64::from(height) * 45) / 100) as i32)
            .clamp(surface_y + 1, (height * 3 / 4).max(surface_y + 1));
        let underworld_y = (((i64::from(height) * 82) / 100) as i32)
            .clamp(rock_y + 1, (height - 1).max(rock_y + 1));
        let dirt_depth = (height / 30).max(2).min((rock_y - surface_y).max(1));
        let underworld_height = (height - underworld_y).max(1);
        let lava_depth = (height / 48).max(1).min((underworld_height / 3).max(1));
        Self {
            width,
            height,
            surface_y,
            rock_y,
            underworld_y,
            dirt_depth,
            lava_depth,
        }
    }
}

fn clamp_i32(value: i32, min: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

fn clamp_f32(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

fn ocean_width_for(width: i32) -> i32 {
    let scaled = (width as f32 * 0.06) as i32;
    clamp_i32(scaled, 4, 220).min((width / 3).max(1))
}

// ---------------------------------------------------------------------------
// Public entry point and pass orchestration
// ---------------------------------------------------------------------------

/// Generate a complete deterministic world for `config`.
pub fn generate_world(config: WorldGenConfig) -> GeneratedWorld {
    let width_u32 = config.size.width();
    let height_u32 = config.size.height();
    let width = width_u32 as i32;
    let height = height_u32 as i32;
    let mut tiles = WorldTiles::new(width_u32 as usize, height_u32 as usize);
    if width <= 0 || height <= 0 {
        return GeneratedWorld {
            tiles,
            spawn: IVec2::new(0, 0),
            surface_y: 0,
            rock_y: 0,
            underworld_y: 0,
            dungeon_side: 1,
            evil: config.evil,
            seed: config.seed,
            structures: Vec::new(),
        };
    }

    let layout = Layout::new(width, height);
    let dungeon_side = if WorldRng::new(mix64(config.seed ^ DUNGEON_SEED)).next_u64() & 1 == 0 {
        -1
    } else {
        1
    };

    // Pass 1: terrain, layers, oceans, background walls.
    let heights = terrain_pass(&mut tiles, config.seed, layout);
    // Pass 2: snow, desert, jungle, and evil biome patches.
    biomes_pass(
        &mut tiles,
        &heights,
        layout,
        config.seed,
        config.evil,
        dungeon_side,
    );
    // Pass 3: caves, tunnels, grass seeding, and liquid pockets.
    caves_pass(&mut tiles, &heights, layout, config.seed);
    // Pass 4: depth-stratified ore veins.
    ores_pass(&mut tiles, layout, config.seed);
    // Pass 5: spawn clearing.
    let spawn = landmarks_pass(&mut tiles, &heights, layout);
    // Pass 6: vanilla structures, loot chests, and legacy underworld ruins.
    let structures = structures_pass(
        &mut tiles,
        &heights,
        layout,
        config.seed,
        spawn,
        dungeon_side,
    );

    GeneratedWorld {
        tiles,
        spawn,
        surface_y: layout.surface_y,
        rock_y: layout.rock_y,
        underworld_y: layout.underworld_y,
        dungeon_side,
        evil: config.evil,
        seed: config.seed,
        structures,
    }
}

// ---------------------------------------------------------------------------
// Pass 1: terrain, layers, ocean basins
// ---------------------------------------------------------------------------

fn terrain_pass(tiles: &mut WorldTiles, seed: u64, layout: Layout) -> Vec<i32> {
    let width = layout.width;
    let height = layout.height;
    let heights = build_heightmap(layout, seed);
    let ocean_width = ocean_width_for(width);
    let lava_top = height - 1 - layout.lava_depth;

    for x in 0..width {
        let top = heights[x as usize];
        let edge_distance = x.min(width - 1 - x);
        let ocean_zone = edge_distance < ocean_width && top > layout.surface_y;
        for y in 0..height {
            let position = IVec2::new(x, y);
            if y < top {
                if ocean_zone && y >= layout.surface_y {
                    tiles.set_liquid(position, LiquidKind::Water, 255);
                }
                continue;
            }

            let wall = if y < top + layout.dirt_depth && y < layout.rock_y {
                WID_DIRT
            } else {
                WID_STONE
            };
            tiles.set_wall(position, Some(wall));

            if y >= layout.underworld_y {
                if y >= height - 1 {
                    tiles.set_tile(position, TID_ASH);
                } else if y >= lava_top {
                    tiles.set_liquid(position, LiquidKind::Lava, 255);
                } else {
                    tiles.set_tile(position, TID_ASH);
                }
            } else if y == top {
                let surface_tile = if ocean_zone { TID_SAND } else { TID_GRASS };
                tiles.set_tile(position, surface_tile);
            } else if y < top + layout.dirt_depth && y < layout.rock_y {
                let soil = if ocean_zone && y < top + 3 {
                    TID_SAND
                } else {
                    TID_DIRT
                };
                tiles.set_tile(position, soil);
            } else {
                tiles.set_tile(position, TID_STONE);
            }
        }
    }

    heights
}

fn build_heightmap(layout: Layout, seed: u64) -> Vec<i32> {
    let width = layout.width;
    let height = layout.height;
    let mut heights = Vec::with_capacity(width as usize);
    let noise = ValueNoise::new(mix64(seed ^ TERRAIN_SEED ^ TAG_TERRAIN_VARIANT));
    let amplitude = (height as f32 * 0.055).max(2.0);
    let ocean_width = ocean_width_for(width);
    let ocean_depth = ((height as f32 * 0.085) as i32)
        .max(3)
        .min(((layout.rock_y - layout.surface_y) * 3 / 4).max(2));
    let min_height = (layout.surface_y - (height / 4).max(3)).max(2);
    let max_height = (layout.rock_y - (height / 20).max(2))
        .max(min_height + 2)
        .min(height - 2);
    let broad_wavelength = (width as f32 / 7.0).max(12.0);
    let mid_wavelength = (broad_wavelength * 0.37).max(4.0);

    for x in 0..width {
        let xf = x as f32;
        let broad = noise.sample_1d(xf / broad_wavelength);
        let mid = noise.sample_1d(xf / mid_wavelength + 19.7);
        let fine = noise.sample_1d(xf / 7.5 + 103.1);
        let elevation = broad * 0.64 + mid * 0.26 + fine * 0.10;
        let mut height_value = layout.surface_y as f32 + elevation * amplitude;

        let edge_distance = x.min(width - 1 - x);
        if edge_distance < ocean_width {
            let t = clamp_f32(1.0 - edge_distance as f32 / ocean_width as f32, 0.0, 1.0);
            let blend = smoothstep(t);
            let basin_floor = layout.surface_y as f32 + ocean_depth as f32;
            height_value += (basin_floor - height_value) * blend;
        }

        heights.push(clamp_i32(height_value as i32, min_height, max_height));
    }

    heights
}

// ---------------------------------------------------------------------------
// Pass 2: biome patches
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct BiomeLayout {
    snow_center: i32,
    snow_half: i32,
    desert_center: i32,
    desert_half: i32,
    jungle_center: i32,
    jungle_half: i32,
    evil_center: i32,
    evil_half: i32,
}

fn biome_layout(layout: Layout, dungeon_side: i8) -> BiomeLayout {
    let width = layout.width;
    BiomeLayout {
        snow_center: if dungeon_side > 0 {
            width * 5 / 6
        } else {
            width / 6
        },
        snow_half: ((width / 16).max(5)).min((width / 5).max(1)),
        desert_center: (width * 3 / 10).max(1),
        desert_half: ((width / 22).max(4)).min((width / 7).max(1)),
        jungle_center: if dungeon_side > 0 {
            width / 6
        } else {
            width * 5 / 6
        },
        jungle_half: ((width / 18).max(5)).min((width / 5).max(1)),
        evil_center: clamp_i32(width * 68 / 100, 1, width - 1),
        evil_half: ((width / 16).max(4)).min((width / 7).max(1)),
    }
}

fn biomes_pass(
    tiles: &mut WorldTiles,
    heights: &[i32],
    layout: Layout,
    seed: u64,
    evil: EvilKind,
    dungeon_side: i8,
) {
    let width = layout.width;
    let ocean_width = ocean_width_for(width);
    let biomes = biome_layout(layout, dungeon_side);

    // Snow / ice on the dungeon side.
    let snow_noise = ValueNoise::new(mix64(seed ^ BIOME_SEED ^ TAG_SNOW));
    apply_snow(
        tiles,
        heights,
        layout,
        biomes.snow_center,
        biomes.snow_half,
        ocean_width,
        &snow_noise,
    );

    // Desert patch, slightly left of center.
    let desert_noise = ValueNoise::new(mix64(seed ^ BIOME_SEED ^ TAG_DESERT));
    apply_desert(
        tiles,
        heights,
        layout,
        biomes.desert_center,
        biomes.desert_half,
        ocean_width,
        &desert_noise,
    );

    // Jungle / mud on the side opposite snow.
    let jungle_noise = ValueNoise::new(mix64(seed ^ BIOME_SEED ^ TAG_JUNGLE));
    apply_jungle(
        tiles,
        heights,
        layout,
        biomes.jungle_center,
        biomes.jungle_half,
        ocean_width,
        &jungle_noise,
    );

    // Evil biome patch and its central chasm.
    apply_evil(
        tiles,
        heights,
        layout,
        seed,
        evil,
        biomes.evil_center,
        biomes.evil_half,
        ocean_width,
    );
}

fn in_elevated_ocean(x: i32, top: i32, layout: Layout, ocean_width: i32) -> bool {
    let edge_distance = x.min(layout.width - 1 - x);
    edge_distance < ocean_width && top > layout.surface_y
}

fn apply_snow(
    tiles: &mut WorldTiles,
    heights: &[i32],
    layout: Layout,
    center: i32,
    half: i32,
    ocean_width: i32,
    noise: &ValueNoise,
) {
    let start = clamp_i32(center - half, 1, layout.width - 2);
    let end = clamp_i32(center + half, 1, layout.width - 2);
    for x in start..=end {
        let top = heights[x as usize];
        if in_elevated_ocean(x, top, layout, ocean_width) {
            continue;
        }
        let bottom = (top + layout.dirt_depth + 2).min(layout.rock_y - 1);
        for y in top..=bottom {
            let position = IVec2::new(x, y);
            if y == top {
                tiles.set_tile(position, TID_SNOW_BLOCK);
            } else {
                let variation = noise.sample_2d(x as f32 / 5.0, y as f32 / 4.0);
                if variation > 0.55 && y > top + 2 {
                    tiles.set_tile(position, TID_SNOW_BLOCK);
                } else {
                    tiles.set_tile(position, TID_ICE_BLOCK);
                }
            }
        }
    }
}

fn apply_desert(
    tiles: &mut WorldTiles,
    heights: &[i32],
    layout: Layout,
    center: i32,
    half: i32,
    ocean_width: i32,
    noise: &ValueNoise,
) {
    let start = clamp_i32(center - half, 1, layout.width - 2);
    let end = clamp_i32(center + half, 1, layout.width - 2);
    for x in start..=end {
        let top = heights[x as usize];
        if in_elevated_ocean(x, top, layout, ocean_width) {
            continue;
        }
        let bottom = (top + layout.dirt_depth + 3).min(layout.rock_y - 1);
        for y in top..=bottom {
            let position = IVec2::new(x, y);
            let is_sand = if y < top + 3 {
                true
            } else {
                noise.sample_2d(x as f32 / 6.0, y as f32 / 5.0) > 0.30
            };
            let tile = if is_sand { TID_SAND } else { TID_SANDSTONE };
            tiles.set_tile(position, tile);
        }
    }
}

fn apply_jungle(
    tiles: &mut WorldTiles,
    heights: &[i32],
    layout: Layout,
    center: i32,
    half: i32,
    ocean_width: i32,
    noise: &ValueNoise,
) {
    let start = clamp_i32(center - half, 1, layout.width - 2);
    let end = clamp_i32(center + half, 1, layout.width - 2);
    for x in start..=end {
        let top = heights[x as usize];
        if in_elevated_ocean(x, top, layout, ocean_width) {
            continue;
        }
        let bottom = (top + layout.dirt_depth * 2 + 2).min(layout.rock_y - 1);
        for y in top..=bottom {
            let position = IVec2::new(x, y);
            if y == top {
                tiles.set_tile(position, TID_JUNGLE_GRASS);
            } else {
                let extra = noise.sample_2d(x as f32 / 7.0, y as f32 / 5.0) > 0.50;
                let tile = if extra && y > top + layout.dirt_depth {
                    TID_JUNGLE_GRASS
                } else {
                    TID_MUD
                };
                tiles.set_tile(position, tile);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_evil(
    tiles: &mut WorldTiles,
    heights: &[i32],
    layout: Layout,
    seed: u64,
    evil: EvilKind,
    center: i32,
    half: i32,
    ocean_width: i32,
) {
    let width = layout.width;
    let (surface_tile, stone_tile) = match evil {
        EvilKind::Corruption => (TID_CORRUPT_GRASS, TID_EBONSTONE),
        EvilKind::Crimson => (TID_CRIMSON_GRASS, TID_CRIMSTONE),
    };
    let start = clamp_i32(center - half, 1, width - 2);
    let end = clamp_i32(center + half, 1, width - 2);
    let max_depth = (layout.height / 9).max(6);
    let center_f = center as f32;
    let half_f = half.max(1) as f32;

    for x in start..=end {
        let top = heights[x as usize];
        if in_elevated_ocean(x, top, layout, ocean_width) {
            continue;
        }
        let normalized = clamp_f32((x as f32 - center_f) / half_f, -1.0, 1.0);
        let profile = 1.0 - normalized * normalized;
        let depth = 1 + (max_depth as f32 * profile) as i32;
        let bottom = (top + depth).min(layout.underworld_y - 1);
        for y in top..=bottom {
            let position = IVec2::new(x, y);
            if y == top {
                tiles.set_tile(position, surface_tile);
            } else {
                tiles.set_tile(position, stone_tile);
            }
        }
    }

    // A winding vertical chasm cut through the center of the evil patch.
    let chasm_noise = ValueNoise::new(mix64(seed ^ BIOME_SEED ^ TAG_EVIL));
    let chasm_top = heights[clamp_i32(center, 0, width - 1) as usize];
    let chasm_bottom = (layout.rock_y + (layout.underworld_y - layout.rock_y) / 2)
        .min(layout.underworld_y - 3)
        .max(chasm_top + 4);
    let span = (chasm_bottom - chasm_top).max(1) as f32;
    let wobble_wavelength = (layout.height as f32 * 0.035).max(6.0);
    let chasm_start = clamp_i32(center - half + 1, 1, width - 2);
    let chasm_end = clamp_i32(center + half - 1, 1, width - 2);

    for y in chasm_top.max(1)..=chasm_bottom {
        let progress = (y - chasm_top) as f32 / span;
        let wobble = chasm_noise.sample_1d(y as f32 / wobble_wavelength + 11.3);
        let drift = 1.5 + 2.5 * progress;
        let cx = clamp_i32(center + (wobble * drift) as i32, chasm_start, chasm_end);
        let radius = if progress < 0.08 {
            2
        } else if progress < 0.65 {
            1
        } else {
            0
        };
        for x in (cx - radius).max(1)..=(cx + radius).min(width - 2) {
            let position = IVec2::new(x, y);
            tiles.clear_tile(position);
            tiles.clear_liquid(position);
        }
    }
}

// ---------------------------------------------------------------------------
// Pass 3: caves, tunnels, surface grass, liquid pockets
// ---------------------------------------------------------------------------

fn caves_pass(tiles: &mut WorldTiles, heights: &[i32], layout: Layout, seed: u64) {
    let width = layout.width;
    let height = layout.height;
    let cave_noise = ValueNoise::new(mix64(seed ^ CAVE_SEED));
    let detail_noise = ValueNoise::new(mix64(seed ^ CAVE_DETAIL_SEED));

    // 2D value-noise caverns through the dirt/stone layers.
    for x in 0..width {
        let top = heights[x as usize];
        let start_y = (top + 3).min(layout.underworld_y);
        for y in start_y..layout.underworld_y {
            let xf = x as f32;
            let yf = y as f32;
            let n1 = cave_noise.sample_2d(xf / 13.0, yf / 8.0);
            let n2 = detail_noise.sample_2d(xf / 6.5 + 31.0, yf / 5.0 + 17.0);
            let value = n1 * 0.7 + n2 * 0.3;
            if value > 0.36 {
                tiles.clear_tile(IVec2::new(x, y));
            }
        }
    }

    // Deterministic drunken-walker tunnels.
    let mut tunnel_rng = WorldRng::new(mix64(seed ^ TUNNEL_SEED));
    let tunnel_count = (width / 80).clamp(2, 32);
    let steps = (height / 2).clamp(16, 400);
    for _ in 0..tunnel_count {
        let start_min_x = (width / 12).max(2);
        let start_max_x = (width * 11 / 12).max(start_min_x + 1);
        let mut x = tunnel_rng.range_i32(start_min_x, start_max_x);
        let base_min_y = layout.underworld_y - 3;
        let tunnel_min_y = (heights[x as usize] + 4).min(base_min_y).max(2);
        let tunnel_max_y = (layout.rock_y + (layout.underworld_y - layout.rock_y) / 2)
            .max(tunnel_min_y + 1)
            .min(base_min_y);
        let mut y = tunnel_rng.range_i32(tunnel_min_y, tunnel_max_y.max(tunnel_min_y + 1));
        let mut velocity_x = tunnel_rng.range_i32(-1, 2);
        let mut velocity_y = 1;

        for _ in 0..steps {
            if tunnel_rng.chance(0.22) {
                velocity_x = tunnel_rng.range_i32(-1, 2);
            }
            if tunnel_rng.chance(0.18) {
                velocity_y = tunnel_rng.range_i32(-1, 2);
            }
            if velocity_y < 0 && tunnel_rng.chance(0.65) {
                velocity_y = 0;
            }
            x = clamp_i32(x + velocity_x, 2, (width - 3).max(2));
            let local_min = (heights[x as usize] + 2).min(base_min_y).max(2);
            y = clamp_i32(y + velocity_y, local_min, base_min_y);
            carve_disc(tiles, x, y, 1);
            if tunnel_rng.chance(0.05) {
                carve_disc(tiles, x, y, 2);
            }
        }
    }

    // Surface grass seeding on the topmost dirt cell of each column.
    for x in 0..width {
        let top = heights[x as usize];
        let from = (top - 4).max(0);
        let to = (top + layout.dirt_depth * 3 + 12)
            .min(layout.underworld_y)
            .min(height);
        for y in from..to {
            let position = IVec2::new(x, y);
            let active = tiles.get(position).and_then(|cell| cell.active);
            if let Some(tile) = active {
                if tile == TID_DIRT {
                    tiles.set_tile(position, TID_GRASS);
                }
                break;
            }
        }
    }

    // Underground water and lava pockets.
    let mut pocket_rng = WorldRng::new(mix64(seed ^ POCKET_SEED));
    let water_count = (width / 80).clamp(2, 32);
    let water_min_y = (layout.surface_y + layout.dirt_depth + 2)
        .max(layout.surface_y + 2)
        .min(layout.rock_y);
    let water_max_y = (layout.rock_y + (layout.underworld_y - layout.rock_y) * 60 / 100)
        .max(water_min_y + 1)
        .min(layout.underworld_y - 4);
    for _ in 0..water_count {
        let cx = pocket_rng.range_i32(3, (width - 3).max(4));
        let cy = pocket_rng.range_i32(water_min_y, water_max_y.max(water_min_y + 1));
        let rx = pocket_rng.range_i32(2, 5);
        let ry = pocket_rng.range_i32(1, 3);
        carve_pocket(tiles, cx, cy, rx, ry, LiquidKind::Water);
    }

    let lava_count = (width / 100).clamp(2, 24);
    let lava_min_y = (layout.rock_y + (layout.underworld_y - layout.rock_y) / 2)
        .min(layout.underworld_y - 5)
        .max(layout.rock_y + 1);
    let lava_max_y = (layout.underworld_y - 4).max(lava_min_y + 1);
    for _ in 0..lava_count {
        let cx = pocket_rng.range_i32(3, (width - 3).max(4));
        let cy = pocket_rng.range_i32(lava_min_y, lava_max_y.max(lava_min_y + 1));
        let rx = pocket_rng.range_i32(2, 5);
        let ry = pocket_rng.range_i32(1, 3);
        carve_pocket(tiles, cx, cy, rx, ry, LiquidKind::Lava);
    }
}

fn carve_disc(tiles: &mut WorldTiles, cx: i32, cy: i32, radius: i32) {
    let radius_squared = radius * radius;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= radius_squared {
                tiles.clear_tile(IVec2::new(cx + dx, cy + dy));
            }
        }
    }
}

fn carve_pocket(tiles: &mut WorldTiles, cx: i32, cy: i32, rx: i32, ry: i32, liquid: LiquidKind) {
    let rx = rx.max(1);
    let ry = ry.max(1);
    let rx_squared = rx * rx;
    let ry_squared = ry * ry;
    for dy in -ry..=ry {
        for dx in -rx..=rx {
            if dx * dx * ry_squared + dy * dy * rx_squared <= rx_squared * ry_squared {
                let position = IVec2::new(cx + dx, cy + dy);
                if tiles.in_bounds(position) {
                    tiles.clear_tile(position);
                    tiles.set_liquid(position, liquid, 255);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pass 4: depth-stratified ores
// ---------------------------------------------------------------------------

fn ores_pass(tiles: &mut WorldTiles, layout: Layout, seed: u64) {
    let width = layout.width;
    let min_y = (layout.surface_y + layout.dirt_depth + 1)
        .min(layout.underworld_y - 2)
        .max(1);
    let span = (layout.underworld_y - min_y).max(1);
    let vein_count = ((i64::from(width) * i64::from(layout.height) / 12_000).clamp(4, 900)) as i32;
    let mut rng = WorldRng::new(mix64(seed ^ ORE_SEED));

    let specs = [
        (TID_COPPER_ORE, 5_i64, 68_i64),
        (TID_IRON_ORE, 18, 82),
        (TID_SILVER_ORE, 38, 96),
        (TID_GOLD_ORE, 58, 100),
    ];

    for (ore, start_percent, end_percent) in specs {
        let y0 = min_y + (i64::from(span) * start_percent / 100) as i32;
        let y1 = min_y + (i64::from(span) * end_percent / 100) as i32;
        let y_max = y1.min(layout.underworld_y - 1).max(y0 + 1);
        for _ in 0..vein_count {
            place_ore_vein(tiles, &mut rng, width, ore, y0, y_max);
        }
    }
}

fn place_ore_vein(
    tiles: &mut WorldTiles,
    rng: &mut WorldRng,
    width: i32,
    ore: TileId,
    min_y: i32,
    max_y: i32,
) {
    let mut x = rng.range_i32(2, (width - 2).max(3));
    let max_y = max_y.max(min_y + 1);
    let mut y = rng.range_i32(min_y, max_y);
    let steps = rng.range_i32(4, 9);
    let mut placed = 0_usize;

    for _ in 0..steps {
        let position = IVec2::new(x, y);
        if let Some(cell) = tiles.get(position) {
            if cell.active == Some(TID_STONE) {
                tiles.set_tile(position, ore);
                placed += 1;
            }
        }
        if rng.chance(0.35) {
            let nx = clamp_i32(x + rng.range_i32(-1, 2), 1, (width - 2).max(1));
            let ny = clamp_i32(y + rng.range_i32(-1, 2), min_y, max_y - 1);
            let side_position = IVec2::new(nx, ny);
            if let Some(cell) = tiles.get(side_position) {
                if cell.active == Some(TID_STONE) {
                    tiles.set_tile(side_position, ore);
                    placed += 1;
                }
            }
        }
        x = clamp_i32(x + rng.range_i32(-1, 2), 1, (width - 2).max(1));
        y = clamp_i32(y + rng.range_i32(-1, 2), min_y, max_y - 1);
    }

    if placed == 0 {
        // Guarantee at least one tile when the first vein wandered through air
        // or non-stone biome material.
        'search: for sy in min_y..max_y {
            for sx in 0..width {
                let position = IVec2::new(sx, sy);
                if let Some(cell) = tiles.get(position) {
                    if cell.active == Some(TID_STONE) {
                        tiles.set_tile(position, ore);
                        break 'search;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pass 5: spawn clearing
// ---------------------------------------------------------------------------

fn spawn_clear_half(width: i32) -> i32 {
    (width / 80).clamp(4, 40).min((width / 4).max(1))
}

fn landmarks_pass(tiles: &mut WorldTiles, heights: &[i32], layout: Layout) -> IVec2 {
    let width = layout.width;
    let height = layout.height;

    // Safe, flat spawn clearing near the center.
    let spawn_x = clamp_i32(width / 2, 1, (width - 2).max(1));
    let mut flat_surface = heights[spawn_x as usize].clamp(3, (height - 3).max(3));
    if flat_surface >= layout.underworld_y - 2 {
        flat_surface = (layout.underworld_y - 3).max(3);
    }
    let clear_half = spawn_clear_half(width);
    let clear_start = clamp_i32(spawn_x - clear_half, 0, width - 1);
    let clear_end = clamp_i32(spawn_x + clear_half, 0, width - 1);
    for x in clear_start..=clear_end {
        for y in 0..flat_surface {
            let position = IVec2::new(x, y);
            tiles.clear_tile(position);
            tiles.clear_liquid(position);
            tiles.set_wall(position, None);
        }
        let fill_bottom = (flat_surface + layout.dirt_depth + 6).min(height - 1);
        for y in flat_surface..=fill_bottom {
            let position = IVec2::new(x, y);
            tiles.clear_liquid(position);
            if y == flat_surface {
                tiles.set_tile(position, TID_GRASS);
                tiles.set_wall(position, Some(WID_DIRT));
            } else if y <= flat_surface + layout.dirt_depth {
                tiles.set_tile(position, TID_DIRT);
                tiles.set_wall(position, Some(WID_DIRT));
            } else {
                let empty = tiles
                    .get(position)
                    .map(|cell| cell.active.is_none())
                    .unwrap_or(false);
                if empty {
                    tiles.set_tile(position, TID_STONE);
                }
                tiles.set_wall(position, Some(WID_STONE));
            }
        }
    }
    IVec2::new(spawn_x, flat_surface - 1)
}

// ---------------------------------------------------------------------------
// Pass 6: vanilla structures and loot chests
// ---------------------------------------------------------------------------

fn rect_intersects_any(occupied: &[Rect], rect: Rect) -> bool {
    occupied.iter().any(|other| rect.intersects(*other))
}

fn find_free_x<F>(rng: &mut WorldRng, min_x: i32, max_x: i32, mut fits: F) -> Option<i32>
where
    F: FnMut(i32) -> bool,
{
    if max_x < min_x {
        return None;
    }
    let span = max_x - min_x + 1;
    let offset = rng.range_i32(0, span);
    for step in 0..span {
        let x = min_x + (offset + step) % span;
        if fits(x) {
            return Some(x);
        }
    }
    None
}

fn structures_pass(
    tiles: &mut WorldTiles,
    heights: &[i32],
    layout: Layout,
    seed: u64,
    spawn: IVec2,
    dungeon_side: i8,
) -> Vec<StructurePlacement> {
    let width = layout.width;
    let height = layout.height;
    let mut placed = Vec::new();
    let mut occupied: Vec<Rect> = Vec::new();
    if width < 32 || height < 32 {
        return placed;
    }

    let biomes = biome_layout(layout, dungeon_side);
    let spawn_x = spawn.x;
    let clear_half = spawn_clear_half(width);
    let spawn_clear_start = spawn_x - clear_half;
    let spawn_clear_end = spawn_x + clear_half;
    let ocean_width = ocean_width_for(width);

    // Dungeon entrance on the outer surface side opposite the jungle.
    let mut dungeon_rng = WorldRng::new(mix64(seed ^ DUNGEON_STRUCT_SEED));
    if width >= 100 && height >= 48 {
        let half = width / 2;
        let range = if dungeon_side > 0 {
            ((half + 1).max(8), (width - 47).min(width - 8))
        } else {
            (47_i32, (half - 1).min(width - 8))
        };
        if range.0 <= range.1 {
            let target = if dungeon_side > 0 {
                width * 4 / 5
            } else {
                width / 5
            };
            let dungeon_x = target.clamp(range.0, range.1);
            let surf_y = heights[dungeon_x as usize];
            if surf_y >= 12 && surf_y + 18 < height {
                let placement = crate::structures::place_dungeon_entrance(
                    tiles,
                    &mut dungeon_rng,
                    IVec2::new(dungeon_x, surf_y),
                    dungeon_side,
                    TID_GRAY_BRICK,
                    WID_STONE,
                );
                occupied.push(placement.bounds);
                placed.push(placement);
            }
        }
    }

    // Desert pyramid on the desert patch when the surface has room.
    let mut pyramid_rng = WorldRng::new(mix64(seed ^ PYRAMID_STRUCT_SEED));
    if width >= 44 && height >= 40 {
        for offset in [0_i32, 8, -8, 16, -16] {
            let cx = clamp_i32(biomes.desert_center + offset, 20, width - 21);
            let base_y = heights[cx as usize];
            if base_y < 16 || base_y + 11 >= height {
                continue;
            }
            let footprint = Rect::new(cx - 19, base_y - 15, 38, 27);
            if footprint.x <= spawn_clear_end && footprint.x + 38 > spawn_clear_start {
                continue;
            }
            if rect_intersects_any(&occupied, footprint) {
                continue;
            }
            let placement = crate::structures::place_desert_pyramid(
                tiles,
                &mut pyramid_rng,
                IVec2::new(cx, base_y),
                TID_SANDSTONE,
                WID_STONE,
            );
            occupied.push(placement.bounds);
            placed.push(placement);
            break;
        }
    }

    // Living trees on the surface outside spawn protection and the oceans.
    let mut tree_rng = WorldRng::new(mix64(seed ^ TREE_STRUCT_SEED));
    let tree_count = (width / 900).clamp(1, 5);
    if width >= 50 && height >= 48 {
        let min_x = (ocean_width + 14).max(13);
        let max_x = (width - ocean_width - 15).max(min_x);
        if min_x <= max_x {
            for _ in 0..tree_count {
                let fits = |x: i32| -> bool {
                    if x < min_x || x > max_x {
                        return false;
                    }
                    let base_y = heights[x as usize];
                    if base_y < 51 || base_y + 16 >= height || base_y + 16 > layout.rock_y {
                        return false;
                    }
                    if x + 12 >= spawn_clear_start && x - 12 <= spawn_clear_end {
                        return false;
                    }
                    let footprint = Rect::new(x - 12, base_y - 48, 25, 64);
                    !rect_intersects_any(&occupied, footprint)
                };
                if let Some(x) = find_free_x(&mut tree_rng, min_x, max_x, fits) {
                    let base_y = heights[x as usize];
                    let placement = crate::structures::place_living_tree(
                        tiles,
                        &mut tree_rng,
                        IVec2::new(x, base_y),
                    );
                    occupied.push(placement.bounds);
                    placed.push(placement);
                }
            }
        }
    }

    // Floating islands in the sky band above the surface.
    let mut island_rng = WorldRng::new(mix64(seed ^ ISLAND_STRUCT_SEED));
    let island_count = (width / 1400).clamp(1, 4) as usize;
    if width >= 60 && height >= 32 {
        let ideal_y = (layout.surface_y * 2 / 5).max(12);
        let island_y_for = |x: i32| -> i32 {
            let clearance = heights[x as usize] - 14;
            let mut cy = if clearance >= 12 {
                ideal_y.min(clearance).max(12)
            } else {
                12
            };
            cy = cy.min((height - 14).max(12)).max(12);
            cy
        };
        let fractions: [i32; 4] = if dungeon_side > 0 {
            [30, 70, 16, 84]
        } else {
            [70, 30, 84, 16]
        };
        for &fraction in fractions.iter().take(island_count) {
            let base_x = clamp_i32(width * fraction / 100, 22, (width - 23).max(22));
            let search_radius = (width / 30).clamp(2, 120);
            let local_min = (base_x - search_radius).max(22);
            let local_max = (base_x + search_radius).min((width - 23).max(22));
            let fits = |x: i32, require_clearance: bool| -> bool {
                if x < 22 || x > width - 23 {
                    return false;
                }
                if require_clearance && heights[x as usize] - 14 < 9 {
                    return false;
                }
                if x + 21 >= spawn_clear_start && x - 21 <= spawn_clear_end {
                    return false;
                }
                let cy = island_y_for(x);
                let footprint = Rect::new(x - 21, cy - 8, 42, 22);
                !rect_intersects_any(&occupied, footprint)
            };
            let global_min = 22;
            let global_max = (width - 23).max(22);
            let chosen = find_free_x(&mut island_rng, local_min, local_max, |x| fits(x, true))
                .or_else(|| find_free_x(&mut island_rng, global_min, global_max, |x| fits(x, true)))
                .or_else(|| {
                    find_free_x(&mut island_rng, global_min, global_max, |x| fits(x, false))
                });
            let x = chosen.unwrap_or(base_x);
            let cy = island_y_for(x);
            let placement =
                crate::structures::place_floating_island(tiles, &mut island_rng, IVec2::new(x, cy));
            occupied.push(placement.bounds);
            placed.push(placement);
        }
    }

    // Aether / Shimmer mini-biome in the outer cavern layer on the jungle side.
    let mut aether_rng = WorldRng::new(mix64(seed ^ AETHER_STRUCT_SEED));
    if width >= 70 && height >= 60 {
        let jungle_side = -dungeon_side;
        let outer_x = if jungle_side < 0 {
            (width / 8).max(29)
        } else {
            (width - width / 8).min(width - 29)
        };
        let outer_x = outer_x.clamp(28, (width - 29).max(28));
        let band_top = layout.rock_y;
        let band_bottom = layout.underworld_y;
        let span = (band_bottom - band_top).max(1);
        let target_y = band_top + span * 60 / 100;
        let min_cy = band_top + 16;
        let upper = band_bottom - 17;
        let cy = if min_cy <= upper {
            target_y.clamp(min_cy, upper)
        } else {
            clamp_i32(target_y, 17, (height - 18).max(17))
        };
        let placement = crate::structures::place_aether_shimmer(
            tiles,
            &mut aether_rng,
            IVec2::new(outer_x, cy),
        );
        occupied.push(placement.bounds);
        placed.push(placement);
    }

    // Jungle Temple deep inside the underground jungle side.
    let mut temple_rng = WorldRng::new(mix64(seed ^ TEMPLE_STRUCT_SEED));
    if width >= 80 && height >= 48 {
        let span = (layout.underworld_y - layout.rock_y).max(1);
        let target_cy = layout.rock_y + span * 40 / 100;
        let min_cy = (layout.rock_y + 10).max(11);
        let max_cy = (layout.underworld_y - 12).max(min_cy);
        let cy = clamp_i32(target_cy, min_cy, max_cy).clamp(11, (height - 13).max(11));
        let max_x = (width - 27).max(39);
        let footprint_at = |cx: i32| Rect::new(cx - 38, cy - 11, 65, 24);
        let jungle_left = dungeon_side > 0;
        let side_range = if jungle_left {
            (39, (width / 2 - 26).max(39))
        } else {
            ((width / 2 + 37).min(max_x), max_x)
        };
        let side_range = (side_range.0 <= side_range.1).then_some(side_range);
        let chosen = side_range
            .and_then(|(lo, hi)| {
                find_free_x(&mut temple_rng, lo, hi, |cx| {
                    !rect_intersects_any(&occupied, footprint_at(cx))
                })
            })
            .or_else(|| {
                find_free_x(&mut temple_rng, 39, max_x, |cx| {
                    !rect_intersects_any(&occupied, footprint_at(cx))
                })
            })
            .unwrap_or_else(|| biomes.jungle_center.clamp(39, max_x.max(39)));
        let placement =
            crate::structures::place_jungle_temple(tiles, &mut temple_rng, IVec2::new(chosen, cy));
        occupied.push(placement.bounds);
        placed.push(placement);
    }

    // Scattered underground cabins across the cavern layer.
    let mut cabin_rng = WorldRng::new(mix64(seed ^ CABIN_STRUCT_SEED));
    let cabin_count = (width / 200).clamp(2, 24);
    if width >= 40 && height >= 48 {
        let min_cy = (layout.rock_y + 8).min(layout.underworld_y - 8).max(6);
        let max_cy = (layout.underworld_y - 8).max(min_cy).min(height - 8);
        if min_cy <= max_cy {
            for _ in 0..cabin_count {
                for _attempt in 0..6 {
                    let cy = cabin_rng.range_i32(min_cy, max_cy + 1);
                    let fits = |cx: i32| -> bool {
                        if cx < 10 || cx > width - 11 {
                            return false;
                        }
                        let footprint = Rect::new(cx - 9, cy - 6, 18, 12);
                        !rect_intersects_any(&occupied, footprint)
                    };
                    if let Some(cx) = find_free_x(&mut cabin_rng, 10, (width - 11).max(10), fits) {
                        let placement = crate::structures::place_underground_cabin(
                            tiles,
                            &mut cabin_rng,
                            IVec2::new(cx, cy),
                            TID_WOOD,
                            WID_WOOD,
                        );
                        occupied.push(placement.bounds);
                        placed.push(placement);
                        break;
                    }
                }
            }
        }
    }

    // Ruined underworld houses across the underworld layer.
    let mut ruin_rng = WorldRng::new(mix64(seed ^ RUIN_STRUCT_SEED));
    let ruin_count = (width / 280).clamp(2, 16);
    if width >= 40 && height >= 48 {
        let lava_top = height - 1 - layout.lava_depth;
        let max_base = (lava_top - 1).clamp(1, height - 2);
        let min_base = (layout.underworld_y + 25).min(max_base).max(1);
        if min_base <= max_base {
            for _ in 0..ruin_count {
                for _attempt in 0..6 {
                    let base_y = if max_base > min_base {
                        ruin_rng.range_i32(min_base, max_base + 1)
                    } else {
                        min_base
                    };
                    let fits = |cx: i32| -> bool {
                        if cx < 10 || cx > width - 11 {
                            return false;
                        }
                        let footprint = Rect::new(cx - 8, base_y - 25, 16, 27);
                        !rect_intersects_any(&occupied, footprint)
                    };
                    if let Some(cx) = find_free_x(&mut ruin_rng, 10, (width - 11).max(10), fits) {
                        let placement = crate::structures::place_underworld_ruin(
                            tiles,
                            &mut ruin_rng,
                            IVec2::new(cx, base_y),
                        );
                        occupied.push(placement.bounds);
                        placed.push(placement);
                        break;
                    }
                }
            }
        }
    }

    // Keep the legacy gray-brick underworld houses and obsidian pillars that
    // predate structures, skipping any footprint already occupied by a ruin.
    place_underworld_houses(tiles, layout, seed, &occupied);

    placed
}

fn place_underworld_houses(tiles: &mut WorldTiles, layout: Layout, seed: u64, occupied: &[Rect]) {
    let width = layout.width;
    let height = layout.height;
    let mut rng = WorldRng::new(mix64(seed ^ HOUSE_SEED ^ LANDMARK_SEED));
    let house_count = (width / 120).clamp(2, 12);
    let min_floor = (layout.underworld_y + 5).min(height - 2);
    let max_floor = (height - 2 - layout.lava_depth - 4).max(min_floor);
    let half = (width / 60).clamp(2, 5);

    for _ in 0..house_count {
        let x_min = half + 2;
        let x_max = (width - half - 2).max(x_min + 1);
        let cx = rng.range_i32(x_min, x_max);
        let floor_y = rng.range_i32(min_floor, max_floor.max(min_floor + 1));
        let roof_y = (floor_y - 5).max(layout.underworld_y + 1);
        let left = (cx - half).max(1);
        let right = (cx + half).min(width - 2);
        let footprint = Rect::new(
            left,
            roof_y,
            (right - left + 1).max(0) as u32,
            (floor_y - roof_y + 1).max(0) as u32,
        );
        if rect_intersects_any(occupied, footprint) {
            continue;
        }

        // Brick floor.
        for x in left..=right {
            let position = IVec2::new(x, floor_y);
            tiles.set_tile(position, TID_GRAY_BRICK);
            tiles.clear_liquid(position);
            tiles.set_wall(position, Some(WID_STONE));
        }

        // Clear the ruined interior and add partial pillars.
        for x in left..=right {
            let interior_column = x > left && x < right;
            for y in roof_y..floor_y {
                let position = IVec2::new(x, y);
                if interior_column {
                    tiles.clear_tile(position);
                    tiles.clear_liquid(position);
                    tiles.set_wall(position, Some(WID_STONE));
                }
            }
        }
        for dy in 1..=4 {
            let y = floor_y - dy;
            if y <= roof_y {
                continue;
            }
            if dy <= 2 || dy == 4 {
                let left_position = IVec2::new(left, y);
                tiles.set_tile(left_position, TID_OBSIDIAN);
            }
        }
        for dy in 1..=3 {
            let y = floor_y - dy;
            if y <= roof_y {
                continue;
            }
            let right_position = IVec2::new(right, y);
            tiles.set_tile(right_position, TID_OBSIDIAN);
        }

        // Broken brick roof with gaps.
        for x in left..=right {
            let offset = x - left;
            if offset % 4 != 2 {
                let position = IVec2::new(x, roof_y);
                tiles.set_tile(position, TID_GRAY_BRICK);
                tiles.clear_liquid(position);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_WIDTH: u32 = 240;
    const TEST_HEIGHT: u32 = 120;

    fn test_size() -> WorldSize {
        WorldSize::Custom {
            width: TEST_WIDTH,
            height: TEST_HEIGHT,
        }
    }

    fn config(seed: u64, evil: EvilKind) -> WorldGenConfig {
        WorldGenConfig {
            seed,
            size: test_size(),
            evil,
        }
    }

    fn count_tile(tiles: &WorldTiles, tile: TileId) -> usize {
        tiles
            .cells()
            .iter()
            .filter(|cell| cell.active == Some(tile))
            .count()
    }

    fn count_tile_in_rows(tiles: &WorldTiles, tile: TileId, y0: i32, y1: i32) -> usize {
        let mut count = 0;
        for y in y0..y1 {
            for x in 0..tiles.width() as i32 {
                let cell = tiles.get(IVec2::new(x, y)).unwrap();
                if cell.active == Some(tile) {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn world_size_dimensions_match_vanilla() {
        assert_eq!(
            (WorldSize::Small.width(), WorldSize::Small.height()),
            (4200, 1200)
        );
        assert_eq!(
            (WorldSize::Medium.width(), WorldSize::Medium.height()),
            (6400, 1800)
        );
        assert_eq!(
            (WorldSize::Large.width(), WorldSize::Large.height()),
            (8400, 2400)
        );
        assert_eq!(
            WorldSize::Custom {
                width: 256,
                height: 128
            }
            .dimensions(),
            (256, 128)
        );
    }

    #[test]
    fn rng_helpers_are_deterministic_and_bounded() {
        let mut first = WorldRng::new(12345);
        let mut second = WorldRng::new(12345);
        for _ in 0..64 {
            assert_eq!(first.next_u64(), second.next_u64());
        }
        assert_ne!(WorldRng::new(1).next_u64(), WorldRng::new(2).next_u64());

        let mut rng = WorldRng::new(999);
        for _ in 0..512 {
            let value = rng.next_f32();
            assert!((0.0..1.0).contains(&value));
            let integer = rng.range_i32(-7, 11);
            assert!((-7..11).contains(&integer));
        }
        assert!(!rng.chance(0.0));
        assert!(rng.chance(1.0));
        assert_eq!(rng.range_i32(5, 5), 5);
    }

    #[test]
    fn value_noise_is_smooth_and_in_range() {
        let noise = ValueNoise::new(0xDEAD_BEEF);
        for index in 0..256 {
            let x = index as f32 * 0.125;
            let one = noise.sample_1d(x);
            let two = noise.sample_2d(x, x * 0.5);
            assert!((-1.0..=1.0).contains(&one));
            assert!((-1.0..=1.0).contains(&two));
        }
        let a = noise.sample_1d(12.25);
        let b = noise.sample_1d(12.30);
        assert!((a - b).abs() < 0.25);
    }

    #[test]
    fn identical_seed_produces_identical_tiles_and_spawn() {
        let world_a = generate_world(config(0x1234_5678_9ABC_DEF0, EvilKind::Corruption));
        let world_b = generate_world(config(0x1234_5678_9ABC_DEF0, EvilKind::Corruption));
        assert_eq!(world_a.tiles, world_b.tiles);
        assert_eq!(world_a.spawn, world_b.spawn);
        assert_eq!(world_a, world_b);
    }

    #[test]
    fn different_seeds_produce_distinct_terrain() {
        let world_a = generate_world(config(1, EvilKind::Corruption));
        let world_b = generate_world(config(2, EvilKind::Corruption));
        assert_ne!(world_a.tiles, world_b.tiles);
    }

    #[test]
    fn layer_stratification_from_sky_to_underworld() {
        let world = generate_world(config(42, EvilKind::Corruption));
        let width = world.tiles.width() as i32;
        let height = world.tiles.height() as i32;
        assert_eq!(width, TEST_WIDTH as i32);
        assert_eq!(height, TEST_HEIGHT as i32);
        assert!(world.surface_y < world.rock_y);
        assert!(world.rock_y < world.underworld_y);
        assert!(world.underworld_y < height);
        assert_eq!(world.surface_y, 36);
        assert_eq!(world.rock_y, 54);
        assert_eq!(world.underworld_y, 98);

        // Sky rows are empty air.
        for y in 0..3 {
            for x in 0..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                assert!(cell.active.is_none());
                assert_eq!(cell.liquid_kind, LiquidKind::None);
            }
        }

        let surface_band_grass = count_tile_in_rows(
            &world.tiles,
            TID_GRASS,
            world.surface_y - 12,
            world.surface_y + 12,
        );
        let dirt_below_surface =
            count_tile_in_rows(&world.tiles, TID_DIRT, world.surface_y, world.rock_y);
        let stone_in_cavern =
            count_tile_in_rows(&world.tiles, TID_STONE, world.rock_y, world.underworld_y);
        let ash_in_underworld =
            count_tile_in_rows(&world.tiles, TID_ASH, world.underworld_y, height);
        let brick_in_underworld =
            count_tile_in_rows(&world.tiles, TID_GRAY_BRICK, world.underworld_y, height);

        assert!(surface_band_grass > 20);
        assert!(dirt_below_surface > 100);
        assert!(stone_in_cavern > 500);
        assert!(ash_in_underworld > 500);
        assert!(brick_in_underworld > 0);

        let mut lava_amount = 0_usize;
        let mut water_underground = 0_usize;
        let mut dirt_walls = 0_usize;
        let mut stone_walls = 0_usize;
        for y in 0..height {
            for x in 0..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if cell.liquid_kind == LiquidKind::Lava && y >= world.underworld_y {
                    lava_amount += cell.liquid_amount as usize;
                }
                if cell.liquid_kind == LiquidKind::Water
                    && y > world.surface_y
                    && y < world.underworld_y
                {
                    water_underground += 1;
                }
                if y > world.surface_y && y < world.underworld_y {
                    match cell.wall {
                        Some(WID_DIRT) => dirt_walls += 1,
                        Some(WID_STONE) => stone_walls += 1,
                        _ => {}
                    }
                }
            }
        }
        assert!(lava_amount > 0);
        assert!(water_underground > 0);
        assert!(dirt_walls > 0);
        assert!(stone_walls > 0);
    }

    #[test]
    fn spawn_is_in_bounds_open_air_above_solid_ground() {
        let world = generate_world(config(123, EvilKind::Crimson));
        let spawn = world.spawn;
        assert!(world.tiles.in_bounds(spawn));
        let here = world.tiles.get(spawn).unwrap();
        assert!(here.active.is_none());
        assert_eq!(here.liquid_kind, LiquidKind::None);

        let below = world.tiles.get(IVec2::new(spawn.x, spawn.y + 1)).unwrap();
        assert_eq!(below.active, Some(TID_GRASS));
        let above = world.tiles.get(IVec2::new(spawn.x, spawn.y - 1)).unwrap();
        assert!(above.active.is_none());
        assert_eq!(above.liquid_kind, LiquidKind::None);

        for dx in -3..=3 {
            let ground = world
                .tiles
                .get(IVec2::new(spawn.x + dx, spawn.y + 1))
                .unwrap();
            assert_eq!(ground.active, Some(TID_GRASS));
            let air = world.tiles.get(IVec2::new(spawn.x + dx, spawn.y)).unwrap();
            assert!(air.active.is_none());
        }

        let center_x = world.tiles.width() as i32 / 2;
        let diff = if spawn.x >= center_x {
            spawn.x - center_x
        } else {
            center_x - spawn.x
        };
        assert!(diff <= 1);
    }

    #[test]
    fn evil_modes_place_their_respective_tiles() {
        let corruption = generate_world(config(77, EvilKind::Corruption));
        assert_eq!(corruption.evil, EvilKind::Corruption);
        assert!(count_tile(&corruption.tiles, TID_EBONSTONE) > 0);
        assert!(count_tile(&corruption.tiles, TID_CORRUPT_GRASS) > 0);
        assert_eq!(count_tile(&corruption.tiles, TID_CRIMSTONE), 0);
        assert_eq!(count_tile(&corruption.tiles, TID_CRIMSON_GRASS), 0);

        let crimson = generate_world(config(77, EvilKind::Crimson));
        assert_eq!(crimson.evil, EvilKind::Crimson);
        assert!(count_tile(&crimson.tiles, TID_CRIMSTONE) > 0);
        assert!(count_tile(&crimson.tiles, TID_CRIMSON_GRASS) > 0);
        assert_eq!(count_tile(&crimson.tiles, TID_EBONSTONE), 0);
        assert_eq!(count_tile(&crimson.tiles, TID_CORRUPT_GRASS), 0);
    }

    #[test]
    fn biomes_ores_oceans_and_landmarks_are_generated() {
        let world = generate_world(config(2024, EvilKind::Corruption));
        let width = world.tiles.width() as i32;
        let height = world.tiles.height() as i32;
        let half_x = width / 2;

        // Biomes.
        assert!(count_tile(&world.tiles, TID_SNOW_BLOCK) > 0);
        assert!(count_tile(&world.tiles, TID_ICE_BLOCK) > 0);
        assert!(count_tile(&world.tiles, TID_SAND) > 0);
        assert!(count_tile(&world.tiles, TID_SANDSTONE) > 0);
        assert!(count_tile(&world.tiles, TID_MUD) > 0);
        assert!(count_tile(&world.tiles, TID_JUNGLE_GRASS) > 0);

        let mut snow_left = 0_usize;
        let mut snow_right = 0_usize;
        let mut jungle_left = 0_usize;
        let mut jungle_right = 0_usize;
        for y in 0..height {
            for x in 0..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if matches!(cell.active, Some(tile) if tile == TID_SNOW_BLOCK || tile == TID_ICE_BLOCK)
                {
                    if x < half_x {
                        snow_left += 1;
                    } else {
                        snow_right += 1;
                    }
                }
                if matches!(cell.active, Some(tile) if tile == TID_MUD || tile == TID_JUNGLE_GRASS)
                {
                    if x < half_x {
                        jungle_left += 1;
                    } else {
                        jungle_right += 1;
                    }
                }
            }
        }
        if world.dungeon_side > 0 {
            assert!(snow_right > snow_left);
            assert!(jungle_left > jungle_right);
        } else {
            assert!(snow_left > snow_right);
            assert!(jungle_right > jungle_left);
        }

        // Ores.
        assert!(count_tile(&world.tiles, TID_COPPER_ORE) > 0);
        assert!(count_tile(&world.tiles, TID_IRON_ORE) > 0);
        assert!(count_tile(&world.tiles, TID_SILVER_ORE) > 0);
        assert!(count_tile(&world.tiles, TID_GOLD_ORE) > 0);

        // Ocean basins on both edges.
        let mut left_ocean_water = 0_usize;
        let mut right_ocean_water = 0_usize;
        let ocean_band = width / 12;
        for y in 0..height {
            for x in 0..ocean_band {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if cell.liquid_kind == LiquidKind::Water {
                    left_ocean_water += 1;
                }
            }
            for x in (width - ocean_band)..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if cell.liquid_kind == LiquidKind::Water {
                    right_ocean_water += 1;
                }
            }
        }
        assert!(left_ocean_water > 0);
        assert!(right_ocean_water > 0);

        // Floating island: solid terrain well above the nominal surface.
        let sky_limit = world.surface_y / 2;
        let mut sky_solids = 0_usize;
        for y in 0..sky_limit {
            for x in 0..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if cell.active.is_some() {
                    sky_solids += 1;
                }
            }
        }
        assert!(sky_solids > 10);

        // Dungeon bricks above the rock layer on the chosen side.
        let mut dungeon_bricks_side = 0_usize;
        let mut dungeon_bricks_other = 0_usize;
        for y in 0..world.rock_y {
            for x in 0..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if cell.active == Some(TID_GRAY_BRICK) {
                    let on_dungeon_side = if world.dungeon_side > 0 {
                        x >= half_x
                    } else {
                        x < half_x
                    };
                    if on_dungeon_side {
                        dungeon_bricks_side += 1;
                    } else {
                        dungeon_bricks_other += 1;
                    }
                }
            }
        }
        assert!(dungeon_bricks_side > 0);
        assert_eq!(dungeon_bricks_other, 0);

        // Ruined houses in the underworld.
        let underworld_bricks =
            count_tile_in_rows(&world.tiles, TID_GRAY_BRICK, world.underworld_y, height);
        let underworld_obsidian =
            count_tile_in_rows(&world.tiles, TID_OBSIDIAN, world.underworld_y, height);
        assert!(underworld_bricks > 0);
        assert!(underworld_obsidian > 0);

        // Underground lava pockets exist above the underworld floor.
        let mut cavern_lava = 0_usize;
        for y in world.rock_y..world.underworld_y {
            for x in 0..width {
                let cell = world.tiles.get(IVec2::new(x, y)).unwrap();
                if cell.liquid_kind == LiquidKind::Lava {
                    cavern_lava += 1;
                }
            }
        }
        assert!(cavern_lava > 0);
    }
}
