//! Map views and navigation.
//!
//! [`MapState`] tracks the map display mode, pan/zoom transform, and a compact
//! explored-tile bitset. World tile coordinates are mapped into viewport pixels
//! around the world center: `viewport / 2 + pan + (world - world_center) * zoom`.

pub use tr_core::Color;
use tr_core::{IVec2, Rect, Vec2};

/// Smallest accepted map zoom factor.
pub const MIN_MAP_ZOOM: f32 = 0.25;
/// Largest accepted map zoom factor.
pub const MAX_MAP_ZOOM: f32 = 4.0;
/// Default map zoom factor.
pub const DEFAULT_MAP_ZOOM: f32 = 1.0;

/// How the map is presented on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MapMode {
    #[default]
    Hidden,
    Minimap,
    Overlay,
    Fullscreen,
}

impl MapMode {
    /// Next mode in the cycle `Hidden -> Minimap -> Overlay -> Fullscreen -> Hidden`.
    pub const fn next(self) -> Self {
        match self {
            Self::Hidden => Self::Minimap,
            Self::Minimap => Self::Overlay,
            Self::Overlay => Self::Fullscreen,
            Self::Fullscreen => Self::Hidden,
        }
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn finite_vec(value: Vec2, fallback: Vec2) -> Vec2 {
    Vec2::new(
        finite_or(value.x, fallback.x),
        finite_or(value.y, fallback.y),
    )
}

fn sanitize_zoom(zoom: f32) -> f32 {
    finite_or(zoom, DEFAULT_MAP_ZOOM).clamp(MIN_MAP_ZOOM, MAX_MAP_ZOOM)
}

/// Map presentation state, transform, and explored tile storage.
#[derive(Clone, Debug, PartialEq)]
pub struct MapState {
    /// Current display mode.
    pub mode: MapMode,
    /// World width in tiles.
    pub world_width: u32,
    /// World height in tiles.
    pub world_height: u32,
    /// Viewport pan offset in pixels.
    pub pan: Vec2,
    /// Zoom factor in `MIN_MAP_ZOOM..=MAX_MAP_ZOOM`.
    pub zoom: f32,
    explored: Vec<u64>,
}

impl Default for MapState {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl MapState {
    /// Create hidden map state for a world of `world_width` by `world_height` tiles.
    pub fn new(world_width: u32, world_height: u32) -> Self {
        let tile_count = (world_width as usize).checked_mul(world_height as usize);
        let words = tile_count.map_or(0, |count| count.div_ceil(64));
        Self {
            mode: MapMode::Hidden,
            world_width,
            world_height,
            pan: Vec2::ZERO,
            zoom: DEFAULT_MAP_ZOOM,
            explored: vec![0; words],
        }
    }

    /// Set the display mode.
    pub fn set_mode(&mut self, mode: MapMode) {
        self.mode = mode;
    }

    /// Advance to the next display mode and return it.
    pub fn cycle_mode(&mut self) -> MapMode {
        self.mode = self.mode.next();
        self.mode
    }

    /// Whether the map is currently drawn.
    pub fn is_visible(&self) -> bool {
        self.mode != MapMode::Hidden
    }

    /// World center in tile coordinates.
    pub fn world_center(&self) -> Vec2 {
        Vec2::new(
            self.world_width as f32 * 0.5,
            self.world_height as f32 * 0.5,
        )
    }

    /// Add a viewport pan delta in pixels.
    pub fn pan_by(&mut self, delta: Vec2) {
        if delta.x.is_finite() && delta.y.is_finite() {
            let pan = finite_vec(self.pan, Vec2::ZERO);
            self.pan = pan + delta;
        }
    }

    /// Replace the pan offset in pixels.
    pub fn set_pan(&mut self, pan: Vec2) {
        self.pan = finite_vec(pan, Vec2::ZERO);
    }

    /// Effective zoom factor, sanitizing direct field writes.
    pub fn effective_zoom(&self) -> f32 {
        sanitize_zoom(self.zoom)
    }

    /// Set zoom, clamping to the supported range.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = sanitize_zoom(zoom);
    }

    /// Multiply zoom by a positive factor, clamping to the supported range.
    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.zoom = sanitize_zoom(self.effective_zoom() * factor);
        }
    }

    /// Zoom around a viewport anchor, keeping the world point under the anchor
    /// stationary. Returns the resulting zoom.
    pub fn zoom_at(&mut self, factor: f32, anchor: Vec2, viewport: Vec2) -> f32 {
        let current = self.effective_zoom();
        if !factor.is_finite()
            || factor <= 0.0
            || !anchor.x.is_finite()
            || !anchor.y.is_finite()
            || !viewport.x.is_finite()
            || !viewport.y.is_finite()
        {
            return current;
        }
        let world = self.map_to_world_f32(anchor, viewport);
        let new_zoom = sanitize_zoom(current * factor);
        let center = self.world_center();
        self.zoom = new_zoom;
        self.pan = Vec2::new(
            anchor.x - viewport.x * 0.5 - (world.x - center.x) * new_zoom,
            anchor.y - viewport.y * 0.5 - (world.y - center.y) * new_zoom,
        );
        new_zoom
    }

    /// Convert a fractional world tile position to viewport pixels.
    pub fn world_to_map_f32(&self, world: Vec2, viewport: Vec2) -> Vec2 {
        let zoom = self.effective_zoom();
        let center = self.world_center();
        let pan = finite_vec(self.pan, Vec2::ZERO);
        Vec2::new(
            viewport.x * 0.5 + pan.x + (world.x - center.x) * zoom,
            viewport.y * 0.5 + pan.y + (world.y - center.y) * zoom,
        )
    }

    /// Convert an integer world tile coordinate to viewport pixels.
    pub fn world_to_map(&self, tile: IVec2, viewport: Vec2) -> Vec2 {
        self.world_to_map_f32(Vec2::new(tile.x as f32, tile.y as f32), viewport)
    }

    /// Convert viewport pixels to a fractional world tile position.
    pub fn map_to_world_f32(&self, map: Vec2, viewport: Vec2) -> Vec2 {
        let zoom = self.effective_zoom();
        let center = self.world_center();
        let pan = finite_vec(self.pan, Vec2::ZERO);
        let rel_x = (map.x - viewport.x * 0.5 - pan.x) / zoom;
        let rel_y = (map.y - viewport.y * 0.5 - pan.y) / zoom;
        Vec2::new(center.x + rel_x, center.y + rel_y)
    }

