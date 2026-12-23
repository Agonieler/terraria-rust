//! Town NPC housing validation, biome/neighbor happiness, and shop inventories.
//!
//! Housing uses a Terraria-style flood-fill bounded by solid tiles, doors, and
//! platforms. Floating point pricing is avoided in happiness and clamped at shop
//! boundaries so results stay deterministic in `no_std`.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::cmp::Reverse;
use tr_core::{IVec2, ItemId, NpcId, Rect, TileId};

use crate::tiles::WorldTiles;

const MIN_INTERIOR_TILES: usize = 30;
const MIN_TOTAL_TILES: usize = 60;
const MAX_INTERIOR_TILES: usize = 750;
const EVIL_LIMIT: i32 = 250;

// Canonical vanilla tile IDs.
#[cfg(test)]
const TILE_STONE: u16 = 1;
const TILE_TORCH: u16 = 4;
const TILE_DOOR_CLOSED: u16 = 10;
const TILE_DOOR_OPEN: u16 = 11;
const TILE_TABLE: u16 = 14;
const TILE_CHAIR: u16 = 15;
const TILE_WORK_BENCH: u16 = 18;
const TILE_PLATFORM: u16 = 19;
const TILE_CORRUPT_GRASS: u16 = 23;
const TILE_EBONSTONE: u16 = 25;
const TILE_SUNFLOWER: u16 = 27;
const TILE_CANDLE: u16 = 33;
const TILE_LANTERN: u16 = 42;
const TILE_BED: u16 = 79;
const TILE_HALLOWED_GRASS: u16 = 109;
const TILE_PEARLSTONE: u16 = 117;
const TILE_CRIMSON_GRASS: u16 = 199;
const TILE_CRIMSTONE: u16 = 203;
const TILE_CAMPFIRE: u16 = 215;
const TILE_GLOWSTICK: u16 = 433;

/// Reasons a candidate house fails validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HousingError {
    /// Flooded interior count below the minimum.
    TooSmall(usize),
    /// Flooded interior count reached the 750-tile maximum.
    TooLarge(usize),
    /// An interior cell lacks a background wall.
    MissingWall,
    /// No light source in the interior.
    MissingLightSource,
    /// No table or work bench in the interior.
    MissingFlatSurface,
    /// No chair, bed, or other comfort item in the interior.
    MissingComfortItem,
    /// No door or platform along the room border.
    MissingEntrance,
    /// Evil score reached the corruption limit.
    Corrupted(i32),
    /// The room is already assigned to an NPC.
    AlreadyOccupied,
    /// No solid floor tile has clearance for an NPC home position.
    NoFloorStandTile,
    /// Start or flooded room leaves the world bounds.
    OutOfBounds,
}

/// Tile classification queries used by [`validate_housing`].
pub trait HousingTileClassifier {
    /// Whether the tile blocks flood-fill.
    fn is_solid(&self, tile: TileId) -> bool;
    /// Whether the tile is a door or platform boundary/entrance.
    fn is_door_or_platform(&self, tile: TileId) -> bool;
    /// Whether the tile is a housing light source.
    fn is_light_source(&self, tile: TileId) -> bool;
    /// Whether the tile is a table or flat surface.
    fn is_flat_surface(&self, tile: TileId) -> bool;
    /// Whether the tile is a chair, bed, or comfort item.
    fn is_comfort_item(&self, tile: TileId) -> bool;
    /// `+1` for corruption/crimson tiles, `-1` for hallow/sunflowers.
    fn evil_score(&self, tile: TileId) -> i32;
}

/// Canonical vanilla tile classifier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DefaultHousingClassifier;

impl DefaultHousingClassifier {
    /// Construct the default classifier.
    pub const fn new() -> Self {
        Self
    }
}

impl HousingTileClassifier for DefaultHousingClassifier {
    fn is_solid(&self, tile: TileId) -> bool {
        matches!(
            tile.get(),
            0 | 1 | 2 | 6..=9 | 22 | TILE_CORRUPT_GRASS | TILE_EBONSTONE | 38 | 53
                | 57..=59 | TILE_HALLOWED_GRASS | TILE_PEARLSTONE | 147
                | TILE_CRIMSON_GRASS | TILE_CRIMSTONE
        )
    }

