//! Deterministic cellular liquid simulation.

use alloc::vec::Vec;
use tr_core::{IVec2, Rect, TileId};

use crate::tiles::{LiquidKind, TileCell, WorldTiles};

/// Tile ID formed when water and lava touch.
pub const OBSIDIAN_TILE: u16 = 56;
/// Tile ID formed when water and honey touch.
pub const HONEY_BLOCK_TILE: u16 = 229;
/// Tile ID formed when lava and honey touch.
pub const CRISPY_HONEY_TILE: u16 = 230;
/// Tile ID formed when shimmer touches any other liquid.
pub const AETHERIUM_TILE: u16 = 659;

/// Maximum liquid amount a cell can hold.
const MAX_LIQUID: u8 = 255;

/// Cardinal neighbor offsets in deterministic order.
const CARDINAL_OFFSETS: [IVec2; 4] = [
    IVec2::new(0, 1),
    IVec2::new(-1, 0),
    IVec2::new(1, 0),
    IVec2::new(0, -1),
];

/// Summary of the work performed by one [`LiquidSim::step`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiquidStepStats {
    /// Active queue entries examined this step.
    pub updates: usize,
    /// Liquid cells that moved or equalized.
    pub moved: usize,
    /// Trace liquid cells removed by evaporation.
    pub evaporated: usize,
    /// Contact reactions that converted liquid into solid tiles.
    pub reactions: usize,
}

/// Deterministic cellular liquid simulation state.
///
/// The active-tile queue deduplicates pending positions and advances a global
/// tick counter. Water and shimmer update every tick, lava every second tick,
/// and honey every third tick.
#[derive(Clone, Debug, Default)]
pub struct LiquidSim {
    active: Vec<IVec2>,
    visited: Vec<IVec2>,
    tick: u64,
}

impl LiquidSim {
    /// Create an idle simulation with an empty queue and zero ticks.
    pub const fn new() -> Self {
        Self {
            active: Vec::new(),
            visited: Vec::new(),
            tick: 0,
        }
    }

    /// Number of ticks advanced by [`Self::step`] calls so far.
    pub const fn tick(&self) -> u64 {
        self.tick
    }

    /// Number of pending active positions.
    pub fn pending(&self) -> usize {
        self.active.len()
    }

    /// Whether the active queue is empty.
    pub fn is_idle(&self) -> bool {
        self.active.is_empty()
    }

    /// Queue a cell for simulation. Duplicate pending positions are ignored.
    pub fn enqueue(&mut self, pos: IVec2) {
        if !self.visited.contains(&pos) {
            self.visited.push(pos);
            self.active.push(pos);
        }
    }

    /// Queue every liquid-containing cell inside `region` in row-major order.
    pub fn enqueue_region(&mut self, world: &WorldTiles, region: Rect) {
        if region.is_empty() {
            return;
        }
        let start_x = region.x.max(0);
        let start_y = region.y.max(0);
        let end_x = region.right().min(world.width() as i64);
        let end_y = region.bottom().min(world.height() as i64);
        if i64::from(start_x) >= end_x || i64::from(start_y) >= end_y {
            return;
        }
        for y in start_y..end_y as i32 {
            for x in start_x..end_x as i32 {
                let pos = IVec2::new(x, y);
                if has_liquid(world, pos) {
                    self.enqueue(pos);
                }
            }
        }
    }

    /// Advance one simulation tick and process up to `max_updates` active cells.
    pub fn step(&mut self, world: &mut WorldTiles, max_updates: usize) -> LiquidStepStats {
        self.tick = self.tick.wrapping_add(1);
        let mut stats = LiquidStepStats::default();
        if max_updates == 0 || self.active.is_empty() {
            return stats;
        }

        let batch = core::mem::take(&mut self.active);
        self.visited.clear();
        let limit = max_updates.min(batch.len());

        for &pos in &batch[..limit] {
            stats.updates = stats.updates.saturating_add(1);
            let Some(cell) = world.get(pos).copied() else {
                continue;
            };
            let kind = cell.liquid_kind;
            if !kind.is_liquid() || cell.liquid_amount == 0 {
                continue;
            }
            if !is_due(kind, self.tick) {
                self.enqueue(pos);
                continue;
            }
            self.process_cell(world, pos, &mut stats);
        }

        for &pos in &batch[limit..] {
            self.enqueue(pos);
        }
        stats
    }