    /// Convert viewport pixels to the containing world tile.
    pub fn map_to_world(&self, map: Vec2, viewport: Vec2) -> IVec2 {
        let world = self.map_to_world_f32(map, viewport);
        IVec2::new(world.x.floor() as i32, world.y.floor() as i32)
    }

    /// Whether a tile lies inside the world bounds.
    pub fn contains_tile(&self, tile: IVec2) -> bool {
        tile.x >= 0
            && tile.y >= 0
            && (tile.x as u32) < self.world_width
            && (tile.y as u32) < self.world_height
    }

    fn tile_index(&self, tile: IVec2) -> Option<usize> {
        if !self.contains_tile(tile) {
            return None;
        }
        let width = self.world_width as usize;
        let index = (tile.y as usize)
            .checked_mul(width)?
            .checked_add(tile.x as usize)?;
        let capacity = self.explored.len().checked_mul(64)?;
        (index < capacity).then_some(index)
    }

    /// Number of allocated 64-bit words in the explored bitset.
    pub fn explored_word_count(&self) -> usize {
        self.explored.len()
    }

    /// Borrow the raw explored bitset words.
    pub fn explored_words(&self) -> &[u64] {
        &self.explored
    }

    /// Whether a tile has been explored. Out-of-bounds tiles are not explored.
    pub fn is_explored(&self, tile: IVec2) -> bool {
        let Some(index) = self.tile_index(tile) else {
            return false;
        };
        let word = self.explored[index / 64];
        (word >> (index % 64)) & 1 != 0
    }

    /// Mark one tile explored. Returns true only if the bit changed.
    pub fn mark_explored(&mut self, tile: IVec2) -> bool {
        let Some(index) = self.tile_index(tile) else {
            return false;
        };
        let word_index = index / 64;
        let bit = index % 64;
        let Some(word) = self.explored.get_mut(word_index) else {
            return false;
        };
        let mask = 1u64 << bit;
        if *word & mask != 0 {
            false
        } else {
            *word |= mask;
            true
        }
    }

    /// Mark every in-bounds tile within a circular radius around `center`.
    /// Returns the number of newly marked tiles.
    pub fn mark_explored_radius(&mut self, center: IVec2, radius: u32) -> usize {
        if self.world_width == 0 || self.world_height == 0 {
            return 0;
        }
        let r = i64::from(radius);
        let cx = i64::from(center.x);
        let cy = i64::from(center.y);
        let world_max_x = (i64::from(self.world_width) - 1).min(i64::from(i32::MAX));
        let world_max_y = (i64::from(self.world_height) - 1).min(i64::from(i32::MAX));
        let min_x = (cx - r).max(0);
        let max_x = (cx + r).min(world_max_x);
        let min_y = (cy - r).max(0);
        let max_y = (cy + r).min(world_max_y);
        if min_x > max_x || min_y > max_y {
            return 0;
        }
        let radius_squared = i128::from(radius) * i128::from(radius);
        let mut newly_marked = 0;
        for y in min_y..=max_y {
            let dy = i128::from(y) - i128::from(center.y);
            for x in min_x..=max_x {
                let dx = i128::from(x) - i128::from(center.x);
                if dx * dx + dy * dy <= radius_squared
                    && self.mark_explored(IVec2::new(x as i32, y as i32))
                {
                    newly_marked += 1;
                }
            }
        }
        newly_marked
    }

    /// Number of explored tiles.
    pub fn explored_count(&self) -> usize {
        self.explored
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// Fraction of all world tiles explored, in `0..=1`.
    pub fn explored_fraction(&self) -> f32 {
        let Some(total) = (self.world_width as usize).checked_mul(self.world_height as usize)
        else {
            return 0.0;
        };
        if total == 0 {
            0.0
        } else {
            self.explored_count() as f32 / total as f32
        }
    }

    /// Count explored tiles inside a world-space half-open rectangle.
    pub fn explored_in_rect(&self, rect: Rect) -> usize {
        let x0 = i64::from(rect.x).max(0);
        let y0 = i64::from(rect.y).max(0);
        let world_max_x = (i64::from(self.world_width)).min(i64::from(i32::MAX) + 1);
        let world_max_y = (i64::from(self.world_height)).min(i64::from(i32::MAX) + 1);
        let x1 = rect.right().min(world_max_x);
        let y1 = rect.bottom().min(world_max_y);
        if x1 <= x0 || y1 <= y0 {
            return 0;
        }
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                if self.is_explored(IVec2::new(x as i32, y as i32)) {
                    count += 1;
                }
            }
        }
        count
    }

    /// Clear all explored bits.
    pub fn clear_explored(&mut self) {
        self.explored.fill(0);
    }
}

fn fallback_rgba(id: u16, salt: u32) -> (u8, u8, u8, u8) {
    let mut x = u32::from(id).wrapping_add(salt).wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    let r = 64u8 + ((x & 0x7F) as u8);
    let g = 64u8 + (((x >> 8) & 0x7F) as u8);
    let b = 64u8 + (((x >> 16) & 0x7F) as u8);
    (r, g, b, 255)
}

