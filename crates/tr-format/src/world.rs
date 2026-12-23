//! World (.wld) header, tiles, chests, signs, NPCs, tile entities, and bestiary records.

/// Known IDs projected from a world record. The lossless record retains raw fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileIds {
    pub tile: Option<tr_core::TileId>,
    pub wall: Option<tr_core::WallId>,
}