    fn is_door_or_platform(&self, tile: TileId) -> bool {
        matches!(
            tile.get(),
            TILE_DOOR_CLOSED | TILE_DOOR_OPEN | TILE_PLATFORM
        )
    }

    fn is_light_source(&self, tile: TileId) -> bool {
        matches!(
            tile.get(),
            TILE_TORCH | TILE_CANDLE | TILE_LANTERN | TILE_CAMPFIRE | TILE_GLOWSTICK
        )
    }

    fn is_flat_surface(&self, tile: TileId) -> bool {
        matches!(tile.get(), TILE_TABLE | TILE_WORK_BENCH)
    }

    fn is_comfort_item(&self, tile: TileId) -> bool {
        matches!(tile.get(), TILE_CHAIR | TILE_BED)
    }

    fn evil_score(&self, tile: TileId) -> i32 {
        match tile.get() {
            TILE_CORRUPT_GRASS | TILE_EBONSTONE | TILE_CRIMSON_GRASS | TILE_CRIMSTONE => 1,
            TILE_SUNFLOWER | TILE_HALLOWED_GRASS | TILE_PEARLSTONE => -1,
            _ => 0,
        }
    }
}

/// Successful housing validation summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HousingReport {
    /// Flooded interior tile count.
    pub interior_tiles: usize,
    /// Bounding rectangle of the interior plus its one-tile border.
    pub bounds: Rect,
    /// Solid floor tile selected as the NPC home position.
    pub home_tile: IVec2,
    /// Summed evil score over the interior and enclosing border.
    pub evil_score: i32,
}

fn is_passable<C: HousingTileClassifier>(world: &WorldTiles, p: IVec2, classifier: &C) -> bool {
    world.get(p).is_some_and(|cell| match cell.active {
        Some(tile) => !classifier.is_solid(tile) && !classifier.is_door_or_platform(tile),
        None => true,
    })
}

/// Flood-fill from `start` and validate Terraria-style town NPC housing.
pub fn validate_housing<C: HousingTileClassifier>(
    world: &WorldTiles,
    start: IVec2,
    classifier: &C,
) -> Result<HousingReport, HousingError> {
    if !world.in_bounds(start) {
        return Err(HousingError::OutOfBounds);
    }
    if !is_passable(world, start, classifier) {
        return Err(HousingError::TooSmall(0));
    }

    let mut interior: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut queue: Vec<IVec2> = Vec::new();
    let mut head = 0usize;
    interior.insert((start.x, start.y));
    queue.push(start);
    let mut has_entrance = false;

    while head < queue.len() {
        let p = queue[head];
        head += 1;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = IVec2::new(p.x + dx, p.y + dy);
            if !world.in_bounds(next) {
                return Err(HousingError::OutOfBounds);
            }
            let active = world.get(next).and_then(|cell| cell.active);
            let blocked = match active {
                Some(tile) if classifier.is_door_or_platform(tile) => {
                    has_entrance = true;
                    true
                }
                Some(tile) => classifier.is_solid(tile),
                None => false,
            };
            if blocked || !interior.insert((next.x, next.y)) {
                continue;
            }
            if interior.len() >= MAX_INTERIOR_TILES {
                return Err(HousingError::TooLarge(interior.len()));
            }
            queue.push(next);
        }
    }

    let interior_count = interior.len();
    let mut border: BTreeSet<(i32, i32)> = BTreeSet::new();
    for &(x, y) in &interior {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let cell = (x + dx, y + dy);
                if !interior.contains(&cell)
                    && border.insert(cell)
                    && !world.in_bounds(IVec2::new(cell.0, cell.1))
                {
                    return Err(HousingError::OutOfBounds);
                }
            }
        }
    }
    if interior_count < MIN_INTERIOR_TILES && interior_count + border.len() < MIN_TOTAL_TILES {
        return Err(HousingError::TooSmall(interior_count));
    }

    let (mut has_light, mut has_flat_surface, mut has_comfort) = (false, false, false);
    for &(x, y) in &interior {
        let cell = world.get(IVec2::new(x, y)).expect("interior in bounds");
        if cell.wall.is_none() {
            return Err(HousingError::MissingWall);
        }
        if let Some(tile) = cell.active {
            has_light |= classifier.is_light_source(tile);
            has_flat_surface |= classifier.is_flat_surface(tile);
            has_comfort |= classifier.is_comfort_item(tile);
        }
    }
    if !has_light {
        return Err(HousingError::MissingLightSource);
    }
    if !has_flat_surface {
        return Err(HousingError::MissingFlatSurface);
    }
    if !has_comfort {
        return Err(HousingError::MissingComfortItem);
    }
    if !has_entrance {
        return Err(HousingError::MissingEntrance);
    }

    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let mut evil_score = 0i32;
    for &(x, y) in interior.iter().chain(border.iter()) {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        let cell = world.get(IVec2::new(x, y)).expect("room in bounds");
        if let Some(tile) = cell.active {
            evil_score += classifier.evil_score(tile);
        }
    }
    if evil_score >= EVIL_LIMIT {
        return Err(HousingError::Corrupted(evil_score));
    }
    let bounds = Rect::new(
        min_x,
        min_y,
        (max_x - min_x + 1) as u32,
        (max_y - min_y + 1) as u32,
    );

    let mut ordered: Vec<IVec2> = interior.iter().map(|&(x, y)| IVec2::new(x, y)).collect();
    ordered.sort_unstable_by_key(|p| (Reverse(p.y), p.x));
    let home_tile = ordered
        .into_iter()
        .find_map(|p| {
            let below = IVec2::new(p.x, p.y + 1);
            let floor = world.get(below)?.active?;
            if !classifier.is_solid(floor) {
                return None;
            }
            let clear = [p, IVec2::new(p.x, p.y - 1), IVec2::new(p.x, p.y - 2)]
                .into_iter()
                .all(|q| interior.contains(&(q.x, q.y)));
            clear.then_some(below)
        })
        .ok_or(HousingError::NoFloorStandTile)?;

    Ok(HousingReport {
        interior_tiles: interior_count,
        bounds,
        home_tile,
        evil_score,
    })
}

