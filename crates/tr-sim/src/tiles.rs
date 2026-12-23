//! Tile grid storage, coordinates, and mutation tracking.

use alloc::vec;
use alloc::vec::Vec;
use tr_core::{IVec2, Rect, TileId, WallId};

/// Pixel size of one tile on the simulation grid.
pub const TILE_SIZE: i32 = 16;
/// Floating-point pixel size of one tile.
pub const TILE_SIZE_F32: f32 = 16.0;

/// Read-only queries for a simulation snapshot.
pub trait TileGrid {
    /// Return the active tile, or `None` for empty or out-of-bounds cells.
    fn tile_at(&self, position: tr_core::IVec2) -> Option<tr_core::TileId>;
}

/// Terrain slope shape of a solid tile. Coordinates are local pixels in the
/// half-open tile square `0..16` on both axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Slope {
    /// A full solid square.
    #[default]
    Full = 0,
    /// The lower half of the tile is solid.
    HalfBrick = 1,
    /// The upper-right triangle (`x >= y`) is solid.
    TopRight = 2,
    /// The upper-left triangle (`x + y <= 16`) is solid.
    TopLeft = 3,
    /// The lower-right triangle (`x + y >= 16`) is solid.
    BottomRight = 4,
    /// The lower-left triangle (`y >= x`) is solid.
    BottomLeft = 5,
}

impl Slope {
    /// Every slope variant in discriminant order.
    pub const ALL: [Self; 6] = [
        Self::Full,
        Self::HalfBrick,
        Self::TopRight,
        Self::TopLeft,
        Self::BottomRight,
        Self::BottomLeft,
    ];

    /// Whether the shape fills the whole tile square.
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// Whether the shape is one of the four triangular slopes.
    pub const fn is_triangular(self) -> bool {
        matches!(
            self,
            Self::TopRight | Self::TopLeft | Self::BottomRight | Self::BottomLeft
        )
    }

    /// Test whether a local tile pixel is inside the solid region.
    ///
    /// Coordinates outside the tile square are clamped to its bounds.
    pub fn solid_at(self, local_x: f32, local_y: f32) -> bool {
        let x = local_x.clamp(0.0, TILE_SIZE_F32);
        let y = local_y.clamp(0.0, TILE_SIZE_F32);
        match self {
            Self::Full => true,
            Self::HalfBrick => y >= 8.0,
            Self::TopRight => x >= y,
            Self::TopLeft => x + y <= 16.0,
            Self::BottomRight => x + y >= 16.0,
            Self::BottomLeft => y >= x,
        }
    }

    /// Topmost solid height at a local horizontal coordinate in pixels.
    ///
    /// This is the floor-surface interpolation used by physics. For top
    /// triangles the top edge is solid across the tile width, so they report
    /// zero. Bottom triangles report a continuous ramp from 0 to 16 pixels.
    pub fn floor_height(self, local_x: f32) -> f32 {
        let x = local_x.clamp(0.0, TILE_SIZE_F32);
        match self {
            Self::Full | Self::TopRight | Self::TopLeft => 0.0,
            Self::HalfBrick => 8.0,
            Self::BottomRight => 16.0 - x,
            Self::BottomLeft => x,
        }
    }