fn tile_map_rgba(tile_id: u16) -> (u8, u8, u8, u8) {
    match tile_id {
        0 => (151, 107, 75, 255),    // Dirt
        1 => (128, 128, 128, 255),   // Stone
        2 => (74, 127, 59, 255),     // Grass
        4 => (255, 216, 0, 255),     // Torch
        5 => (96, 128, 48, 255),     // Tree
        6 => (166, 140, 116, 255),   // Iron
        7 => (184, 92, 54, 255),     // Copper
        8 => (255, 208, 48, 255),    // Gold
        9 => (204, 208, 214, 255),   // Silver
        12 => (255, 80, 120, 255),   // Life Crystal
        19 => (168, 120, 72, 255),   // Platforms
        21 => (208, 152, 48, 255),   // Chest
        22 => (62, 72, 150, 255),    // Demonite
        23 => (118, 74, 156, 255),   // Corrupt Grass
        25 => (94, 82, 112, 255),    // Ebonstone
        30 => (144, 104, 64, 255),   // Wood
        37 => (132, 78, 146, 255),   // Meteorite
        41 => (64, 96, 168, 255),    // Blue Dungeon Bricks
        43 => (72, 144, 88, 255),    // Green Dungeon Bricks
        44 => (192, 84, 144, 255),   // Pink Dungeon Bricks
        53 => (218, 196, 128, 255),  // Sand
        56 => (48, 36, 64, 255),     // Obsidian
        57 => (110, 102, 102, 255),  // Ash
        58 => (200, 72, 36, 255),    // Hellstone
        59 => (96, 72, 52, 255),     // Mud
        60 => (44, 156, 60, 255),    // Jungle Grass
        70 => (64, 144, 208, 255),   // Mushroom Grass
        109 => (128, 184, 232, 255), // Hallowed Grass
        117 => (176, 148, 208, 255), // Pearlstone
        147 => (232, 240, 248, 255), // Snow
        161 => (152, 204, 240, 255), // Ice
        185 => (152, 160, 168, 255), // Tin
        186 => (92, 100, 120, 255),  // Lead
        187 => (110, 132, 112, 255), // Tungsten
        188 => (222, 226, 232, 255), // Platinum
        189 => (236, 240, 248, 255), // Cloud
        190 => (72, 112, 168, 255),  // Mushroom Block / Stone
        199 => (168, 52, 64, 255),   // Crimson Grass
        203 => (124, 52, 60, 255),   // Crimson Stone / Flesh
        204 => (156, 38, 48, 255),   // Crimtane
        211 => (60, 190, 72, 255),   // Chlorophyte
        220 => (166, 178, 190, 255), // Titanium
        221 => (40, 104, 204, 255),  // Cobalt
        222 => (72, 196, 164, 255),  // Mythril
        223 => (184, 52, 60, 255),   // Adamantite
        224 => (212, 112, 60, 255),  // Palladium
        225 => (220, 88, 168, 255),  // Orichalcum
        226 => (168, 136, 64, 255),  // Lihzahrd Brick
        236 => (255, 196, 64, 255),  // Life Fruit
        238 => (255, 96, 192, 255),  // Plantera Bulb
        314 => (148, 148, 156, 255), // Minecart Rails
        _ => fallback_rgba(tile_id, 0xA53C_9E17),
    }
}

/// Map-view color for a Terraria tile ID.
///
/// Uses opaque, approximate Terraria minimap palette colors for iconic vanilla
/// tiles and a deterministic fallback color for unknown IDs.
pub fn tile_map_color(tile_id: u16) -> Color {
    let (r, g, b, a) = tile_map_rgba(tile_id);
    Color::rgba(r, g, b, a)
}

fn wall_map_rgba(wall_id: u16) -> (u8, u8, u8, u8) {
    match wall_id {
        0 => (0, 0, 0, 0),            // No wall
        1 => (112, 112, 112, 255),    // Stone Wall
        2 => (128, 92, 64, 255),      // Dirt Wall
        3 | 4 => (144, 104, 64, 255), // Wood Wall
        7 => (64, 80, 144, 255),      // Blue Dungeon Wall
        8 => (64, 120, 80, 255),      // Green Dungeon Wall
        9 => (152, 72, 120, 255),     // Pink Dungeon Wall
        16 => (72, 54, 40, 255),      // Mud Wall
        40 => (190, 208, 224, 255),   // Snow Wall
        41 => (152, 196, 224, 255),   // Ice Wall
        87 => (144, 116, 56, 255),    // Lihzahrd Brick Wall
        _ => fallback_rgba(wall_id, 0x51ED_270B),
    }
}

/// Map-view color for a Terraria wall ID.
///
/// Wall `0` is transparent (no wall); unknown walls receive a deterministic
/// fallback color.
pub fn wall_map_color(wall_id: u16) -> Color {
    let (r, g, b, a) = wall_map_rgba(wall_id);
    Color::rgba(r, g, b, a)
}

fn liquid_map_rgba(liquid_kind: u8) -> (u8, u8, u8, u8) {
    match liquid_kind {
        0 => (0, 0, 0, 0),
        1 => (64, 128, 255, 255),  // Water
        2 => (255, 96, 32, 255),   // Lava
        3 => (255, 192, 48, 255),  // Honey
        4 => (255, 128, 224, 255), // Shimmer
        other => fallback_rgba(u16::from(other), 0x6C8E_9CF5),
    }
}

/// Map-view color for a Terraria liquid kind (`1` water, `2` lava, `3` honey,
/// `4` shimmer). Kind `0` is transparent (no liquid).
pub fn liquid_map_color(liquid_kind_u8: u8) -> Color {
    let (r, g, b, a) = liquid_map_rgba(liquid_kind_u8);
    Color::rgba(r, g, b, a)
}

/// Per-tile fog-of-war discovery grid with remembered light intensity.
///
/// Each cell stores `0` for unexplored fog or `1..=255` for a discovered tile's
/// remembered brightness. Updates are monotonic: a cell keeps the brightest
/// value ever observed for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MapDiscoveryGrid {
    /// World width in tiles.
    pub width: u32,
    /// World height in tiles.
    pub height: u32,
    cells: Vec<u8>,
}