/// Biome categories used by town NPC happiness preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TownBiome {
    /// Surface forest.
    Forest,
    /// Snow and ice surface.
    Snow,
    /// Surface desert.
    Desert,
    /// Underground jungle.
    Jungle,
    /// Ocean edges.
    Ocean,
    /// Underground or cavern layer.
    Underground,
    /// Hallowed surface.
    Hallow,
    /// Glowing mushroom biome.
    Mushroom,
}

/// Result of evaluating town NPC happiness.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HappinessReport {
    /// Purchase price multiplier clamped to `0.75..=1.50`.
    pub price_multiplier: f32,
    /// Whether a pylon is sold (`<= 0.90` and at least one neighbor).
    pub sells_pylon: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attitude {
    Loved,
    Liked,
    Neutral,
    Disliked,
    Hated,
}

impl Attitude {
    const fn delta_bp(self) -> i32 {
        match self {
            Self::Loved => -10,
            Self::Liked => -5,
            Self::Neutral => 0,
            Self::Disliked => 5,
            Self::Hated => 10,
        }
    }
}

// Canonical vanilla town NPC IDs.
const NPC_MERCHANT: u16 = 17;
const NPC_NURSE: u16 = 18;
const NPC_ARMS_DEALER: u16 = 19;
const NPC_DRYAD: u16 = 20;
const NPC_GUIDE: u16 = 22;
const NPC_DEMOLITIONIST: u16 = 38;
const NPC_GOBLIN_TINKERER: u16 = 107;
const NPC_MECHANIC: u16 = 124;