    /// Test whether an axis-aligned local rectangle intersects the solid
    /// region. Touching boundaries do not count as intersection.
    pub fn intersects_aabb(self, min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> bool {
        let min_x = min_x.max(0.0);
        let min_y = min_y.max(0.0);
        let max_x = max_x.min(16.0);
        let max_y = max_y.min(16.0);
        if min_x >= max_x || min_y >= max_y {
            return false;
        }
        match self {
            Self::Full => true,
            Self::HalfBrick => max_y > 8.0 && min_y < 16.0,
            Self::TopRight => triangle_intersects_aabb(
                [(0.0, 0.0), (16.0, 0.0), (16.0, 16.0)],
                min_x,
                min_y,
                max_x,
                max_y,
            ),
            Self::TopLeft => triangle_intersects_aabb(
                [(0.0, 0.0), (16.0, 0.0), (0.0, 16.0)],
                min_x,
                min_y,
                max_x,
                max_y,
            ),
            Self::BottomRight => triangle_intersects_aabb(
                [(16.0, 0.0), (16.0, 16.0), (0.0, 16.0)],
                min_x,
                min_y,
                max_x,
                max_y,
            ),
            Self::BottomLeft => triangle_intersects_aabb(
                [(0.0, 0.0), (0.0, 16.0), (16.0, 16.0)],
                min_x,
                min_y,
                max_x,
                max_y,
            ),
        }
    }
}

/// Separating-axis test between a triangle and an axis-aligned rectangle.
fn triangle_intersects_aabb(
    vertices: [(f32, f32); 3],
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    // The rectangle contributes the x and y axes. Each triangle edge
    // contributes its perpendicular axis. A strict separation means no
    // overlap; touching edges are not collisions.
    let rect = [
        (min_x, min_y),
        (max_x, min_y),
        (max_x, max_y),
        (min_x, max_y),
    ];
    for (i, j) in [(0usize, 1usize), (1, 2), (2, 0)] {
        let (x0, y0) = vertices[i];
        let (x1, y1) = vertices[j];
        let axis_x = -(y1 - y0);
        let axis_y = x1 - x0;
        if axis_x == 0.0 && axis_y == 0.0 {
            continue;
        }
        let (tri_min, tri_max) = project_triangle(&vertices, axis_x, axis_y);
        let (rect_min, rect_max) = project_rect(&rect, axis_x, axis_y);
        if tri_max <= rect_min || rect_max <= tri_min {
            return false;
        }
    }
    true
}

fn project_triangle(vertices: &[(f32, f32); 3], axis_x: f32, axis_y: f32) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &(x, y) in vertices {
        let projection = x * axis_x + y * axis_y;
        min = min.min(projection);
        max = max.max(projection);
    }
    (min, max)
}

fn project_rect(rect: &[(f32, f32); 4], axis_x: f32, axis_y: f32) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &(x, y) in rect {
        let projection = x * axis_x + y * axis_y;
        min = min.min(projection);
        max = max.max(projection);
    }
    (min, max)
}

/// A liquid present in a tile cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LiquidKind {
    /// No liquid.
    #[default]
    None = 0,
    /// Standard water.
    Water = 1,
    /// Lava.
    Lava = 2,
    /// Honey.
    Honey = 3,
    /// Shimmer.
    Shimmer = 4,
}

impl LiquidKind {
    /// Every real liquid kind.
    pub const ACTIVE: [Self; 4] = [Self::Water, Self::Lava, Self::Honey, Self::Shimmer];

    /// Whether this is a real liquid rather than empty space.
    pub const fn is_liquid(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Relative resistance to flow. Water is the baseline at one.
    pub const fn viscosity(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Water => 1,
            Self::Lava => 3,
            Self::Honey => 6,
            Self::Shimmer => 2,
        }
    }
}

/// Bit flags for optional tile coatings.
pub mod coating {
    /// Illuminant coating.
    pub const ILLUMINANT: u8 = 1 << 0;
    /// Invisible coating.
    pub const INVISIBLE: u8 = 1 << 1;
    /// Echo coating.
    pub const ECHO: u8 = 1 << 2;
    /// Grates highlight coating.
    pub const GRATES: u8 = 1 << 3;
}