    /// Run up to `max_ticks` steps until the active queue is exhausted.
    ///
    /// If the queue is empty on entry, all liquid cells in `world` are queued
    /// first so newly seeded worlds settle without a separate enqueue call.
    pub fn settle(&mut self, world: &mut WorldTiles, max_ticks: usize) {
        if self.active.is_empty() {
            self.enqueue_all_liquids(world);
        }
        let mut ticks = 0;
        while ticks < max_ticks && !self.active.is_empty() {
            self.step(world, usize::MAX);
            ticks += 1;
        }
    }

    fn enqueue_all_liquids(&mut self, world: &WorldTiles) {
        for y in 0..world.height() as i32 {
            for x in 0..world.width() as i32 {
                let pos = IVec2::new(x, y);
                if has_liquid(world, pos) {
                    self.enqueue(pos);
                }
            }
        }
    }

    fn enqueue_liquid_neighborhood(&mut self, world: &WorldTiles, pos: IVec2) {
        self.enqueue_if_liquid(world, pos);
        for offset in CARDINAL_OFFSETS {
            let neighbor = IVec2::new(pos.x + offset.x, pos.y + offset.y);
            if world.in_bounds(neighbor) {
                self.enqueue_if_liquid(world, neighbor);
            }
        }
    }

    fn enqueue_if_liquid(&mut self, world: &WorldTiles, pos: IVec2) {
        if has_liquid(world, pos) {
            self.enqueue(pos);
        }
    }

    fn process_cell(&mut self, world: &mut WorldTiles, pos: IVec2, stats: &mut LiquidStepStats) {
        let Some(cell) = world.get(pos).copied() else {
            return;
        };
        let kind = cell.liquid_kind;
        let mut amount = cell.liquid_amount;
        if !kind.is_liquid() || amount == 0 {
            return;
        }

        if self.try_contact(world, pos, kind, stats) {
            return;
        }

        let below = IVec2::new(pos.x, pos.y + 1);
        if let Some(below_cell) = world.get(below).copied().filter(|cell| !is_solid(cell)) {
            match below_cell.liquid_kind {
                LiquidKind::None => {
                    world.set_liquid(pos, LiquidKind::None, 0);
                    world.set_liquid(below, kind, amount);
                    stats.moved = stats.moved.saturating_add(1);
                    self.enqueue_liquid_neighborhood(world, pos);
                    self.enqueue_liquid_neighborhood(world, below);
                    return;
                }
                other if other == kind => {
                    let space =
                        u16::from(MAX_LIQUID).saturating_sub(u16::from(below_cell.liquid_amount));
                    if space > 0 {
                        let moved = u16::from(amount).min(space) as u8;
                        let remaining = amount - moved;
                        if remaining == 0 {
                            world.set_liquid(pos, LiquidKind::None, 0);
                        } else {
                            world.set_liquid(pos, kind, remaining);
                        }
                        let below_amount = below_cell.liquid_amount + moved;
                        world.set_liquid(below, kind, below_amount);
                        amount = remaining;
                        stats.moved = stats.moved.saturating_add(1);
                        self.enqueue_liquid_neighborhood(world, pos);
                        self.enqueue_liquid_neighborhood(world, below);
                        if remaining == 0 {
                            return;
                        }
                    }
                }
                _ => {
                    // Different liquids react before reaching this branch.
                }
            }
        }

        // The cell cannot fall further. Trace liquid evaporates while settling.
        if amount < 2 {
            world.set_liquid(pos, LiquidKind::None, 0);
            stats.evaporated = stats.evaporated.saturating_add(1);
            self.enqueue_liquid_neighborhood(world, pos);
            return;
        }

        // Blocked below: equalize horizontally with left then right neighbors.
        for dx in [-1, 1] {
            let neighbor_pos = IVec2::new(pos.x + dx, pos.y);
            if !world.in_bounds(neighbor_pos) {
                continue;
            }
            let Some(neighbor) = world.get(neighbor_pos).copied() else {
                continue;
            };
            if is_solid(&neighbor) {
                continue;
            }
            if neighbor.liquid_kind != LiquidKind::None && neighbor.liquid_kind != kind {
                continue;
            }
            let Some(current) = world.get(pos).copied() else {
                return;
            };
            let current_amount = current.liquid_amount;
            let neighbor_amount = if neighbor.liquid_kind == kind {
                neighbor.liquid_amount
            } else {
                0
            };
            let high = u16::from(current_amount);
            let low = u16::from(neighbor_amount);
            if high > low + 1 {
                let transfer = ((high - low) / 2) as u8;
                if transfer > 0 {
                    world.set_liquid(pos, kind, current_amount - transfer);
                    world.set_liquid(neighbor_pos, kind, neighbor_amount + transfer);
                    stats.moved = stats.moved.saturating_add(1);
                    self.enqueue_liquid_neighborhood(world, pos);
                    self.enqueue_liquid_neighborhood(world, neighbor_pos);
                }
            }
        }
    }

