//! Map views and navigation.
//!
//! [`MapState`] tracks the map display mode, pan/zoom transform, and a compact
//! explored-tile bitset. World tile coordinates are mapped into viewport pixels
//! around the world center: `viewport / 2 + pan + (world - world_center) * zoom`.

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
}