impl Default for MapDiscoveryGrid {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl MapDiscoveryGrid {
    /// Allocate an unexplored `width` by `height` discovery grid.
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize).checked_mul(height as usize);
        let mut cells = Vec::new();
        if let Some(len) = len {
            if len > 0 && cells.try_reserve_exact(len).is_ok() {
                cells.resize(len, 0);
            }
        }
        Self {
            width,
            height,
            cells,
        }
    }

    /// World width in tiles.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// World height in tiles.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Raw per-tile brightness cells in row-major order.
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    fn cell_index(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 {
            return None;
        }
        let xu = x as u32;
        let yu = y as u32;
        if xu >= self.width || yu >= self.height {
            return None;
        }
        let index = (yu as usize)
            .checked_mul(self.width as usize)?
            .checked_add(xu as usize)?;
        (index < self.cells.len()).then_some(index)
    }

    /// Remembered brightness at a tile (`0` for unexplored or out of bounds).
    pub fn brightness(&self, x: i32, y: i32) -> u8 {
        self.cell_index(x, y).map_or(0, |index| self.cells[index])
    }

    /// Alias for [`Self::brightness`].
    pub fn brightness_at(&self, x: i32, y: i32) -> u8 {
        self.brightness(x, y)
    }

    /// Whether a tile has been discovered (`brightness > 0`).
    pub fn is_discovered(&self, x: i32, y: i32) -> bool {
        self.brightness(x, y) != 0
    }

    /// Reveal one tile with monotonic `max` brightness. Returns `true` only if
    /// the cell transitioned from unexplored to discovered.
    pub fn reveal_tile(&mut self, x: i32, y: i32, brightness: u8) -> bool {
        if brightness == 0 {
            return false;
        }
        let Some(index) = self.cell_index(x, y) else {
            return false;
        };
        let cell = &mut self.cells[index];
        let newly_revealed = *cell == 0;
        if brightness > *cell {
            *cell = brightness;
        }
        newly_revealed
    }

    /// Reveal all in-bounds tiles inside a circle around `(center_x, center_y)`.
    ///
    /// Each cell's brightness is updated monotonically with `max`. Returns the
    /// number of tiles that were previously unexplored.
    pub fn reveal_circle(
        &mut self,
        center_x: i32,
        center_y: i32,
        radius: i32,
        brightness: u8,
    ) -> usize {
        if self.width == 0
            || self.height == 0
            || radius < 0
            || brightness == 0
            || self.cells.is_empty()
        {
            return 0;
        }

        let r = i64::from(radius);
        let cx = i64::from(center_x);
        let cy = i64::from(center_y);
        let world_max_x = (i64::from(self.width) - 1).min(i64::from(i32::MAX));
        let world_max_y = (i64::from(self.height) - 1).min(i64::from(i32::MAX));
        let min_x = (cx - r).max(0);
        let max_x = (cx + r).min(world_max_x);
        let min_y = (cy - r).max(0);
        let max_y = (cy + r).min(world_max_y);
        if min_x > max_x || min_y > max_y {
            return 0;
        }

        let radius_squared = i128::from(radius) * i128::from(radius);
        let cx128 = i128::from(center_x);
        let cy128 = i128::from(center_y);
        let mut newly_revealed = 0;
        for y in min_y..=max_y {
            let dy = i128::from(y) - cy128;
            let dy_squared = dy * dy;
            for x in min_x..=max_x {
                let dx = i128::from(x) - cx128;
                if dx * dx + dy_squared > radius_squared {
                    continue;
                }
                let tile_x = x as i32;
                let tile_y = y as i32;
                if self.reveal_tile(tile_x, tile_y, brightness) {
                    newly_revealed += 1;
                }
            }
        }
        newly_revealed
    }

    /// Reveal every tile at full remembered brightness.
    pub fn reveal_all(&mut self) {
        self.cells.fill(255);
    }

    /// Reset every tile to unexplored fog.
    pub fn clear(&mut self) {
        self.cells.fill(0);
    }

    /// Number of discovered tiles.
    pub fn explored_count(&self) -> usize {
        self.cells
            .iter()
            .filter(|&&brightness| brightness != 0)
            .count()
    }

    /// Alias for [`Self::explored_count`].
    pub fn revealed_count(&self) -> usize {
        self.explored_count()
    }

    /// Fraction of all world tiles discovered, in `0..=1`.
    pub fn explored_fraction(&self) -> f32 {
        let total = self.cells.len();
        if total == 0 {
            0.0
        } else {
            self.explored_count() as f32 / total as f32
        }
    }
}

/// One world tile's visual layers sampled for minimap rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MapCellSample {
    /// Tile ID, or `None` for empty tile space.
    pub tile: Option<u16>,
    /// Background wall ID, or `None` for open air / no wall.
    pub wall: Option<u16>,
    /// Liquid kind (`0` none, `1` water, `2` lava, `3` honey, `4` shimmer).
    pub liquid_kind: u8,
    /// Liquid amount (`0..=255`).
    pub liquid_amount: u8,
}

const SKY_BACKDROP: (u8, u8, u8) = (116, 172, 232);
const UNDERGROUND_BACKDROP: (u8, u8, u8) = (82, 62, 48);
const CAVERN_BACKDROP: (u8, u8, u8) = (46, 40, 40);
const UNDERWORLD_BACKDROP: (u8, u8, u8) = (72, 24, 24);

fn backdrop_for_layer(tile_y: i32, surface_y: i32, rock_y: i32, underworld_y: i32) -> (u8, u8, u8) {
    if tile_y < surface_y {
        SKY_BACKDROP
    } else if tile_y < rock_y {
        UNDERGROUND_BACKDROP
    } else if tile_y < underworld_y {
        CAVERN_BACKDROP
    } else {
        UNDERWORLD_BACKDROP
    }
}

fn floor_to_i32(value: f64) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let floored = value.floor();
    if floored <= f64::from(i32::MIN) {
        i32::MIN
    } else if floored >= f64::from(i32::MAX) {
        i32::MAX
    } else {
        floored as i32
    }
}

fn blend_rgb(base: (u8, u8, u8), tint: (u8, u8, u8), alpha: f32) -> (u8, u8, u8) {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    (
        (f32::from(base.0) * inv + f32::from(tint.0) * a).round() as u8,
        (f32::from(base.1) * inv + f32::from(tint.1) * a).round() as u8,
        (f32::from(base.2) * inv + f32::from(tint.2) * a).round() as u8,
    )
}