    fn try_contact(
        &mut self,
        world: &mut WorldTiles,
        pos: IVec2,
        kind: LiquidKind,
        stats: &mut LiquidStepStats,
    ) -> bool {
        for offset in CARDINAL_OFFSETS {
            let neighbor_pos = IVec2::new(pos.x + offset.x, pos.y + offset.y);
            let Some(neighbor) = world.get(neighbor_pos).copied() else {
                continue;
            };
            if !neighbor.liquid_kind.is_liquid()
                || neighbor.liquid_amount == 0
                || neighbor.liquid_kind == kind
            {
                continue;
            }
            let Some(raw_tile) = contact_tile(kind, neighbor.liquid_kind) else {
                continue;
            };
            let Ok(tile) = TileId::new(raw_tile) else {
                continue;
            };
            world.set_liquid(pos, LiquidKind::None, 0);
            world.set_liquid(neighbor_pos, LiquidKind::None, 0);
            world.set_tile(pos, tile);
            world.set_tile(neighbor_pos, tile);
            stats.reactions = stats.reactions.saturating_add(1);
            self.enqueue_liquid_neighborhood(world, pos);
            self.enqueue_liquid_neighborhood(world, neighbor_pos);
            return true;
        }
        false
    }
}

fn has_liquid(world: &WorldTiles, pos: IVec2) -> bool {
    world
        .get(pos)
        .is_some_and(|cell| cell.liquid_kind.is_liquid() && cell.liquid_amount > 0)
}

fn is_solid(cell: &TileCell) -> bool {
    cell.active.is_some() && !cell.actuated
}

#[allow(clippy::manual_is_multiple_of)]
fn is_due(kind: LiquidKind, tick: u64) -> bool {
    match kind {
        LiquidKind::Water | LiquidKind::Shimmer => true,
        LiquidKind::Lava => tick % 2 == 0,
        LiquidKind::Honey => tick % 3 == 0,
        LiquidKind::None => false,
    }
}