/// One tile grid cell with tile, wall, framing, liquid, wiring, and paint data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileCell {
    /// Active foreground tile.
    pub active: Option<TileId>,
    /// Active background wall.
    pub wall: Option<WallId>,
    /// Horizontal sprite frame offset in pixels (multiples of 18).
    pub frame_x: i16,
    /// Vertical sprite frame offset in pixels (multiples of 18).
    pub frame_y: i16,
    /// Liquid kind stored in this cell.
    pub liquid_kind: LiquidKind,
    /// Liquid amount, 0 through 255.
    pub liquid_amount: u8,
    /// Terrain slope orientation.
    pub slope: Slope,
    /// Whether the tile is currently actuated (non-solid).
    pub actuated: bool,
    /// Whether an actuator is placed in this cell.
    pub actuator: bool,
    /// Four wire flags in red, blue, green, yellow order.
    pub wires: [bool; 4],
    /// Tile paint ID, zero for unpainted.
    pub tile_paint: u8,
    /// Wall paint ID, zero for unpainted.
    pub wall_paint: u8,
    /// Bit flags from [`coating`].
    pub coatings: u8,
}

impl Default for TileCell {
    fn default() -> Self {
        Self {
            active: None,
            wall: None,
            frame_x: 0,
            frame_y: 0,
            liquid_kind: LiquidKind::None,
            liquid_amount: 0,
            slope: Slope::Full,
            actuated: false,
            actuator: false,
            wires: [false; 4],
            tile_paint: 0,
            wall_paint: 0,
            coatings: 0,
        }
    }
}

impl TileCell {
    /// Empty cell with default flags.
    pub const fn empty() -> Self {
        Self {
            active: None,
            wall: None,
            frame_x: 0,
            frame_y: 0,
            liquid_kind: LiquidKind::None,
            liquid_amount: 0,
            slope: Slope::Full,
            actuated: false,
            actuator: false,
            wires: [false; 4],
            tile_paint: 0,
            wall_paint: 0,
            coatings: 0,
        }
    }

    /// Whether a wire of color `0..=3` is set. Out-of-range indices are false.
    pub fn has_wire(&self, color: usize) -> bool {
        self.wires.get(color).copied().unwrap_or(false)
    }

    /// Set or clear one of the four wires.
    pub fn set_wire(&mut self, color: usize, enabled: bool) -> bool {
        if let Some(slot) = self.wires.get_mut(color) {
            let changed = *slot != enabled;
            *slot = enabled;
            changed
        } else {
            false
        }
    }

    /// Whether a coating flag is present.
    pub const fn has_coating(&self, flag: u8) -> bool {
        self.coatings & flag != 0
    }
}

/// Dense mutable tile grid with deterministic dirty-cell tracking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldTiles {
    width: usize,
    height: usize,
    cells: Vec<TileCell>,
    dirty_flags: Vec<bool>,
    dirty_positions: Vec<IVec2>,
}

impl WorldTiles {
    /// Allocate an empty grid. Both dimensions may be zero.
    pub fn new(width: usize, height: usize) -> Self {
        let len = width.checked_mul(height).unwrap_or(0);
        let cells = vec![TileCell::empty(); len];
        let dirty_flags = vec![false; len];
        Self {
            width,
            height,
            cells,
            dirty_flags,
            dirty_positions: Vec::new(),
        }
    }

    /// Grid width in tiles.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Grid height in tiles.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Number of cells.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Whether the grid contains no cells.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Whether a coordinate lies inside the grid.
    pub fn in_bounds(&self, position: IVec2) -> bool {
        position.x >= 0
            && position.y >= 0
            && (position.x as usize) < self.width
            && (position.y as usize) < self.height
    }

    fn index(&self, position: IVec2) -> Option<usize> {
        if self.in_bounds(position) {
            Some(position.y as usize * self.width + position.x as usize)
        } else {
            None
        }
    }