/// Render an `out_width` by `out_height` RGBA8 minimap pixel buffer centered on
/// `center_tile`.
///
/// `tiles_per_pixel` controls zoom: `1.0` maps one world tile per output pixel,
/// values below `1.0` zoom in, and values above `1.0` zoom out. Each pixel
/// samples the tile at its center. Unexplored tiles (`brightness == 0`) render
/// as transparent black; discovered tiles composite the layer backdrop, wall,
/// tile, and translucent liquid, then scale by the remembered brightness.
#[allow(clippy::too_many_arguments)]
pub fn render_minimap_rgba(
    out_width: u32,
    out_height: u32,
    center_tile: IVec2,
    tiles_per_pixel: f32,
    surface_y: i32,
    rock_y: i32,
    underworld_y: i32,
    discovery: &MapDiscoveryGrid,
    sample_tile: impl Fn(i32, i32) -> MapCellSample,
) -> Vec<u8> {
    let Some(pixel_count) = (out_width as usize).checked_mul(out_height as usize) else {
        return Vec::new();
    };
    let Some(byte_count) = pixel_count.checked_mul(4) else {
        return Vec::new();
    };
    if byte_count == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    if out.try_reserve_exact(byte_count).is_err() {
        return Vec::new();
    }

    let tpp = if tiles_per_pixel.is_finite() && tiles_per_pixel > 0.0 {
        f64::from(tiles_per_pixel)
    } else {
        1.0
    };
    let half_width = f64::from(out_width) * 0.5;
    let half_height = f64::from(out_height) * 0.5;
    let center_x = f64::from(center_tile.x);
    let center_y = f64::from(center_tile.y);

    for py in 0..out_height {
        let world_y = center_y + (f64::from(py) + 0.5 - half_height) * tpp;
        let tile_y = floor_to_i32(world_y);
        let backdrop = backdrop_for_layer(tile_y, surface_y, rock_y, underworld_y);
        for px in 0..out_width {
            let world_x = center_x + (f64::from(px) + 0.5 - half_width) * tpp;
            let tile_x = floor_to_i32(world_x);
            let brightness = discovery.brightness(tile_x, tile_y);
            if brightness == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }

            let sample = sample_tile(tile_x, tile_y);
            let mut rgb = backdrop;

            if let Some(wall_id) = sample.wall {
                let (r, g, b, a) = wall_map_rgba(wall_id);
                if a != 0 {
                    rgb = if a == 255 {
                        (r, g, b)
                    } else {
                        blend_rgb(rgb, (r, g, b), f32::from(a) / 255.0)
                    };
                }
            }

            if let Some(tile_id) = sample.tile {
                let (r, g, b, a) = tile_map_rgba(tile_id);
                if a != 0 {
                    rgb = if a == 255 {
                        (r, g, b)
                    } else {
                        blend_rgb(rgb, (r, g, b), f32::from(a) / 255.0)
                    };
                }
            }

            if matches!(sample.liquid_kind, 1..=4) && sample.liquid_amount != 0 {
                let (r, g, b, _) = liquid_map_rgba(sample.liquid_kind);
                let alpha = f32::from(sample.liquid_amount) / 255.0 * 0.55;
                rgb = blend_rgb(rgb, (r, g, b), alpha);
            }

            let scale = f32::from(brightness) / 255.0;
            let r = (f32::from(rgb.0) * scale).round().clamp(0.0, 255.0) as u8;
            let g = (f32::from(rgb.1) * scale).round().clamp(0.0, 255.0) as u8;
            let b = (f32::from(rgb.2) * scale).round().clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_vec_close(actual: Vec2, expected: Vec2) {
        assert_close(actual.x, expected.x);
        assert_close(actual.y, expected.y);
    }

    #[test]
    fn modes_cycle_and_visibility() {
        let mut map = MapState::new(100, 50);
        assert_eq!(map.mode, MapMode::Hidden);
        assert!(!map.is_visible());
        assert_eq!(map.cycle_mode(), MapMode::Minimap);
        assert!(map.is_visible());
        assert_eq!(map.cycle_mode(), MapMode::Overlay);
        assert_eq!(map.cycle_mode(), MapMode::Fullscreen);
        assert_eq!(map.cycle_mode(), MapMode::Hidden);
        assert!(!map.is_visible());
        map.set_mode(MapMode::Overlay);
        assert_eq!(map.mode, MapMode::Overlay);
    }

    #[test]
    fn world_to_map_and_inverse() {
        let map = MapState::new(100, 50);
        let viewport = Vec2::new(800.0, 600.0);
        // World center tile maps to viewport center at default zoom and pan.
        assert_vec_close(
            map.world_to_map(IVec2::new(50, 25), viewport),
            Vec2::new(400.0, 300.0),
        );
        assert_vec_close(
            map.world_to_map(IVec2::new(51, 24), viewport),
            Vec2::new(401.0, 299.0),
        );
        assert_eq!(
            map.map_to_world(Vec2::new(401.0, 299.0), viewport),
            IVec2::new(51, 24)
        );

        // Pan shifts all map points; zoom scales around the world center.
        let mut map = map;
        map.pan_by(Vec2::new(10.0, -5.0));
        map.set_zoom(2.0);
        assert_vec_close(
            map.world_to_map(IVec2::new(51, 24), viewport),
            Vec2::new(400.0 + 10.0 + 1.0 * 2.0, 300.0 - 5.0 - 1.0 * 2.0),
        );
        let inverse = map.map_to_world_f32(Vec2::new(412.0, 293.0), viewport);
        assert_vec_close(inverse, Vec2::new(51.0, 24.0));

        // Negative fractional world coordinates floor toward negative infinity.
        let mut map = MapState::new(100, 50);
        map.set_zoom(2.0);
        assert_eq!(
            map.map_to_world(Vec2::new(399.0, 299.0), viewport),
            IVec2::new(49, 24)
        );
    }

    #[test]
    fn zoom_clamps_and_anchor_stays_fixed() {
        let mut map = MapState::new(200, 100);
        map.set_zoom(100.0);
        assert_close(map.effective_zoom(), MAX_MAP_ZOOM);
        map.set_zoom(0.001);
        assert_close(map.effective_zoom(), MIN_MAP_ZOOM);
        map.set_zoom(f32::NAN);
        assert_close(map.effective_zoom(), DEFAULT_MAP_ZOOM);

        map.zoom_by(2.0);
        assert_close(map.effective_zoom(), 2.0);
        map.zoom_by(-1.0);
        map.zoom_by(f32::NAN);
        assert_close(map.effective_zoom(), 2.0);

        let viewport = Vec2::new(800.0, 600.0);
        map.set_pan(Vec2::new(15.0, -20.0));
        let anchor = Vec2::new(620.0, 180.0);
        let before = map.map_to_world_f32(anchor, viewport);
        let zoom = map.zoom_at(1.5, anchor, viewport);
        let after = map.map_to_world_f32(anchor, viewport);
        assert_close(zoom, 3.0);
        assert_vec_close(after, before);

        // Invalid factor leaves zoom unchanged.
        assert_close(map.zoom_at(f32::NAN, anchor, viewport), 3.0);
        assert_close(map.zoom_at(0.0, anchor, viewport), 3.0);
    }

    #[test]
    fn explored_bitset_allocation_and_queries() {
        let mut map = MapState::new(100, 100);
        assert_eq!(map.explored_word_count(), 10_000usize.div_ceil(64));
        assert_eq!(map.explored_words().len(), 157);
        assert_eq!(map.explored_count(), 0);
        assert!(!map.is_explored(IVec2::new(0, 0)));

        assert!(map.mark_explored(IVec2::new(0, 0)));
        assert!(!map.mark_explored(IVec2::new(0, 0)));
        assert!(map.mark_explored(IVec2::new(99, 99)));
        assert!(map.is_explored(IVec2::new(0, 0)));
        assert!(map.is_explored(IVec2::new(99, 99)));
        assert!(!map.is_explored(IVec2::new(100, 99)));
        assert!(!map.is_explored(IVec2::new(-1, 0)));
        assert!(!map.mark_explored(IVec2::new(-1, 0)));
        assert_eq!(map.explored_count(), 2);
        assert_close(map.explored_fraction(), 2.0 / 10_000.0);

        // 64th bit crosses into the second word.
        assert!(map.mark_explored(IVec2::new(64, 0)));
        assert!(map.mark_explored(IVec2::new(63, 0)));
        assert_eq!(map.explored_words()[0], 1u64 | (1u64 << 63));
        assert_eq!(map.explored_words()[1], 1);
    }

    #[test]
    fn mark_explored_radius_clips_to_world_and_counts_new_tiles() {
        let mut map = MapState::new(10, 10);
        // Radius one around (5,5): center plus four cardinal neighbors.
        let marked = map.mark_explored_radius(IVec2::new(5, 5), 1);
        assert_eq!(marked, 5);
        assert_eq!(map.explored_count(), 5);
        assert!(map.is_explored(IVec2::new(5, 5)));
        assert!(map.is_explored(IVec2::new(6, 5)));
        assert!(map.is_explored(IVec2::new(4, 5)));
        assert!(map.is_explored(IVec2::new(5, 6)));
        assert!(map.is_explored(IVec2::new(5, 4)));
        assert!(!map.is_explored(IVec2::new(6, 6)));
        // Repeating the same radius marks nothing new.
        assert_eq!(map.mark_explored_radius(IVec2::new(5, 5), 1), 0);

        // Corner clipping with radius two includes six in-bounds tiles.
        let mut corner = MapState::new(10, 10);
        assert_eq!(corner.mark_explored_radius(IVec2::new(0, 0), 2), 6);
        assert!(corner.is_explored(IVec2::new(2, 0)));
        assert!(corner.is_explored(IVec2::new(0, 2)));
        assert!(corner.is_explored(IVec2::new(1, 1)));
        assert!(!corner.is_explored(IVec2::new(2, 1)));

        // Entirely out-of-bounds centers mark nothing.
        assert_eq!(corner.mark_explored_radius(IVec2::new(-50, -50), 2), 0);
        assert_eq!(corner.mark_explored_radius(IVec2::new(50, 50), 2), 0);

        // Rect query and clear.
        assert_eq!(corner.explored_in_rect(Rect::new(0, 0, 2, 2)), 4);
        assert_eq!(corner.explored_in_rect(Rect::new(-5, -5, 50, 50)), 6);
        corner.clear_explored();
        assert_eq!(corner.explored_count(), 0);
    }

    #[test]
    fn zero_sized_world_is_safe() {
        let mut map = MapState::default();
        assert_eq!(map.explored_word_count(), 0);
        assert_eq!(map.mark_explored_radius(IVec2::new(0, 0), 5), 0);
        assert_eq!(map.explored_count(), 0);
        assert_close(map.explored_fraction(), 0.0);
        assert!(!map.is_explored(IVec2::new(0, 0)));
    }

    #[test]
    fn iconic_tile_wall_and_liquid_colors() {
        // Iconic vanilla tile colors.
        assert_eq!(tile_map_color(0), Color::rgba(151, 107, 75, 255)); // Dirt
        assert_eq!(tile_map_color(1), Color::rgba(128, 128, 128, 255)); // Stone
        assert_eq!(tile_map_color(2), Color::rgba(74, 127, 59, 255)); // Grass
        assert_eq!(tile_map_color(4), Color::rgba(255, 216, 0, 255)); // Torch
        assert_eq!(tile_map_color(53), Color::rgba(218, 196, 128, 255)); // Sand
        assert_eq!(tile_map_color(57), Color::rgba(110, 102, 102, 255)); // Ash
        assert_eq!(tile_map_color(147), Color::rgba(232, 240, 248, 255)); // Snow
        assert_eq!(tile_map_color(161), Color::rgba(152, 204, 240, 255)); // Ice
        assert_eq!(tile_map_color(189), Color::rgba(236, 240, 248, 255)); // Cloud
        assert_eq!(tile_map_color(226), Color::rgba(168, 136, 64, 255)); // Lihzahrd
        assert_eq!(tile_map_color(236), Color::rgba(255, 196, 64, 255)); // Life Fruit
        assert_eq!(tile_map_color(238), Color::rgba(255, 96, 192, 255)); // Plantera Bulb
        assert_eq!(tile_map_color(21), Color::rgba(208, 152, 48, 255)); // Chest
        assert_eq!(tile_map_color(12), Color::rgba(255, 80, 120, 255)); // Life Crystal
        assert_eq!(tile_map_color(19), Color::rgba(168, 120, 72, 255)); // Platforms
        assert_eq!(tile_map_color(314), Color::rgba(148, 148, 156, 255)); // Rails

        // Dungeon brick variants stay distinct.
        assert_ne!(tile_map_color(41), tile_map_color(43));
        assert_ne!(tile_map_color(43), tile_map_color(44));
        assert_ne!(tile_map_color(41), tile_map_color(44));

        // Ores and biome variants are all opaque and distinct.
        let required = [
            5u16, 6, 7, 8, 9, 22, 23, 25, 37, 41, 43, 44, 58, 59, 60, 70, 109, 117, 185, 186, 187,
            188, 199, 203, 204, 211, 221, 222, 223, 224, 225,
        ];
        for id in required {
            assert_eq!(tile_map_rgba(id).3, 255, "tile {id} must be opaque");
        }
        assert_ne!(tile_map_color(6), tile_map_color(7));
        assert_ne!(tile_map_color(221), tile_map_color(222));
        assert_ne!(tile_map_color(23), tile_map_color(199));
        assert_ne!(tile_map_color(23), tile_map_color(109));
        assert_ne!(tile_map_color(70), tile_map_color(2));

        // Deterministic fallback for arbitrary unknown tile IDs.
        assert_eq!(tile_map_color(4000), tile_map_color(4000));
        assert_ne!(tile_map_color(4000), tile_map_color(4001));
        assert_eq!(tile_map_rgba(4000).3, 255);

        // Walls: no wall is transparent, common vanilla walls are opaque.
        assert_eq!(wall_map_color(0), Color::rgba(0, 0, 0, 0));
        assert_eq!(wall_map_color(1), Color::rgba(112, 112, 112, 255));
        assert_eq!(wall_map_color(2), Color::rgba(128, 92, 64, 255));
        assert_eq!(wall_map_color(4), Color::rgba(144, 104, 64, 255));
        assert_eq!(wall_map_color(87), Color::rgba(144, 116, 56, 255));
        assert_ne!(wall_map_color(7), wall_map_color(8));
        assert_eq!(wall_map_color(5000), wall_map_color(5000));
        assert_eq!(wall_map_rgba(5000).3, 255);

        // Liquids: water/lava/honey/shimmer palette.
        assert_eq!(liquid_map_color(0), Color::rgba(0, 0, 0, 0));
        assert_eq!(liquid_map_color(1), Color::rgba(64, 128, 255, 255));
        assert_eq!(liquid_map_color(2), Color::rgba(255, 96, 32, 255));
        assert_eq!(liquid_map_color(3), Color::rgba(255, 192, 48, 255));
        assert_eq!(liquid_map_color(4), Color::rgba(255, 128, 224, 255));
        assert_ne!(liquid_map_color(1), liquid_map_color(2));
        assert_ne!(liquid_map_color(3), liquid_map_color(4));
    }

    #[test]
    fn discovery_grid_monotonic_reveal_and_fraction() {
        let mut grid = MapDiscoveryGrid::new(10, 10);
        assert_eq!(grid.width(), 10);
        assert_eq!(grid.height(), 10);
        assert_close(grid.explored_fraction(), 0.0);
        assert_eq!(grid.brightness(5, 5), 0);
        assert!(!grid.is_discovered(5, 5));

        // radius 2 covers 13 tiles (dx^2 + dy^2 <= 4).
        assert_eq!(grid.reveal_circle(5, 5, 2, 128), 13);
        assert_eq!(grid.explored_count(), 13);
        assert_eq!(grid.revealed_count(), 13);
        assert_close(grid.explored_fraction(), 13.0 / 100.0);
        assert_eq!(grid.brightness(5, 5), 128);
        assert!(grid.is_discovered(5, 5));
        assert!(grid.is_discovered(7, 5));
        assert!(!grid.is_discovered(7, 7));

        // Re-revealing never lowers remembered light or counts again.
        assert_eq!(grid.reveal_circle(5, 5, 2, 64), 0);
        assert_eq!(grid.brightness(5, 5), 128);
        assert_eq!(grid.reveal_circle(5, 5, 2, 255), 0);
        assert_eq!(grid.brightness(5, 5), 255);
        assert_eq!(grid.explored_count(), 13);

        // Radius zero reveals only the center; out-of-bounds and zero
        // brightness or negative radius reveal nothing.
        let mut small = MapDiscoveryGrid::new(3, 3);
        assert_eq!(small.reveal_circle(1, 1, 0, 90), 1);
        assert_eq!(small.brightness(1, 1), 90);
        assert_eq!(small.reveal_circle(-10, -10, 5, 255), 0);
        assert_eq!(small.reveal_circle(1, 1, -1, 255), 0);
        assert_eq!(small.reveal_circle(1, 1, 5, 0), 0);
        assert_eq!(small.brightness(1, 1), 90);

        // Clipping at world corner.
        let mut corner = MapDiscoveryGrid::new(5, 5);
        assert_eq!(corner.reveal_circle(0, 0, 2, 200), 6);
        assert_eq!(corner.brightness(2, 0), 200);
        assert_eq!(corner.brightness(0, 2), 200);
        assert_eq!(corner.brightness(2, 2), 0);
        assert_eq!(corner.brightness(5, 0), 0);

        // Full reveal and clear.
        small.reveal_all();
        assert_close(small.explored_fraction(), 1.0);
        assert_eq!(small.brightness(0, 0), 255);
        assert_eq!(small.brightness(2, 2), 255);
        small.clear();
        assert_eq!(small.explored_count(), 0);
        assert_close(small.explored_fraction(), 0.0);

        // Zero-sized grids are safe.
        let mut empty = MapDiscoveryGrid::default();
        assert_eq!(empty.reveal_circle(0, 0, 10, 255), 0);
        assert_close(empty.explored_fraction(), 0.0);
        empty.reveal_all();
        assert_close(empty.explored_fraction(), 0.0);
        assert_eq!(empty.brightness(0, 0), 0);
    }

    fn render_one(
        center_tile: IVec2,
        surface_y: i32,
        rock_y: i32,
        underworld_y: i32,
        discovery: &MapDiscoveryGrid,
        sample: MapCellSample,
    ) -> [u8; 4] {
        let buffer = render_minimap_rgba(
            1,
            1,
            center_tile,
            1.0,
            surface_y,
            rock_y,
            underworld_y,
            discovery,
            |_, _| sample,
        );
        assert_eq!(buffer.len(), 4);
        [buffer[0], buffer[1], buffer[2], buffer[3]]
    }

    #[test]
    fn minimap_rgba_fog_mask_and_layer_backdrops() {
        // Zero-sized output is empty.
        let mut empty_grid = MapDiscoveryGrid::new(64, 64);
        let empty = render_minimap_rgba(
            0,
            4,
            IVec2::new(0, 0),
            1.0,
            0,
            10,
            20,
            &empty_grid,
            |_, _| MapCellSample::default(),
        );
        assert!(empty.is_empty());

        // Unexplored cells are transparent black and do not sample tiles.
        let fog = render_minimap_rgba(
            3,
            2,
            IVec2::new(1, 1),
            1.0,
            0,
            10,
            20,
            &empty_grid,
            |_, _| panic!("unexplored pixels must be masked before sampling"),
        );
        assert_eq!(fog.len(), 3 * 2 * 4);
        assert!(fog.chunks_exact(4).all(|pixel| pixel == [0, 0, 0, 0]));

        // Backdrop depends on world layer boundaries.
        empty_grid.reveal_all();
        let sample = MapCellSample::default();
        assert_eq!(
            render_one(IVec2::new(1, 9), 10, 20, 30, &empty_grid, sample),
            [116, 172, 232, 255]
        );
        assert_eq!(
            render_one(IVec2::new(1, 10), 10, 20, 30, &empty_grid, sample),
            [82, 62, 48, 255]
        );
        assert_eq!(
            render_one(IVec2::new(1, 20), 10, 20, 30, &empty_grid, sample),
            [46, 40, 40, 255]
        );
        assert_eq!(
            render_one(IVec2::new(1, 30), 10, 20, 30, &empty_grid, sample),
            [72, 24, 24, 255]
        );

        // Wall, tile override, and translucency.
        assert_eq!(
            render_one(
                IVec2::new(1, 5),
                10,
                20,
                30,
                &empty_grid,
                MapCellSample {
                    tile: None,
                    wall: Some(1),
                    liquid_kind: 0,
                    liquid_amount: 0,
                }
            ),
            [112, 112, 112, 255]
        );
        assert_eq!(
            render_one(
                IVec2::new(1, 5),
                10,
                20,
                30,
                &empty_grid,
                MapCellSample {
                    tile: Some(0),
                    wall: Some(1),
                    liquid_kind: 0,
                    liquid_amount: 0,
                }
            ),
            [151, 107, 75, 255]
        );

        // Liquid tint blends over the underlying tile/backdrop.
        let mut lit = MapDiscoveryGrid::new(64, 64);
        lit.reveal_all();
        let expected_water = blend_rgb((116, 172, 232), (64, 128, 255), 0.55);
        let water_pixel = render_one(
            IVec2::new(1, 5),
            10,
            20,
            30,
            &lit,
            MapCellSample {
                tile: None,
                wall: None,
                liquid_kind: 1,
                liquid_amount: 255,
            },
        );
        assert_eq!(
            water_pixel,
            [expected_water.0, expected_water.1, expected_water.2, 255]
        );
        let no_liquid = render_one(
            IVec2::new(1, 5),
            10,
            20,
            30,
            &lit,
            MapCellSample {
                tile: None,
                wall: None,
                liquid_kind: 1,
                liquid_amount: 0,
            },
        );
        assert_ne!(water_pixel, no_liquid);

        // Remembered brightness scales the composited pixel.
        let mut dim = MapDiscoveryGrid::new(64, 64);
        assert_eq!(dim.reveal_circle(1, 5, 0, 128), 1);
        let dim_pixel = render_one(
            IVec2::new(1, 5),
            10,
            20,
            30,
            &dim,
            MapCellSample {
                tile: Some(0),
                wall: None,
                liquid_kind: 0,
                liquid_amount: 0,
            },
        );
        assert_eq!(
            dim_pixel,
            [
                (151.0_f32 * 128.0 / 255.0).round() as u8,
                (107.0_f32 * 128.0 / 255.0).round() as u8,
                (75.0_f32 * 128.0 / 255.0).round() as u8,
                255,
            ]
        );
        assert_eq!(dim_pixel[3], 255);
    }

    #[test]
    fn minimap_rgba_zoom_scaling_and_center_mapping() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let grid = MapDiscoveryGrid::new(32, 32);
        let mut grid = grid;
        grid.reveal_all();

        // 1:1 zoom around an integer tile center samples x-1, x, x+1.
        let sampled = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&sampled);
        let buffer = render_minimap_rgba(
            3,
            3,
            IVec2::new(8, 8),
            1.0,
            100,
            200,
            300,
            &grid,
            move |x, y| {
                recorder.borrow_mut().push((x, y));
                MapCellSample {
                    tile: Some(1),
                    wall: None,
                    liquid_kind: 0,
                    liquid_amount: 0,
                }
            },
        );
        assert_eq!(buffer.len(), 3 * 3 * 4);
        let coords = sampled.borrow().clone();
        assert_eq!(coords.len(), 9);
        assert_eq!(&coords[0..3], &[(7, 7), (8, 7), (9, 7)]);
        assert_eq!(&coords[3..6], &[(7, 8), (8, 8), (9, 8)]);
        assert_eq!(&coords[6..9], &[(7, 9), (8, 9), (9, 9)]);

        // Zooming out (2 tiles per pixel) spans two tiles per output pixel.
        let sampled = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&sampled);
        let buffer = render_minimap_rgba(
            4,
            1,
            IVec2::new(8, 8),
            2.0,
            100,
            200,
            300,
            &grid,
            move |x, y| {
                recorder.borrow_mut().push((x, y));
                MapCellSample::default()
            },
        );
        assert_eq!(buffer.len(), 4 * 4);
        assert_eq!(
            sampled.borrow().as_slice(),
            &[(5, 8), (7, 8), (9, 8), (11, 8)]
        );

        // Zooming in (0.5 tiles per pixel) repeats tiles across pixels.
        let sampled = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&sampled);
        let _ = render_minimap_rgba(
            3,
            1,
            IVec2::new(8, 8),
            0.5,
            100,
            200,
            300,
            &grid,
            move |x, y| {
                recorder.borrow_mut().push((x, y));
                MapCellSample::default()
            },
        );
        assert_eq!(sampled.borrow().as_slice(), &[(7, 8), (8, 8), (8, 8)]);

        // Invalid/non-finite tiles_per_pixel falls back to 1.0 safely.
        for tpp in [0.0, -4.0, f32::NAN, f32::INFINITY] {
            let buffer =
                render_minimap_rgba(1, 1, IVec2::new(4, 4), tpp, 100, 200, 300, &grid, |_, _| {
                    MapCellSample::default()
                });
            assert_eq!(buffer.len(), 4);
        }

        // Extreme center coordinates saturate instead of panicking.
        let buffer = render_minimap_rgba(
            2,
            2,
            IVec2::new(i32::MAX, i32::MIN),
            1.0,
            0,
            10,
            20,
            &grid,
            |_, _| MapCellSample::default(),
        );
        assert_eq!(buffer.len(), 16);
    }
}