fn contact_tile(first: LiquidKind, second: LiquidKind) -> Option<u16> {
    use LiquidKind::{Honey, Lava, Shimmer, Water};
    match (first, second) {
        (Shimmer, other) | (other, Shimmer)
            if other.is_liquid() && other != LiquidKind::Shimmer =>
        {
            Some(AETHERIUM_TILE)
        }
        (Water, Lava) | (Lava, Water) => Some(OBSIDIAN_TILE),
        (Water, Honey) | (Honey, Water) => Some(HONEY_BLOCK_TILE),
        (Lava, Honey) | (Honey, Lava) => Some(CRISPY_HONEY_TILE),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::Slope;

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    fn set_floor(world: &mut WorldTiles, y: i32, id: u16) {
        for x in 0..world.width() as i32 {
            world.set_tile(IVec2::new(x, y), tile(id));
        }
    }

    fn set_wall(world: &mut WorldTiles, x: i32, id: u16) {
        for y in 0..world.height() as i32 {
            world.set_tile(IVec2::new(x, y), tile(id));
        }
    }

    fn total_liquid(world: &WorldTiles) -> u32 {
        world
            .cells()
            .iter()
            .filter(|cell| cell.liquid_kind.is_liquid())
            .map(|cell| u32::from(cell.liquid_amount))
            .sum()
    }

    #[test]
    fn falls_straight_down_to_floor() {
        let mut world = WorldTiles::new(3, 6);
        set_floor(&mut world, 5, 1);
        set_wall(&mut world, 0, 1);
        set_wall(&mut world, 2, 1);
        world.set_liquid(IVec2::new(1, 0), LiquidKind::Water, 255);
        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        sim.settle(&mut world, 50);

        for y in 0..5 {
            let cell = world.get(IVec2::new(1, y)).unwrap();
            if y == 4 {
                assert_eq!(cell.liquid_kind, LiquidKind::Water);
                assert_eq!(cell.liquid_amount, 255);
            } else {
                assert_eq!(cell.liquid_kind, LiquidKind::None);
                assert_eq!(cell.liquid_amount, 0);
            }
        }
        assert_eq!(total_liquid(&world), 255);
        assert!(sim.is_idle());
    }

    #[test]
    fn falls_into_same_liquid_up_to_capacity() {
        let mut world = WorldTiles::new(3, 3);
        set_floor(&mut world, 2, 1);
        set_wall(&mut world, 0, 1);
        set_wall(&mut world, 2, 1);
        world.set_liquid(IVec2::new(1, 0), LiquidKind::Water, 200);
        world.set_liquid(IVec2::new(1, 1), LiquidKind::Water, 100);
        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        sim.settle(&mut world, 10);

        let bottom = world.get(IVec2::new(1, 1)).unwrap();
        let top = world.get(IVec2::new(1, 0)).unwrap();
        assert_eq!(bottom.liquid_kind, LiquidKind::Water);
        assert_eq!(bottom.liquid_amount, 255);
        assert_eq!(top.liquid_amount, 45);
        assert_eq!(total_liquid(&world), 300);
    }

    #[test]
    fn levels_horizontally_in_a_basin() {
        let mut world = WorldTiles::new(5, 5);
        set_floor(&mut world, 4, 1);
        set_wall(&mut world, 0, 1);
        set_wall(&mut world, 4, 1);
        world.set_liquid(IVec2::new(2, 1), LiquidKind::Water, 255);
        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        sim.settle(&mut world, 100);

        let left = world.get(IVec2::new(1, 3)).unwrap();
        let middle = world.get(IVec2::new(2, 3)).unwrap();
        let right = world.get(IVec2::new(3, 3)).unwrap();
        assert_eq!(left.liquid_kind, LiquidKind::Water);
        assert_eq!(middle.liquid_kind, LiquidKind::Water);
        assert_eq!(right.liquid_kind, LiquidKind::Water);
        assert_eq!(total_liquid(&world), 255);
        let min = left
            .liquid_amount
            .min(middle.liquid_amount)
            .min(right.liquid_amount);
        let max = left
            .liquid_amount
            .max(middle.liquid_amount)
            .max(right.liquid_amount);
        assert!(
            left.liquid_amount.abs_diff(middle.liquid_amount) <= 1
                && middle.liquid_amount.abs_diff(right.liquid_amount) <= 1,
            "levels were {left:?} {middle:?} {right:?}"
        );
        assert!(max - min <= 2);
        assert!((82..=86).contains(&min));
        assert!((82..=86).contains(&max));
    }

    #[test]
    fn mass_is_conserved_during_flow_and_leveling() {
        let mut world = WorldTiles::new(7, 7);
        set_floor(&mut world, 6, 1);
        set_wall(&mut world, 0, 1);
        set_wall(&mut world, 6, 1);
        world.set_liquid(IVec2::new(3, 0), LiquidKind::Water, 180);
        world.set_liquid(IVec2::new(2, 2), LiquidKind::Water, 90);
        world.set_liquid(IVec2::new(4, 4), LiquidKind::Water, 40);
        let before = total_liquid(&world);
        assert_eq!(before, 310);

        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        sim.settle(&mut world, 200);

        assert_eq!(total_liquid(&world), before);
        assert!(sim.is_idle());
        for cell in world.cells() {
            if cell.liquid_kind == LiquidKind::None {
                assert_eq!(cell.liquid_amount, 0);
            } else {
                assert!(cell.liquid_amount > 0);
            }
        }
    }

    #[test]
    fn viscosity_schedules_water_lava_and_honey_differently() {
        let mut world = WorldTiles::new(9, 8);
        set_floor(&mut world, 7, 1);
        let lanes = [
            (0, LiquidKind::Water),
            (2, LiquidKind::Shimmer),
            (4, LiquidKind::Lava),
            (6, LiquidKind::Honey),
        ];
        // Walls separate the lanes so liquids cannot interact.
        for x in [1, 3, 5, 7, 8] {
            set_wall(&mut world, x, 2);
        }
        for &(x, kind) in &lanes {
            world.set_liquid(IVec2::new(x, 0), kind, 200);
        }

        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());

        sim.step(&mut world, usize::MAX);
        assert_eq!(
            world.get(IVec2::new(0, 1)).unwrap().liquid_kind,
            LiquidKind::Water
        );
        assert_eq!(
            world.get(IVec2::new(2, 1)).unwrap().liquid_kind,
            LiquidKind::Shimmer
        );
        assert_eq!(
            world.get(IVec2::new(4, 0)).unwrap().liquid_kind,
            LiquidKind::Lava
        );
        assert_eq!(
            world.get(IVec2::new(6, 0)).unwrap().liquid_kind,
            LiquidKind::Honey
        );

        sim.step(&mut world, usize::MAX);
        assert_eq!(
            world.get(IVec2::new(4, 1)).unwrap().liquid_kind,
            LiquidKind::Lava
        );
        assert_eq!(
            world.get(IVec2::new(6, 0)).unwrap().liquid_kind,
            LiquidKind::Honey
        );

        sim.step(&mut world, usize::MAX);
        assert_eq!(
            world.get(IVec2::new(6, 1)).unwrap().liquid_kind,
            LiquidKind::Honey
        );
        assert_eq!(
            world.get(IVec2::new(0, 3)).unwrap().liquid_kind,
            LiquidKind::Water
        );
        assert_eq!(
            world.get(IVec2::new(2, 3)).unwrap().liquid_kind,
            LiquidKind::Shimmer
        );
        // Lava only advanced on tick two and was skipped on tick three.
        assert_eq!(
            world.get(IVec2::new(4, 1)).unwrap().liquid_kind,
            LiquidKind::Lava
        );
    }

    #[test]
    fn trace_liquid_evaporates_when_settled() {
        let mut world = WorldTiles::new(3, 3);
        set_floor(&mut world, 2, 1);
        world.set_liquid(IVec2::new(1, 1), LiquidKind::Water, 1);
        let mut sim = LiquidSim::new();
        sim.enqueue(IVec2::new(1, 1));
        let stats = sim.step(&mut world, 1);
        assert_eq!(stats.evaporated, 1);
        let cell = world.get(IVec2::new(1, 1)).unwrap();
        assert_eq!(cell.liquid_kind, LiquidKind::None);
        assert_eq!(cell.liquid_amount, 0);
    }

    fn assert_contact_forms(first: LiquidKind, second: LiquidKind, expected: u16) {
        let mut world = WorldTiles::new(4, 4);
        // Keep the pair stable next to each other on a solid floor.
        set_floor(&mut world, 3, 1);
        let a = IVec2::new(1, 2);
        let b = IVec2::new(2, 2);
        world.set_liquid(a, first, 128);
        world.set_liquid(b, second, 128);
        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        sim.settle(&mut world, 20);

        let expected_tile = Some(tile(expected));
        assert_eq!(world.get(a).unwrap().active, expected_tile);
        assert_eq!(world.get(b).unwrap().active, expected_tile);
        assert_eq!(world.get(a).unwrap().liquid_kind, LiquidKind::None);
        assert_eq!(world.get(b).unwrap().liquid_kind, LiquidKind::None);
        assert_eq!(world.get(a).unwrap().liquid_amount, 0);
        assert_eq!(world.get(b).unwrap().liquid_amount, 0);
        assert_eq!(world.get(a).unwrap().slope, Slope::Full);
    }

    #[test]
    fn water_and_lava_form_obsidian() {
        assert_contact_forms(LiquidKind::Water, LiquidKind::Lava, OBSIDIAN_TILE);
        assert_contact_forms(LiquidKind::Lava, LiquidKind::Water, OBSIDIAN_TILE);
    }

    #[test]
    fn water_and_honey_form_honey_block() {
        assert_contact_forms(LiquidKind::Water, LiquidKind::Honey, HONEY_BLOCK_TILE);
        assert_contact_forms(LiquidKind::Honey, LiquidKind::Water, HONEY_BLOCK_TILE);
    }

    #[test]
    fn lava_and_honey_form_crispy_honey() {
        assert_contact_forms(LiquidKind::Lava, LiquidKind::Honey, CRISPY_HONEY_TILE);
        assert_contact_forms(LiquidKind::Honey, LiquidKind::Lava, CRISPY_HONEY_TILE);
    }

    #[test]
    fn shimmer_and_other_liquids_form_aetherium() {
        for other in [LiquidKind::Water, LiquidKind::Lava, LiquidKind::Honey] {
            assert_contact_forms(LiquidKind::Shimmer, other, AETHERIUM_TILE);
            assert_contact_forms(other, LiquidKind::Shimmer, AETHERIUM_TILE);
        }
    }

    #[test]
    fn vertical_contact_also_reacts() {
        let mut world = WorldTiles::new(3, 4);
        set_floor(&mut world, 3, 1);
        let top = IVec2::new(1, 1);
        let bottom = IVec2::new(1, 2);
        world.set_liquid(top, LiquidKind::Water, 100);
        world.set_liquid(bottom, LiquidKind::Lava, 100);
        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        sim.settle(&mut world, 20);
        assert_eq!(world.get(top).unwrap().active, Some(tile(OBSIDIAN_TILE)));
        assert_eq!(world.get(bottom).unwrap().active, Some(tile(OBSIDIAN_TILE)));
    }

    #[test]
    fn enqueue_deduplicates_pending_positions() {
        let mut sim = LiquidSim::new();
        let pos = IVec2::new(2, 3);
        sim.enqueue(pos);
        sim.enqueue(pos);
        sim.enqueue(IVec2::new(2, 3));
        assert_eq!(sim.pending(), 1);
    }

    #[test]
    fn max_updates_limits_processed_queue_entries() {
        let mut world = WorldTiles::new(4, 6);
        set_floor(&mut world, 5, 1);
        world.set_liquid(IVec2::new(0, 0), LiquidKind::Water, 100);
        world.set_liquid(IVec2::new(1, 0), LiquidKind::Water, 100);
        world.set_liquid(IVec2::new(2, 0), LiquidKind::Water, 100);
        let mut sim = LiquidSim::new();
        sim.enqueue_region(&world, world.bounds());
        let stats = sim.step(&mut world, 2);
        assert_eq!(stats.updates, 2);
        assert_eq!(sim.pending(), 4);
    }
}