    /// Width and height as a half-open rectangle starting at the origin.
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width as u32, self.height as u32)
    }

    /// Immutable cell lookup.
    pub fn get(&self, position: IVec2) -> Option<&TileCell> {
        self.index(position).and_then(|index| self.cells.get(index))
    }

    /// Mutable cell lookup. Marks the cell dirty because it may be modified.
    pub fn get_mut(&mut self, position: IVec2) -> Option<&mut TileCell> {
        let index = self.index(position)?;
        self.mark_dirty_index(index, position);
        self.cells.get_mut(index)
    }

    /// All cells in row-major order.
    pub fn cells(&self) -> &[TileCell] {
        &self.cells
    }

    /// Set or clear the active tile. Returns whether the cell changed.
    pub fn set_tile(&mut self, position: IVec2, tile: TileId) -> bool {
        self.set_tile_opt(position, Some(tile))
    }

    /// Set or clear the active tile using an optional ID. Returns whether the
    /// cell changed.
    pub fn set_tile_opt(&mut self, position: IVec2, tile: Option<TileId>) -> bool {
        let Some(index) = self.index(position) else {
            return false;
        };
        if self.cells[index].active == tile {
            return false;
        }
        self.cells[index].active = tile;
        self.mark_dirty_index(index, position);
        true
    }

    /// Remove the active tile. Returns whether the cell changed.
    pub fn clear_tile(&mut self, position: IVec2) -> bool {
        self.set_tile_opt(position, None)
    }

    /// Set or clear the background wall. Returns whether the cell changed.
    pub fn set_wall(&mut self, position: IVec2, wall: Option<WallId>) -> bool {
        let Some(index) = self.index(position) else {
            return false;
        };
        if self.cells[index].wall == wall {
            return false;
        }
        self.cells[index].wall = wall;
        self.mark_dirty_index(index, position);
        true
    }

    /// Set the slope orientation. Returns whether the cell changed.
    pub fn set_slope(&mut self, position: IVec2, slope: Slope) -> bool {
        let Some(index) = self.index(position) else {
            return false;
        };
        if self.cells[index].slope == slope {
            return false;
        }
        self.cells[index].slope = slope;
        self.mark_dirty_index(index, position);
        true
    }

    /// Set the liquid kind and amount. A `None` kind always clears the amount.
    pub fn set_liquid(&mut self, position: IVec2, kind: LiquidKind, amount: u8) -> bool {
        let Some(index) = self.index(position) else {
            return false;
        };
        let clean_kind = if kind == LiquidKind::None || amount == 0 {
            LiquidKind::None
        } else {
            kind
        };
        let clean_amount = if clean_kind == LiquidKind::None {
            0
        } else {
            amount
        };
        let cell = &mut self.cells[index];
        if cell.liquid_kind == clean_kind && cell.liquid_amount == clean_amount {
            return false;
        }
        cell.liquid_kind = clean_kind;
        cell.liquid_amount = clean_amount;
        self.mark_dirty_index(index, position);
        true
    }

    /// Remove any liquid from a cell.
    pub fn clear_liquid(&mut self, position: IVec2) -> bool {
        self.set_liquid(position, LiquidKind::None, 0)
    }

    /// Set the 18-pixel framing offsets. Returns whether the cell changed.
    pub fn set_frame(&mut self, position: IVec2, frame_x: i16, frame_y: i16) -> bool {
        let Some(index) = self.index(position) else {
            return false;
        };
        let cell = &mut self.cells[index];
        if cell.frame_x == frame_x && cell.frame_y == frame_y {
            return false;
        }
        cell.frame_x = frame_x;
        cell.frame_y = frame_y;
        self.mark_dirty_index(index, position);
        true
    }

    /// Mark a cell dirty. Out-of-bounds coordinates are ignored.
    pub fn mark_dirty(&mut self, position: IVec2) {
        if let Some(index) = self.index(position) {
            self.mark_dirty_index(index, position);
        }
    }

    fn mark_dirty_index(&mut self, index: usize, position: IVec2) {
        if !self.dirty_flags[index] {
            self.dirty_flags[index] = true;
            self.dirty_positions.push(position);
        }
    }

    /// Whether a cell is currently marked dirty.
    pub fn is_dirty(&self, position: IVec2) -> bool {
        self.index(position)
            .map(|index| self.dirty_flags[index])
            .unwrap_or(false)
    }

    /// Dirty positions in mutation order.
    pub fn dirty_positions(&self) -> &[IVec2] {
        &self.dirty_positions
    }

    /// Whether any dirty cells are recorded.
    pub fn has_dirty(&self) -> bool {
        !self.dirty_positions.is_empty()
    }

    /// Bounding rectangle of all dirty cells, if any.
    pub fn dirty_bounds(&self) -> Option<Rect> {
        let first = *self.dirty_positions.first()?;
        let mut min_x = first.x;
        let mut min_y = first.y;
        let mut max_x = first.x;
        let mut max_y = first.y;
        for position in &self.dirty_positions[1..] {
            min_x = min_x.min(position.x);
            min_y = min_y.min(position.y);
            max_x = max_x.max(position.x);
            max_y = max_y.max(position.y);
        }
        Some(Rect::new(
            min_x,
            min_y,
            (max_x - min_x + 1) as u32,
            (max_y - min_y + 1) as u32,
        ))
    }

    /// Clear dirty flags and positions.
    pub fn clear_dirty(&mut self) {
        let positions = core::mem::take(&mut self.dirty_positions);
        for position in positions {
            if let Some(index) = self.index(position) {
                self.dirty_flags[index] = false;
            }
        }
    }

    /// Take the dirty positions and reset dirty tracking.
    pub fn take_dirty(&mut self) -> Vec<IVec2> {
        let positions = core::mem::take(&mut self.dirty_positions);
        for position in &positions {
            if let Some(index) = self.index(*position) {
                self.dirty_flags[index] = false;
            }
        }
        positions
    }
}