fn biome_attitude(npc_id: u16, biome: TownBiome) -> Attitude {
    use Attitude::{Disliked, Hated, Liked, Loved, Neutral};
    use TownBiome::*;
    match (npc_id, biome) {
        (NPC_GUIDE | NPC_MERCHANT, Forest) => Loved,
        (NPC_GUIDE | NPC_MERCHANT, Ocean) => Liked,
        (NPC_GUIDE | NPC_MERCHANT, Desert) => Disliked,
        (NPC_GUIDE | NPC_MERCHANT, Snow) => Hated,
        (NPC_NURSE, Hallow) => Loved,
        (NPC_NURSE, Desert) => Liked,
        (NPC_NURSE, Snow) => Disliked,
        (NPC_NURSE, Underground) => Hated,
        (NPC_DEMOLITIONIST, Underground) => Loved,
        (NPC_DEMOLITIONIST, Snow) => Liked,
        (NPC_DEMOLITIONIST, Forest) => Disliked,
        (NPC_DEMOLITIONIST, Hallow) => Hated,
        (NPC_ARMS_DEALER, Desert) => Loved,
        (NPC_ARMS_DEALER, Hallow) => Liked,
        (NPC_ARMS_DEALER, Snow) => Disliked,
        (NPC_ARMS_DEALER, Jungle) => Hated,
        (NPC_DRYAD, Jungle) => Loved,
        (NPC_DRYAD, Forest) => Liked,
        (NPC_DRYAD, Desert) => Disliked,
        (NPC_DRYAD, Hallow) => Hated,
        (NPC_GOBLIN_TINKERER, Underground) => Loved,
        (NPC_GOBLIN_TINKERER, Jungle) => Liked,
        (NPC_GOBLIN_TINKERER, Ocean) => Disliked,
        (NPC_GOBLIN_TINKERER, Hallow) => Hated,
        (NPC_MECHANIC, Snow) => Loved,
        (NPC_MECHANIC, Underground) => Liked,
        (NPC_MECHANIC, Forest) => Disliked,
        (NPC_MECHANIC, Jungle) => Hated,
        _ => Neutral,
    }
}

fn neighbor_attitude(npc_id: u16, other_id: u16) -> Attitude {
    use Attitude::{Disliked, Liked, Neutral};
    match (npc_id, other_id) {
        (NPC_GUIDE, NPC_MERCHANT) | (NPC_MERCHANT, NPC_GUIDE) => Liked,
        (NPC_GUIDE, NPC_DRYAD) | (NPC_DRYAD, NPC_GUIDE) => Liked,
        (NPC_NURSE, NPC_ARMS_DEALER) | (NPC_ARMS_DEALER, NPC_NURSE) => Liked,
        (NPC_GOBLIN_TINKERER, NPC_MECHANIC) | (NPC_MECHANIC, NPC_GOBLIN_TINKERER) => Liked,
        (NPC_DEMOLITIONIST, NPC_GUIDE) | (NPC_GUIDE, NPC_DEMOLITIONIST) => Liked,
        (NPC_MERCHANT, NPC_DRYAD) | (NPC_DRYAD, NPC_MERCHANT) => Disliked,
        (NPC_NURSE, NPC_DEMOLITIONIST) | (NPC_DEMOLITIONIST, NPC_NURSE) => Disliked,
        (NPC_ARMS_DEALER, NPC_GUIDE) | (NPC_GUIDE, NPC_ARMS_DEALER) => Disliked,
        (NPC_MECHANIC, NPC_ARMS_DEALER) | (NPC_ARMS_DEALER, NPC_MECHANIC) => Disliked,
        (NPC_GOBLIN_TINKERER, NPC_NURSE) | (NPC_NURSE, NPC_GOBLIN_TINKERER) => Disliked,
        (NPC_DEMOLITIONIST, NPC_MERCHANT) | (NPC_MERCHANT, NPC_DEMOLITIONIST) => Disliked,
        _ => Neutral,
    }
}

/// Evaluate a town NPC's biome and nearby-neighbor happiness.
pub fn calculate_happiness(npc: NpcId, biome: TownBiome, neighbors: &[NpcId]) -> HappinessReport {
    let npc_id = npc.get();
    let mut delta_bp = biome_attitude(npc_id, biome).delta_bp();
    let mut nearby = 0usize;
    for other in neighbors {
        if other.get() == npc_id {
            continue;
        }
        nearby += 1;
        delta_bp += neighbor_attitude(npc_id, other.get()).delta_bp();
    }
    let clamped_bp = (100 + delta_bp).clamp(75, 150);
    let price_multiplier = clamped_bp as f32 / 100.0;
    HappinessReport {
        price_multiplier,
        sells_pylon: nearby >= 1 && price_multiplier <= 0.90,
    }
}

/// One item in a town NPC shop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShopEntry {
    /// Item sold by the NPC.
    pub item_id: ItemId,
    /// Undiscounted price in copper coins.
    pub base_price_copper: u32,
}

