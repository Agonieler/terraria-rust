//! Tile grid storage, coordinates, and mutation tracking.

/// Read-only queries for a simulation snapshot.
pub trait TileGrid {
    /// Return the active tile, or `None` for empty or out-of-bounds cells.
    fn tile_at(&self, position: tr_core::IVec2) -> Option<tr_core::TileId>;
}
