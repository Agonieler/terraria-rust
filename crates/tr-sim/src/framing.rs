//! Tile and wall framing from local neighborhoods.

use crate::tiles::WorldTiles;
use tr_core::{IVec2, Rect, TileId};

/// Pixel size of one terrain framing cell in the tile sheet.
pub const FRAME_STEP: i16 = 18;

/// Bit flags describing which cardinal neighbors share a tile's framing group.
pub struct NeighborMask;

impl NeighborMask {
    /// Neighbor directly above (`y - 1`).
    pub const UP: u8 = 1;
    /// Neighbor directly below (`y + 1`).
    pub const DOWN: u8 = 2;
    /// Neighbor directly to the left (`x - 1`).
    pub const LEFT: u8 = 4;
    /// Neighbor directly to the right (`x + 1`).
    pub const RIGHT: u8 = 8;
    /// Every cardinal neighbor.
    pub const ALL: u8 = Self::UP | Self::DOWN | Self::LEFT | Self::RIGHT;
}

/// Deterministically choose one of three framing variants for a tile position.
pub fn frame_variant(pos: IVec2) -> i16 {
    let mut hash =
        (pos.x as u32).wrapping_mul(0x9E37_79B9) ^ (pos.y as u32).wrapping_mul(0x85EB_CA6B);
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x7FEB_352D);
    hash ^= hash >> 15;
    (hash % 3) as i16
}

/// Look up the `(column, row)` terrain sheet cell for a neighbor mask and
/// framing variant. Multiply both values by [`FRAME_STEP`] for pixel offsets.
pub fn terrain_frame_coords(mask: u8, variant: i16) -> (i16, i16) {
    let v = variant.clamp(0, 2);
    match mask & NeighborMask::ALL {
        0b0000 => (9 + v, 3),
        0b0001 => (6 + v, 3),
        0b0010 => (6 + v, 0),
        0b0011 => (5, v),
        0b0100 => (12, v),
        0b0101 => (1 + 2 * v, 4),
        0b0110 => (1 + 2 * v, 3),
        0b0111 => (4, v),
        0b1000 => (9, v),
        0b1001 => (2 * v, 4),
        0b1010 => (2 * v, 3),
        0b1011 => (0, v),
        0b1100 => (6 + v, 4),
        0b1101 => (1 + v, 2),
        0b1110 => (1 + v, 0),
        0b1111 => (1 + v, 1),
        _ => (9 + v, 3),
    }
}

/// Compute the cardinal neighbor mask for an active tile.
///
/// Inactive cells and out-of-bounds positions yield no neighbors. A neighbor
/// contributes its bit only when it is active and `same_group` accepts the
/// pair of tile IDs.
pub fn compute_neighbor_mask(
    world: &WorldTiles,
    pos: IVec2,
    same_group: impl Fn(TileId, TileId) -> bool,
) -> u8 {
    let Some(tile) = world.get(pos).and_then(|cell| cell.active) else {
        return 0;
    };

    let checks: [(i32, i32, u8); 4] = [
        (0, -1, NeighborMask::UP),
        (0, 1, NeighborMask::DOWN),
        (-1, 0, NeighborMask::LEFT),
        (1, 0, NeighborMask::RIGHT),
    ];
    let mut mask = 0u8;
    for (dx, dy, bit) in checks {
        let (Some(nx), Some(ny)) = (pos.x.checked_add(dx), pos.y.checked_add(dy)) else {
            continue;
        };
        let neighbor_pos = IVec2::new(nx, ny);
        let neighbor_tile = world.get(neighbor_pos).and_then(|cell| cell.active);
        if let Some(neighbor_tile) = neighbor_tile
            && same_group(tile, neighbor_tile)
        {
            mask |= bit;
        }
    }
    mask
}