impl ShopEntry {
    /// Construct a shop entry.
    pub const fn new(item_id: ItemId, base_price_copper: u32) -> Self {
        Self {
            item_id,
            base_price_copper,
        }
    }
}

/// Ordered inventory of a town NPC shop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopInventory {
    /// Items in shop slot order.
    pub entries: Vec<ShopEntry>,
}

impl ShopInventory {
    /// Construct an inventory from entries.
    pub fn new(entries: Vec<ShopEntry>) -> Self {
        Self { entries }
    }

    /// Number of shop slots.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the shop offers no items.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Borrow shop entries in slot order.
    pub fn entries(&self) -> &[ShopEntry] {
        &self.entries
    }

    /// Price for `index` under `happiness_mult`, rounded to nearest copper.
    ///
    /// Out-of-range indices return zero; non-finite multipliers use `1.0` and
    /// all multipliers are clamped to `0.75..=1.50`.
    pub fn price_for(&self, index: usize, happiness_mult: f32) -> u32 {
        let Some(entry) = self.entries.get(index) else {
            return 0;
        };
        let mult = if happiness_mult.is_finite() {
            happiness_mult.clamp(0.75, 1.50)
        } else {
            1.0
        };
        (entry.base_price_copper as f32 * mult + 0.5) as u32
    }

    fn from_raw(entries: &[(u16, u32)]) -> Self {
        let entries = entries
            .iter()
            .map(|&(raw_id, base_price_copper)| {
                let item_id = ItemId::new(raw_id).expect("starter shop item ID must be valid");
                ShopEntry::new(item_id, base_price_copper)
            })
            .collect();
        Self { entries }
    }

    /// Starter shop for the given NPC, or an empty inventory otherwise.
    pub fn starter_for(npc: NpcId) -> Self {
        match npc.get() {
            NPC_MERCHANT => Self::merchant(),
            NPC_NURSE => Self::nurse(),
            NPC_DEMOLITIONIST => Self::demolitionist(),
            NPC_ARMS_DEALER => Self::arms_dealer(),
            NPC_DRYAD => Self::dryad(),
            NPC_GOBLIN_TINKERER => Self::goblin_tinkerer(),
            _ => Self::default(),
        }
    }

    /// Alias for [`Self::starter_for`].
    pub fn for_npc(npc: NpcId) -> Self {
        Self::starter_for(npc)
    }

    /// Guide/Merchant starter stock: torches, potions, arrows, rope, and wood.
    pub fn merchant() -> Self {
        Self::from_raw(&[(8, 50), (28, 300), (40, 5), (965, 10), (9, 50)])
    }

    /// Nurse starter stock: healing and mana potions.
    pub fn nurse() -> Self {
        Self::from_raw(&[(28, 300), (188, 1000), (189, 250), (499, 5000)])
    }

    /// Demolitionist starter stock: explosive consumables.
    pub fn demolitionist() -> Self {
        Self::from_raw(&[(166, 100), (167, 2000), (168, 75), (235, 500)])
    }

    /// Arms Dealer starter stock: guns and flares.
    pub fn arms_dealer() -> Self {
        Self::from_raw(&[(96, 15000), (98, 350000), (930, 5000), (931, 100)])
    }

    /// Dryad starter stock: purification powder, seeds, and a sunflower.
    pub fn dryad() -> Self {
        Self::from_raw(&[(66, 75), (63, 1000), (307, 500), (308, 500)])
    }