impl TileGrid for WorldTiles {
    fn tile_at(&self, position: IVec2) -> Option<TileId> {
        self.get(position).and_then(|cell| cell.active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    #[test]
    fn new_grid_is_empty_and_bounds_checked() {
        let grid = WorldTiles::new(4, 3);
        assert_eq!(grid.width(), 4);
        assert_eq!(grid.height(), 3);
        assert_eq!(grid.len(), 12);
        assert!(!grid.is_empty());
        assert!(grid.in_bounds(IVec2::new(3, 2)));
        assert!(!grid.in_bounds(IVec2::new(4, 2)));
        assert!(!grid.in_bounds(IVec2::new(-1, 0)));
        assert_eq!(grid.get(IVec2::new(0, 0)), Some(&TileCell::empty()));
        assert_eq!(grid.get(IVec2::new(9, 9)), None);
    }

    #[test]
    fn set_clear_and_trait_queries() {
        let mut grid = WorldTiles::new(3, 3);
        let position = IVec2::new(1, 2);
        let id = tile(1);
        assert!(grid.set_tile(position, id));
        assert!(!grid.set_tile(position, id));
        assert_eq!(grid.get(position).unwrap().active, Some(id));
        assert_eq!(grid.tile_at(position), Some(id));
        assert_eq!(grid.tile_at(IVec2::new(-1, 0)), None);
        assert!(grid.clear_tile(position));
        assert_eq!(grid.tile_at(position), None);
        assert!(!grid.clear_tile(position));
    }

    #[test]
    fn dirty_tracking_deduplicates_and_reports_bounds() {
        let mut grid = WorldTiles::new(6, 5);
        assert!(!grid.has_dirty());
        assert_eq!(grid.dirty_bounds(), None);
        grid.set_tile(IVec2::new(1, 1), tile(2));
        grid.set_tile(IVec2::new(4, 3), tile(3));
        grid.mark_dirty(IVec2::new(1, 1));
        assert_eq!(grid.dirty_positions().len(), 2);
        assert!(grid.is_dirty(IVec2::new(4, 3)));
        assert_eq!(grid.dirty_bounds(), Some(Rect::new(1, 1, 4, 3)));
        let taken = grid.take_dirty();
        assert_eq!(taken, [IVec2::new(1, 1), IVec2::new(4, 3)]);
        assert!(!grid.has_dirty());
        assert!(!grid.is_dirty(IVec2::new(4, 3)));
    }

    #[test]
    fn get_mut_marks_dirty_and_liquid_normalizes_empty() {
        let mut grid = WorldTiles::new(2, 2);
        let pos = IVec2::new(1, 0);
        assert!(grid.get_mut(pos).is_some());
        assert!(grid.is_dirty(pos));
        grid.clear_dirty();
        assert!(grid.set_liquid(pos, LiquidKind::Water, 128));
        assert_eq!(grid.get(pos).unwrap().liquid_kind, LiquidKind::Water);
        assert_eq!(grid.get(pos).unwrap().liquid_amount, 128);
        assert!(grid.set_liquid(pos, LiquidKind::Lava, 0));
        assert_eq!(grid.get(pos).unwrap().liquid_kind, LiquidKind::None);
        assert_eq!(grid.get(pos).unwrap().liquid_amount, 0);
    }

    #[test]
    fn cell_helpers_and_wire_flags() {
        let mut cell = TileCell::empty();
        assert_eq!(cell, TileCell::default());
        assert!(!cell.has_wire(0));
        assert!(cell.set_wire(2, true));
        assert!(cell.has_wire(2));
        assert!(!cell.set_wire(2, true));
        assert!(!cell.set_wire(7, true));
        cell.coatings |= coating::ECHO;
        assert!(cell.has_coating(coating::ECHO));
        assert!(!cell.has_coating(coating::ILLUMINANT));
    }

    #[test]
    fn slope_solid_regions_match_geometry() {
        assert!(Slope::Full.solid_at(8.0, 1.0));
        assert!(Slope::HalfBrick.solid_at(8.0, 12.0));
        assert!(!Slope::HalfBrick.solid_at(8.0, 4.0));
        assert!(Slope::TopRight.solid_at(12.0, 4.0));
        assert!(!Slope::TopRight.solid_at(4.0, 12.0));
        assert!(Slope::TopLeft.solid_at(4.0, 4.0));
        assert!(!Slope::TopLeft.solid_at(12.0, 12.0));
        assert!(Slope::BottomRight.solid_at(12.0, 12.0));
        assert!(!Slope::BottomRight.solid_at(4.0, 4.0));
        assert!(Slope::BottomLeft.solid_at(4.0, 12.0));
        assert!(!Slope::BottomLeft.solid_at(12.0, 4.0));
        assert_eq!(Slope::HalfBrick.floor_height(3.0), 8.0);
        assert_eq!(Slope::BottomRight.floor_height(4.0), 12.0);
        assert_eq!(Slope::BottomLeft.floor_height(4.0), 4.0);
    }

    #[test]
    fn slope_aabb_intersection_handles_touching_edges() {
        assert!(!Slope::Full.intersects_aabb(0.0, 0.0, 4.0, 0.0));
        assert!(Slope::Full.intersects_aabb(0.0, 0.0, 4.0, 1.0));
        assert!(!Slope::HalfBrick.intersects_aabb(0.0, 0.0, 16.0, 8.0));
        assert!(Slope::HalfBrick.intersects_aabb(0.0, 7.5, 16.0, 9.0));
        assert!(!Slope::BottomRight.intersects_aabb(0.0, 0.0, 8.0, 8.0));
        assert!(Slope::BottomRight.intersects_aabb(8.0, 8.0, 16.0, 16.0));
        assert!(!Slope::TopLeft.intersects_aabb(8.0, 8.0, 16.0, 16.0));
        assert!(Slope::TopLeft.intersects_aabb(0.0, 0.0, 8.0, 8.0));
    }
}