/// Recompute and store the terrain frame for one cell.
///
/// Tiles are grouped by equal [`TileId`]. Inactive cells reset their frame to
/// `(0, 0)`; out-of-bounds positions are ignored.
pub fn update_tile_frame(world: &mut WorldTiles, pos: IVec2) {
    let Some(cell) = world.get(pos) else {
        return;
    };
    if cell.active.is_none() {
        world.set_frame(pos, 0, 0);
        return;
    }

    let mask = compute_neighbor_mask(world, pos, |a, b| a == b);
    let variant = frame_variant(pos);
    let (column, row) = terrain_frame_coords(mask, variant);
    world.set_frame(pos, column * FRAME_STEP, row * FRAME_STEP);
}

/// Recompute framing for `pos` and its four cardinal neighbors.
pub fn reframe_with_neighbors(world: &mut WorldTiles, pos: IVec2) {
    update_tile_frame(world, pos);

    let offsets: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    for (dx, dy) in offsets {
        let (Some(nx), Some(ny)) = (pos.x.checked_add(dx), pos.y.checked_add(dy)) else {
            continue;
        };
        let neighbor = IVec2::new(nx, ny);
        if world.in_bounds(neighbor) {
            update_tile_frame(world, neighbor);
        }
    }
}

/// Recompute framing for all cells inside `region` plus a one-cell border.
///
/// The border ensures tiles adjacent to a changed region pick up their new
/// neighbor masks. Coordinates are clipped to the world bounds.
pub fn reframe_region(world: &mut WorldTiles, region: Rect) {
    if region.is_empty() || world.is_empty() {
        return;
    }

    let min_x = (i64::from(region.x) - 1).max(0);
    let min_y = (i64::from(region.y) - 1).max(0);
    let max_x = (region.right() + 1).min(world.width() as i64);
    let max_y = (region.bottom() + 1).min(world.height() as i64);
    if min_x >= max_x || min_y >= max_y {
        return;
    }

    let mut y = min_y;
    while y < max_y {
        let mut x = min_x;
        while x < max_x {
            update_tile_frame(world, IVec2::new(x as i32, y as i32));
            x += 1;
        }
        y += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    fn assert_frame_matches(world: &WorldTiles, pos: IVec2, mask: u8) {
        let cell = world.get(pos).unwrap();
        let (column, row) = terrain_frame_coords(mask, frame_variant(pos));
        assert_eq!(
            (cell.frame_x, cell.frame_y),
            (column * FRAME_STEP, row * FRAME_STEP),
            "unexpected frame at ({}, {}) for mask {mask:#06b}",
            pos.x,
            pos.y
        );
    }

    #[test]
    fn terrain_frame_coords_matches_all_masks_and_variants() {
        const EXPECTED: [[(i16, i16); 3]; 16] = [
            [(9, 3), (10, 3), (11, 3)],
            [(6, 3), (7, 3), (8, 3)],
            [(6, 0), (7, 0), (8, 0)],
            [(5, 0), (5, 1), (5, 2)],
            [(12, 0), (12, 1), (12, 2)],
            [(1, 4), (3, 4), (5, 4)],
            [(1, 3), (3, 3), (5, 3)],
            [(4, 0), (4, 1), (4, 2)],
            [(9, 0), (9, 1), (9, 2)],
            [(0, 4), (2, 4), (4, 4)],
            [(0, 3), (2, 3), (4, 3)],
            [(0, 0), (0, 1), (0, 2)],
            [(6, 4), (7, 4), (8, 4)],
            [(1, 2), (2, 2), (3, 2)],
            [(1, 0), (2, 0), (3, 0)],
            [(1, 1), (2, 1), (3, 1)],
        ];

        assert_eq!(FRAME_STEP, 18);
        assert_eq!(NeighborMask::UP, 1);
        assert_eq!(NeighborMask::DOWN, 2);
        assert_eq!(NeighborMask::LEFT, 4);
        assert_eq!(NeighborMask::RIGHT, 8);
        assert_eq!(NeighborMask::ALL, 15);

        for mask in 0..16u8 {
            for variant in 0..3i16 {
                assert_eq!(
                    terrain_frame_coords(mask, variant),
                    EXPECTED[mask as usize][variant as usize],
                    "mask {mask:#06b} variant {variant}"
                );
            }
        }

        assert_eq!(terrain_frame_coords(0b0001_0000, 0), (9, 3));
        assert_eq!(terrain_frame_coords(0, 5), (11, 3));
    }

    #[test]
    fn frame_variant_is_deterministic_and_covers_all_variants() {
        let mut seen = [false; 3];
        for y in -8..8 {
            for x in -8..8 {
                let pos = IVec2::new(x, y);
                let variant = frame_variant(pos);
                assert!((0..=2).contains(&variant));
                assert_eq!(variant, frame_variant(pos));
                seen[variant as usize] = true;
            }
        }
        assert!(seen.into_iter().all(|value| value));

        for pos in [
            IVec2::new(i32::MIN, i32::MAX),
            IVec2::new(i32::MAX, i32::MIN),
            IVec2::new(-1, -1),
        ] {
            let variant = frame_variant(pos);
            assert_eq!(variant, frame_variant(pos));
            assert!((0..=2).contains(&variant));
        }
    }

    #[test]
    fn compute_neighbor_mask_covers_all_sixteen_combinations() {
        let center = IVec2::new(1, 1);
        let directions = [
            (IVec2::new(1, 0), NeighborMask::UP),
            (IVec2::new(1, 2), NeighborMask::DOWN),
            (IVec2::new(0, 1), NeighborMask::LEFT),
            (IVec2::new(2, 1), NeighborMask::RIGHT),
        ];

        for expected in 0..16u8 {
            let mut world = WorldTiles::new(3, 3);
            world.set_tile(center, tile(1));
            for (pos, bit) in directions {
                if expected & bit != 0 {
                    world.set_tile(pos, tile(1));
                }
            }
            assert_eq!(
                compute_neighbor_mask(&world, center, |a, b| a == b),
                expected,
                "mask {expected:#06b}"
            );
        }
    }

    #[test]
    fn compute_neighbor_mask_respects_group_predicate() {
        let center = IVec2::new(1, 1);
        let mut world = WorldTiles::new(3, 3);
        world.set_tile(center, tile(2));
        world.set_tile(IVec2::new(1, 0), tile(2));
        world.set_tile(IVec2::new(1, 2), tile(4));
        world.set_tile(IVec2::new(0, 1), tile(3));
        world.set_tile(IVec2::new(2, 1), tile(6));

        assert_eq!(
            compute_neighbor_mask(&world, center, |a, b| a == b),
            NeighborMask::UP
        );
        assert_eq!(
            compute_neighbor_mask(&world, center, |a, b| a.get() % 2 == b.get() % 2),
            NeighborMask::UP | NeighborMask::DOWN | NeighborMask::RIGHT
        );
        assert_eq!(
            compute_neighbor_mask(&world, IVec2::new(0, 0), |_, _| true),
            0
        );
    }

    #[test]
    fn bounds_edges_and_empty_worlds_are_safe() {
        let mut world = WorldTiles::new(2, 2);
        for y in 0..2 {
            for x in 0..2 {
                world.set_tile(IVec2::new(x, y), tile(1));
            }
        }
        assert_eq!(
            compute_neighbor_mask(&world, IVec2::new(0, 0), |a, b| a == b),
            NeighborMask::DOWN | NeighborMask::RIGHT
        );
        assert_eq!(
            compute_neighbor_mask(&world, IVec2::new(1, 1), |a, b| a == b),
            NeighborMask::UP | NeighborMask::LEFT
        );
        assert_eq!(
            compute_neighbor_mask(&world, IVec2::new(-1, 1), |_, _| true),
            0
        );
        assert_eq!(
            compute_neighbor_mask(&world, IVec2::new(1, 2), |_, _| true),
            0
        );

        update_tile_frame(&mut world, IVec2::new(5, 5));
        reframe_with_neighbors(&mut world, IVec2::new(-4, -4));

        let single = IVec2::new(0, 0);
        let mut lone = WorldTiles::new(1, 1);
        assert!(lone.set_tile(single, tile(1)));
        assert_eq!(compute_neighbor_mask(&lone, single, |a, b| a == b), 0);
        update_tile_frame(&mut lone, single);
        assert_frame_matches(&lone, single, 0);

        assert!(lone.set_frame(single, 99, 77));
        assert!(lone.clear_tile(single));
        update_tile_frame(&mut lone, single);
        assert_eq!(
            (
                lone.get(single).unwrap().frame_x,
                lone.get(single).unwrap().frame_y
            ),
            (0, 0)
        );

        let mut empty = WorldTiles::new(0, 0);
        assert_eq!(
            compute_neighbor_mask(&empty, IVec2::new(0, 0), |_, _| true),
            0
        );
        update_tile_frame(&mut empty, IVec2::new(0, 0));
        reframe_with_neighbors(&mut empty, IVec2::new(0, 0));
        reframe_region(&mut empty, Rect::new(0, 0, 4, 4));
    }

    #[test]
    fn update_tile_frame_writes_offsets_for_every_mask() {
        let center = IVec2::new(1, 1);
        let directions = [
            (IVec2::new(1, 0), NeighborMask::UP),
            (IVec2::new(1, 2), NeighborMask::DOWN),
            (IVec2::new(0, 1), NeighborMask::LEFT),
            (IVec2::new(2, 1), NeighborMask::RIGHT),
        ];

        for mask in 0..16u8 {
            let mut world = WorldTiles::new(3, 3);
            world.set_tile(center, tile(1));
            for (pos, bit) in directions {
                if mask & bit != 0 {
                    world.set_tile(pos, tile(1));
                }
            }
            world.set_frame(center, 999, 999);
            world.clear_dirty();
            update_tile_frame(&mut world, center);
            assert_frame_matches(&world, center, mask);
            assert!(world.is_dirty(center));
        }
    }

    #[test]
    fn reframe_with_neighbors_propagates_framing_changes() {
        let mut world = WorldTiles::new(5, 1);
        let center = IVec2::new(2, 0);
        let left = IVec2::new(1, 0);

        world.set_tile(center, tile(1));
        reframe_with_neighbors(&mut world, center);
        assert_frame_matches(&world, center, 0);

        world.clear_dirty();
        world.set_tile(left, tile(1));
        reframe_with_neighbors(&mut world, left);
        assert_frame_matches(&world, left, NeighborMask::RIGHT);
        assert_frame_matches(&world, center, NeighborMask::LEFT);
        assert!(world.is_dirty(center));
    }

    #[test]
    fn reframe_with_neighbors_updates_cardinal_neighbors() {
        let mut world = WorldTiles::new(3, 3);
        let center = IVec2::new(1, 1);
        let up = IVec2::new(1, 0);
        let down = IVec2::new(1, 2);
        let left = IVec2::new(0, 1);
        let right = IVec2::new(2, 1);
        for pos in [center, up, down, left, right] {
            world.set_tile(pos, tile(1));
        }

        reframe_with_neighbors(&mut world, center);
        assert_frame_matches(&world, center, NeighborMask::ALL);
        assert_frame_matches(&world, up, NeighborMask::DOWN);
        assert_frame_matches(&world, down, NeighborMask::UP);
        assert_frame_matches(&world, left, NeighborMask::RIGHT);
        assert_frame_matches(&world, right, NeighborMask::LEFT);
    }

    #[test]
    fn reframe_region_updates_region_and_border() {
        let mut world = WorldTiles::new(4, 1);
        for x in 0..4 {
            world.set_tile(IVec2::new(x, 0), tile(1));
        }

        reframe_region(&mut world, Rect::new(1, 0, 2, 1));
        assert_frame_matches(&world, IVec2::new(0, 0), NeighborMask::RIGHT);
        assert_frame_matches(
            &world,
            IVec2::new(1, 0),
            NeighborMask::LEFT | NeighborMask::RIGHT,
        );
        assert_frame_matches(
            &world,
            IVec2::new(2, 0),
            NeighborMask::LEFT | NeighborMask::RIGHT,
        );
        assert_frame_matches(&world, IVec2::new(3, 0), NeighborMask::LEFT);

        reframe_region(&mut world, Rect::new(0, 0, 0, 0));
        reframe_region(&mut world, Rect::new(-10, -10, 2, 2));
        reframe_region(&mut world, Rect::new(20, 20, 2, 2));
    }
}