    /// Goblin Tinkerer starter stock: mobility and tinkering equipment.
    pub fn goblin_tinkerer() -> Self {
        Self::from_raw(&[(128, 50000), (84, 20000), (395, 50000), (159, 20)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::WallId;

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }
    fn wall(id: u16) -> WallId {
        WallId::new(id).unwrap()
    }
    fn npc(id: u16) -> NpcId {
        NpcId::new(id).unwrap()
    }
    fn validate(world: &WorldTiles, start: IVec2) -> Result<HousingReport, HousingError> {
        validate_housing(world, start, &DefaultHousingClassifier)
    }

    fn rect_house(interior_w: usize, interior_h: usize) -> (WorldTiles, IVec2) {
        let mut world = WorldTiles::new(interior_w + 4, interior_h + 4);
        let (ox, oy) = (2usize, 2usize);
        for y in oy..oy + interior_h + 2 {
            for x in ox..ox + interior_w + 2 {
                let border =
                    x == ox || x == ox + interior_w + 1 || y == oy || y == oy + interior_h + 1;
                let pos = IVec2::new(x as i32, y as i32);
                if border {
                    world.set_tile(pos, tile(TILE_STONE));
                } else {
                    world.set_wall(pos, Some(wall(1)));
                }
            }
        }
        world.set_tile(
            IVec2::new((ox + interior_w / 2) as i32, (oy + interior_h + 1) as i32),
            tile(TILE_DOOR_CLOSED),
        );
        let (ix, iy) = ((ox + 1) as i32, (oy + 1) as i32);
        let bottom = iy + interior_h as i32 - 1;
        world.set_tile(IVec2::new(ix, iy), tile(TILE_TORCH));
        world.set_tile(IVec2::new(ix + 1, bottom), tile(TILE_TABLE));
        world.set_tile(IVec2::new(ix + 2, bottom), tile(TILE_CHAIR));
        let start = IVec2::new(ix + interior_w as i32 / 2, iy + interior_h as i32 / 2);
        (world, start)
    }

    #[test]
    fn default_classifier_covers_canonical_tiles() {
        let c = DefaultHousingClassifier::new();
        assert!([1, 25, 203].into_iter().all(|id| c.is_solid(tile(id))));
        assert!(
            [10, 11, 19]
                .into_iter()
                .all(|id| c.is_door_or_platform(tile(id)))
        );
        assert!(c.is_light_source(tile(TILE_TORCH)));
        assert!([14, 18].into_iter().all(|id| c.is_flat_surface(tile(id))));
        assert!([15, 79].into_iter().all(|id| c.is_comfort_item(tile(id))));
        assert_eq!(c.evil_score(tile(25)), 1);
        assert_eq!(c.evil_score(tile(203)), 1);
        assert_eq!(c.evil_score(tile(27)), -1);
        assert_eq!(c.evil_score(tile(1)), 0);
    }

    #[test]
    fn valid_house_passes_with_report() {
        let (world, start) = rect_house(6, 6);
        let report = validate(&world, start).unwrap();
        assert_eq!(report.interior_tiles, 36);
        assert_eq!(report.bounds, Rect::new(2, 2, 8, 8));
        assert_eq!(report.home_tile, IVec2::new(3, 9));
        assert_eq!(report.evil_score, 0);
    }

    #[test]
    fn missing_house_requirements_return_exact_errors() {
        let (mut world, start) = rect_house(6, 6);
        world.set_tile(IVec2::new(5, 9), tile(TILE_STONE));
        assert_eq!(validate(&world, start), Err(HousingError::MissingEntrance));

        let (mut world, start) = rect_house(6, 6);
        world.clear_tile(IVec2::new(3, 3));
        assert_eq!(
            validate(&world, start),
            Err(HousingError::MissingLightSource)
        );

        let (mut world, start) = rect_house(6, 6);
        world.clear_tile(IVec2::new(4, 8));
        assert_eq!(
            validate(&world, start),
            Err(HousingError::MissingFlatSurface)
        );

        let (mut world, start) = rect_house(6, 6);
        world.clear_tile(IVec2::new(5, 8));
        assert_eq!(
            validate(&world, start),
            Err(HousingError::MissingComfortItem)
        );

        let (mut world, start) = rect_house(6, 6);
        world.set_wall(start, None);
        assert_eq!(validate(&world, start), Err(HousingError::MissingWall));
    }

    #[test]
    fn size_and_bounds_limits_are_enforced() {
        let (small, start) = rect_house(4, 4);
        assert_eq!(validate(&small, start), Err(HousingError::TooSmall(16)));
        let (large, start) = rect_house(30, 26);
        assert_eq!(validate(&large, start), Err(HousingError::TooLarge(750)));
        let (world, _) = rect_house(6, 6);
        assert_eq!(
            validate(&world, IVec2::new(-1, 0)),
            Err(HousingError::OutOfBounds)
        );
    }

    #[test]
    fn corruption_platform_entrance_and_floor_requirements() {
        let (mut world, start) = rect_house(5, 120);
        for y in 2..=123 {
            for x in 2..=8 {
                let p = IVec2::new(x, y);
                if p != IVec2::new(4, 123)
                    && world.get(p).and_then(|cell| cell.active) == Some(tile(TILE_STONE))
                {
                    world.set_tile(p, tile(TILE_EBONSTONE));
                }
            }
        }
        assert_eq!(validate(&world, start), Err(HousingError::Corrupted(253)));

        let (mut world, start) = rect_house(6, 6);
        world.set_tile(IVec2::new(5, 9), tile(TILE_STONE));
        world.set_tile(IVec2::new(3, 9), tile(TILE_PLATFORM));
        let report = validate(&world, start).unwrap();
        assert_eq!(report.home_tile, IVec2::new(4, 9));
        for x in 2..=9 {
            world.set_tile(IVec2::new(x, 9), tile(TILE_PLATFORM));
        }
        assert_eq!(validate(&world, start), Err(HousingError::NoFloorStandTile));
    }

    #[test]
    fn happiness_preferences_pylon_and_clamping() {
        let (guide, merchant, dryad) = (npc(NPC_GUIDE), npc(NPC_MERCHANT), npc(NPC_DRYAD));
        let alone = calculate_happiness(guide, TownBiome::Forest, &[]);
        assert_eq!(alone.price_multiplier, 0.90);
        assert!(!alone.sells_pylon);

        let with_merchant = calculate_happiness(guide, TownBiome::Forest, &[merchant]);
        assert_eq!(with_merchant.price_multiplier, 0.85);
        assert!(with_merchant.sells_pylon);

        let dryad_jungle = calculate_happiness(dryad, TownBiome::Jungle, &[guide]);
        assert!(dryad_jungle.price_multiplier <= 0.90 && dryad_jungle.sells_pylon);

        let unhappy = calculate_happiness(merchant, TownBiome::Snow, &[dryad]);
        assert!(unhappy.price_multiplier > 1.0 && !unhappy.sells_pylon);

        for (id, biome) in [
            (NPC_GUIDE, TownBiome::Forest),
            (NPC_MERCHANT, TownBiome::Forest),
            (NPC_NURSE, TownBiome::Hallow),
            (NPC_DEMOLITIONIST, TownBiome::Underground),
            (NPC_ARMS_DEALER, TownBiome::Desert),
            (NPC_DRYAD, TownBiome::Jungle),
            (NPC_GOBLIN_TINKERER, TownBiome::Underground),
            (NPC_MECHANIC, TownBiome::Snow),
        ] {
            assert!(calculate_happiness(npc(id), biome, &[]).price_multiplier < 1.0);
        }
        assert!(!calculate_happiness(guide, TownBiome::Forest, &[guide]).sells_pylon);
        assert_eq!(
            calculate_happiness(guide, TownBiome::Forest, &[merchant; 20]).price_multiplier,
            0.75
        );
        assert_eq!(
            calculate_happiness(merchant, TownBiome::Snow, &[dryad; 20]).price_multiplier,
            1.50
        );
    }

    #[test]
    fn starter_shops_and_pricing() {
        for id in [
            NPC_MERCHANT,
            NPC_NURSE,
            NPC_DEMOLITIONIST,
            NPC_ARMS_DEALER,
            NPC_DRYAD,
            NPC_GOBLIN_TINKERER,
        ] {
            let shop = ShopInventory::starter_for(npc(id));
            assert!(!shop.is_empty());
            assert_eq!(ShopInventory::for_npc(npc(id)), shop);
            assert!(shop.entries().iter().all(|e| e.base_price_copper > 0));
        }
        assert!(ShopInventory::starter_for(npc(1)).is_empty());

        let merchant = ShopInventory::merchant();
        assert_eq!(merchant.len(), 5);
        assert_eq!(merchant.entries()[1].base_price_copper, 300);
        assert_eq!(merchant.price_for(1, 1.0), 300);
        assert_eq!(merchant.price_for(1, 0.85), 255);
        assert_eq!(merchant.price_for(1, 0.50), 225);
        assert_eq!(merchant.price_for(1, 2.0), 450);
        assert_eq!(merchant.price_for(1, f32::NAN), 300);
        assert_eq!(merchant.price_for(999, 1.0), 0);
    }
}
