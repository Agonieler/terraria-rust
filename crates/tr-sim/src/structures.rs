//! Vanilla worldgen structures: underground cabins, living trees, sky islands, dungeon, temple, aether, underworld ruins.

use self::StructureKind as Kind;
use crate::tiles::{LiquidKind, WorldTiles};
use crate::worldgen::WorldRng;
use alloc::vec;
use alloc::vec::Vec;
use tr_core::{IVec2, ItemId, Rect, TileId, WallId};

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// One stack of loot stored in a generated chest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LootEntry {
    /// Item identifier.
    pub item_id: ItemId,
    /// Stack size.
    pub count: u16,
}

/// A chest placed by a structure builder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedChest {
    /// Chest tile coordinate.
    pub pos: IVec2,
    /// Chest style/frame variant.
    pub biome_style: u8,
    /// Deterministic loot rolled for this chest.
    pub loot: Vec<LootEntry>,
}

/// Vanilla worldgen structure family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StructureKind {
    /// Hollow wooden cavern cabin.
    UndergroundCabin,
    /// Large living tree with a canopy, trunk shaft, and root room.
    LivingTree,
    /// Sandstone desert pyramid with a burial chamber.
    DesertPyramid,
    /// Cloud-based floating island with a skyware house.
    FloatingIsland,
    /// Pillared surface dungeon entrance and descending hall.
    DungeonEntrance,
    /// Lihzahrd brick temple with an altar chamber.
    JungleTemple,
    /// Oval stone cavern holding a Shimmer pool.
    AetherShimmer,
    /// Multi-story Obsidian Brick underworld tower.
    UnderworldRuin,
}

/// Result of placing one structure into a tile grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructurePlacement {
    /// Family of structure that was built.
    pub kind: StructureKind,
    /// Clipped bounding rectangle of all written cells.
    pub bounds: Rect,
    /// Loot chests placed by the builder.
    pub chests: Vec<PlacedChest>,
}

// ---------------------------------------------------------------------------
// Public 1.4 format IDs and building helpers
// ---------------------------------------------------------------------------

const fn tile(id: u16) -> TileId {
    match TileId::new(id) {
        Ok(t) => t,
        Err(_) => panic!("invalid tile ID"),
    }
}

const fn wall(id: u16) -> WallId {
    match WallId::new(id) {
        Ok(w) => w,
        Err(_) => panic!("invalid wall ID"),
    }
}

const fn item(id: u16) -> ItemId {
    match ItemId::new(id) {
        Ok(i) => i,
        Err(_) => panic!("invalid item ID"),
    }
}

const TILE_DIRT: TileId = tile(0);
const TILE_STONE: TileId = tile(1);
const TILE_GRASS: TileId = tile(2);
const TILE_TORCH: TileId = tile(4);
const TILE_DOOR: TileId = tile(10);
const TILE_PLATFORM: TileId = tile(19);
const TILE_CHEST: TileId = tile(21);
const TILE_OBSIDIAN_BRICK: TileId = tile(64);
const TILE_CLOUD: TileId = tile(189);
const TILE_RAIN_CLOUD: TileId = tile(190);
const TILE_LIVING_WOOD: TileId = tile(191);
const TILE_LEAF: TileId = tile(192);
const TILE_SUNPLATE: TileId = tile(202);
const TILE_LIHZAHRD_BRICK: TileId = tile(226);
const TILE_LIHZAHRD_ALTAR: TileId = tile(237);

const WID_STONE: WallId = wall(1);
const WID_OBSIDIAN_BRICK: WallId = wall(27);
const WID_LIVING_WOOD: WallId = wall(78);
const WID_LIHZAHRD: WallId = wall(87);
const WID_SKYWARE: WallId = wall(89);

const STYLE_WOOD: u8 = 0;
const STYLE_LIVING_TREE: u8 = 1;
const STYLE_DUNGEON: u8 = 2;
const STYLE_LIHZAHRD: u8 = 3;
const STYLE_SKYWARE: u8 = 4;
const STYLE_DESERT: u8 = 5;
const STYLE_SHADOW: u8 = 7;

const ITEM_TORCH: ItemId = item(8);
const ITEM_LESSER_HEALING_POTION: ItemId = item(28);
const ITEM_MAGIC_MIRROR: ItemId = item(50);
const ITEM_CLOUD_IN_A_BOTTLE: ItemId = item(53);
const ITEM_HERMES_BOOTS: ItemId = item(54);
const ITEM_STARFURY: ItemId = item(65);
const ITEM_LUCKY_HORSESHOE: ItemId = item(158);
const ITEM_SHINY_RED_BALLOON: ItemId = item(159);
const ITEM_HELLSTONE_BAR: ItemId = item(175);
const ITEM_HEALING_POTION: ItemId = item(188);
const ITEM_LIVING_WOOD_WAND: ItemId = item(1915);
const ITEM_LEAF_WAND: ItemId = item(1916);
const ITEM_LIHZAHRD_POWER_CELL: ItemId = item(2673);

/// Half-open `(min_x, min_y, max_x, max_y)` tile rectangle.
type Span = (i32, i32, i32, i32);

fn fill(w: &mut WorldTiles, area: Span, id: TileId) {
    let (x0, y0, x1, y1) = area;
    for y in y0..y1 {
        for x in x0..x1 {
            w.set_tile(IVec2::new(x, y), id);
        }
    }
}

fn carve(w: &mut WorldTiles, area: Span, backdrop: WallId) {
    let (x0, y0, x1, y1) = area;
    for y in y0..y1 {
        for x in x0..x1 {
            let pos = IVec2::new(x, y);
            w.set_tile_opt(pos, None);
            w.clear_liquid(pos);
            w.set_wall(pos, Some(backdrop));
        }
    }
}

fn outline(w: &mut WorldTiles, area: Span, thickness: i32, id: TileId) {
    let (x0, y0, x1, y1) = area;
    fill(w, (x0, y0, x1, y0 + thickness), id);
    fill(w, (x0, y1 - thickness, x1, y1), id);
    fill(w, (x0, y0, x0 + thickness, y1), id);
    fill(w, (x1 - thickness, y0, x1, y1), id);
}

fn clip_bounds(w: &WorldTiles, x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
    let (w, h) = (w.width() as i32, w.height() as i32);
    let (x0, y0) = (x0.clamp(0, w), y0.clamp(0, h));
    let (x1, y1) = (x1.clamp(0, w), y1.clamp(0, h));
    Rect::new(x0, y0, (x1 - x0).max(0) as u32, (y1 - y0).max(0) as u32)
}

fn done(w: &WorldTiles, kind: Kind, area: Span, chests: Vec<PlacedChest>) -> StructurePlacement {
    let (x0, y0, x1, y1) = area;
    StructurePlacement {
        kind,
        bounds: clip_bounds(w, x0, y0, x1, y1),
        chests,
    }
}

const fn loot_entry(item_id: ItemId, count: u16) -> LootEntry {
    LootEntry { item_id, count }
}

fn rolled(rng: &mut WorldRng, item_id: ItemId, min: i32, max: i32) -> LootEntry {
    loot_entry(item_id, rng.range_i32(min, max) as u16)
}

fn chest(
    w: &mut WorldTiles,
    out: &mut Vec<PlacedChest>,
    x: i32,
    y: i32,
    style: u8,
    loot: Vec<LootEntry>,
) {
    let pos = IVec2::new(x, y);
    if !w.in_bounds(pos) {
        return;
    }
    w.set_tile(pos, TILE_CHEST);
    w.set_frame(pos, 0, i16::from(style) * 36);
    out.push(PlacedChest {
        pos,
        biome_style: style,
        loot,
    });
}

// ---------------------------------------------------------------------------
// Loot tables
// ---------------------------------------------------------------------------

fn cavern_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    let main = match rng.range_i32(0, 4) {
        0 => ITEM_HERMES_BOOTS,
        1 => ITEM_CLOUD_IN_A_BOTTLE,
        2 => ITEM_MAGIC_MIRROR,
        _ => ITEM_SHINY_RED_BALLOON,
    };
    let mut v = vec![
        loot_entry(main, 1),
        rolled(rng, ITEM_TORCH, 6, 16),
        rolled(rng, ITEM_LESSER_HEALING_POTION, 1, 4),
    ];
    if rng.chance(0.5) {
        v.push(loot_entry(ITEM_HEALING_POTION, 1));
    }
    v
}

fn living_tree_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    let wand = if rng.chance(0.5) {
        ITEM_LIVING_WOOD_WAND
    } else {
        ITEM_LEAF_WAND
    };
    vec![
        loot_entry(wand, 1),
        rolled(rng, ITEM_TORCH, 5, 12),
        rolled(rng, ITEM_LESSER_HEALING_POTION, 1, 3),
    ]
}

fn skyware_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    let main = match rng.range_i32(0, 3) {
        0 => ITEM_STARFURY,
        1 => ITEM_LUCKY_HORSESHOE,
        _ => ITEM_SHINY_RED_BALLOON,
    };
    vec![
        loot_entry(main, 1),
        rolled(rng, ITEM_TORCH, 6, 14),
        rolled(rng, ITEM_HEALING_POTION, 1, 3),
    ]
}

fn dungeon_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    let mut v = vec![
        rolled(rng, ITEM_TORCH, 8, 18),
        rolled(rng, ITEM_LESSER_HEALING_POTION, 1, 4),
        rolled(rng, ITEM_HEALING_POTION, 1, 3),
    ];
    if rng.chance(0.5) {
        v.push(loot_entry(ITEM_MAGIC_MIRROR, 1));
    }
    v
}

fn temple_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    vec![
        loot_entry(ITEM_LIHZAHRD_POWER_CELL, 1),
        rolled(rng, ITEM_TORCH, 10, 20),
        rolled(rng, ITEM_HEALING_POTION, 1, 4),
    ]
}

fn shadow_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    vec![
        rolled(rng, ITEM_HELLSTONE_BAR, 5, 13),
        rolled(rng, ITEM_TORCH, 10, 20),
        rolled(rng, ITEM_HEALING_POTION, 1, 3),
    ]
}

fn desert_loot(rng: &mut WorldRng) -> Vec<LootEntry> {
    vec![
        rolled(rng, ITEM_TORCH, 6, 16),
        rolled(rng, ITEM_LESSER_HEALING_POTION, 1, 4),
        loot_entry(ITEM_MAGIC_MIRROR, 1),
    ]
}

// ---------------------------------------------------------------------------
// Structure builders
// ---------------------------------------------------------------------------

/// Build a hollow underground wooden cabin centered near `center`.
pub fn place_underground_cabin(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    center: IVec2,
    wood: TileId,
    wall_id: WallId,
) -> StructurePlacement {
    let width = rng.range_i32(13, 17);
    let height = rng.range_i32(7, 10);
    let left = center.x - width / 2;
    let top = center.y - height / 2;
    let right = left + width;
    let bottom = top + height;

    carve(w, (left, top, right, bottom), wall_id);
    outline(w, (left, top, right, bottom), 1, wood);
    fill(w, (left + 2, top + 2, right - 2, top + 3), TILE_PLATFORM);
    if height >= 8 {
        fill(w, (left + 2, top + 4, right - 3, top + 5), TILE_PLATFORM);
    }
    let door_x = if rng.chance(0.5) { left } else { right - 1 };
    for y in (bottom - 4)..=(bottom - 2) {
        w.set_tile(IVec2::new(door_x, y), TILE_DOOR);
    }
    w.set_tile(IVec2::new(left + 2, top + 1), TILE_TORCH);
    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        left + 2,
        bottom - 2,
        STYLE_WOOD,
        cavern_loot(rng),
    );
    done(
        w,
        Kind::UndergroundCabin,
        (left, top, right, bottom),
        chests,
    )
}

/// Build a living tree rooted at `surface_pos` with a hollow shaft and root room.
pub fn place_living_tree(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    surface: IVec2,
) -> StructurePlacement {
    let trunk_height = rng.range_i32(30, 40);
    let crown_rx = rng.range_i32(7, 11);
    let crown_ry = rng.range_i32(5, 8);
    let root_depth = rng.range_i32(9, 15);
    let cx = surface.x;
    let base_y = surface.y;
    let top_y = base_y - trunk_height;

    let rx_sq = i64::from(crown_rx) * i64::from(crown_rx);
    let ry_sq = i64::from(crown_ry) * i64::from(crown_ry);
    let limit = rx_sq * ry_sq;
    for dy in -crown_ry..=crown_ry {
        let dy_term = i64::from(dy) * i64::from(dy) * rx_sq;
        for dx in -crown_rx..=crown_rx {
            let dx_term = i64::from(dx) * i64::from(dx) * ry_sq;
            if dx_term + dy_term <= limit {
                w.set_tile(IVec2::new(cx + dx, top_y + dy), TILE_LEAF);
            }
        }
    }
    for y in top_y..=base_y {
        let half = if (base_y - y) * 3 < trunk_height {
            3
        } else {
            2
        };
        fill(w, (cx - half, y, cx + half + 1, y + 1), TILE_LIVING_WOOD);
    }

    let room_w = rng.range_i32(9, 13);
    let floor_y = base_y + root_depth;
    let room_top = floor_y - 4;
    let room_left = cx - room_w / 2;
    let room_right = room_left + room_w;
    carve(
        w,
        (room_left, room_top, room_right, floor_y + 1),
        WID_LIVING_WOOD,
    );
    outline(
        w,
        (room_left, room_top, room_right, floor_y + 1),
        1,
        TILE_LIVING_WOOD,
    );

    let (shaft_l, shaft_r) = (cx - 1, cx + 2);
    carve(w, (shaft_l, top_y + 3, shaft_r, floor_y), WID_LIVING_WOOD);
    let mut plat_y = top_y + 6;
    while plat_y + 2 < room_top {
        fill(w, (shaft_l, plat_y, shaft_r, plat_y + 1), TILE_PLATFORM);
        plat_y += 5;
    }
    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        room_left + 2,
        floor_y - 1,
        STYLE_LIVING_TREE,
        living_tree_loot(rng),
    );
    let min_x = (cx - crown_rx).min(room_left);
    let max_x = (cx + crown_rx + 1).max(room_right);
    done(
        w,
        Kind::LivingTree,
        (min_x, top_y - crown_ry, max_x, floor_y + 1),
        chests,
    )
}

/// Build a floating island with clouds, a grass island, and a skyware house.
pub fn place_floating_island(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    center: IVec2,
) -> StructurePlacement {
    let (cx, cy) = (center.x, center.y);
    let rx = rng.range_i32(14, 19);
    let depth = rng.range_i32(5, 8);
    let house_w = rng.range_i32(9, 12);
    let house_h = rng.range_i32(5, 8);
    let rain_phase = rng.range_i32(0, 3);

    let mut max_y = cy + 1;
    for dx in -rx..=rx {
        let t = dx as f32 / rx as f32;
        let curve = (1.0 - t * t).max(0.0);
        let top = cy + ((1.0 - curve) * 3.0) as i32;
        let bottom = top + 1 + (curve * depth as f32) as i32;
        for y in top..=bottom {
            let id = if y == top { TILE_GRASS } else { TILE_DIRT };
            w.set_tile(IVec2::new(cx + dx, y), id);
        }
        max_y = max_y.max(bottom + 1);
        if dx.abs() <= rx * 2 / 3 {
            let cloud_top = bottom + 1 + ((1.0 - curve) * 2.0) as i32;
            fill(
                w,
                (cx + dx, cloud_top, cx + dx + 1, cloud_top + 2),
                TILE_CLOUD,
            );
            max_y = max_y.max(cloud_top + 2);
            if dx.abs() <= rx / 2 && (dx - rain_phase).rem_euclid(3) == 0 {
                w.set_tile(IVec2::new(cx + dx, cloud_top + 2), TILE_RAIN_CLOUD);
                max_y = max_y.max(cloud_top + 3);
            }
        }
    }

    let floor_y = cy - 1;
    let top = floor_y - house_h + 1;
    let left = cx - house_w / 2;
    let right = left + house_w;
    outline(w, (left, top, right, floor_y + 1), 1, TILE_SUNPLATE);
    carve(w, (left + 1, top + 1, right - 1, floor_y), WID_SKYWARE);
    fill(
        w,
        (left + 2, floor_y - 2, right - 2, floor_y - 1),
        TILE_PLATFORM,
    );
    w.set_tile(IVec2::new(left + 1, top + 1), TILE_TORCH);
    w.set_tile(IVec2::new(right - 1, floor_y - 1), TILE_DOOR);
    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        left + 2,
        floor_y - 1,
        STYLE_SKYWARE,
        skyware_loot(rng),
    );
    let min_x = (cx - rx).min(left);
    let max_x = (cx + rx + 1).max(right);
    done(w, Kind::FloatingIsland, (min_x, top, max_x, max_y), chests)
}

/// Build a pillared dungeon entrance at `surface`, descending toward `side`.
pub fn place_dungeon_entrance(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    surface: IVec2,
    side: i8,
    brick: TileId,
    wall_id: WallId,
) -> StructurePlacement {
    let dir = if side < 0 { -1 } else { 1 };
    let corridor_len = rng.range_i32(24, 31);
    let room_w = rng.range_i32(13, 17);
    let (sx, sy) = (surface.x, surface.y);
    let roof_y = sy - 10;

    fill(w, (sx - 6, roof_y + 1, sx - 4, sy + 1), brick);
    fill(w, (sx + 4, roof_y + 1, sx + 6, sy + 1), brick);
    fill(w, (sx - 7, roof_y - 1, sx + 7, roof_y + 1), brick);
    carve(w, (sx - 4, roof_y + 1, sx + 4, sy + 1), wall_id);

    let end_x = sx + dir * (corridor_len - 1);
    let end_floor = sy + (corridor_len - 1) / 2;
    let room_cx = end_x + dir * (room_w / 2 + 1);
    let room_left = room_cx - room_w / 2;
    let room_right = room_left + room_w;
    let room_top = end_floor - 8;
    carve(w, (room_left, room_top, room_right, end_floor + 1), wall_id);
    outline(
        w,
        (room_left, room_top, room_right, end_floor + 1),
        1,
        brick,
    );

    for step in 0..corridor_len {
        let x = sx + dir * step;
        let floor_y = sy + step / 2;
        fill(w, (x, floor_y - 6, x + 1, floor_y - 5), brick);
        fill(w, (x, floor_y, x + 1, floor_y + 2), brick);
        carve(w, (x, floor_y - 5, x + 1, floor_y), wall_id);
    }
    let door_x = if dir > 0 { room_left } else { room_right - 1 };
    carve(w, (door_x, end_floor - 5, door_x + 1, end_floor), wall_id);
    w.set_tile(IVec2::new(room_cx - 2, end_floor - 2), TILE_TORCH);

    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        room_cx,
        end_floor - 1,
        STYLE_DUNGEON,
        dungeon_loot(rng),
    );
    let min_x = (sx - 7).min(sx.min(end_x)).min(room_left);
    let max_x = (sx + 7).max(sx.max(end_x) + 1).max(room_right);
    done(
        w,
        Kind::DungeonEntrance,
        (min_x, roof_y - 1, max_x, (sy + 1).max(end_floor + 2)),
        chests,
    )
}

/// Build a Lihzahrd brick jungle temple around `center`.
pub fn place_jungle_temple(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    center: IVec2,
) -> StructurePlacement {
    let height = rng.range_i32(19, 23);
    let top_half = rng.range_i32(14, 18);
    let base_half = rng.range_i32(21, 26);
    let (cx, cy) = (center.x, center.y);
    let bottom_y = cy + height / 2;
    let top_y = bottom_y - height + 1;

    for y in top_y..=bottom_y {
        let t = (bottom_y - y) as f32 / (height - 1) as f32;
        let hw = (base_half as f32 + (top_half - base_half) as f32 * t + 0.5) as i32;
        let inner_hw = hw - 2;
        for dx in -hw..=hw {
            let pos = IVec2::new(cx + dx, y);
            let interior = (top_y + 2..=bottom_y - 2).contains(&y) && dx.abs() <= inner_hw;
            if interior {
                w.set_tile_opt(pos, None);
                w.clear_liquid(pos);
                w.set_wall(pos, Some(WID_LIHZAHRD));
            } else {
                w.set_tile(pos, TILE_LIHZAHRD_BRICK);
            }
        }
    }

    let floor = bottom_y - 2;
    let (ch_l, ch_r, ch_t) = (cx - 7, cx + 8, floor - 9);
    carve(w, (ch_l, ch_t, ch_r, floor + 1), WID_LIHZAHRD);
    outline(w, (ch_l, ch_t, ch_r, floor + 1), 2, TILE_LIHZAHRD_BRICK);
    let corr_l = cx - base_half - 12;
    for x in corr_l..(cx - 5) {
        fill(w, (x, floor - 5, x + 1, floor - 4), TILE_LIHZAHRD_BRICK);
        fill(w, (x, floor, x + 1, floor + 1), TILE_LIHZAHRD_BRICK);
        carve(w, (x, floor - 4, x + 1, floor), WID_LIHZAHRD);
    }
    w.set_tile(IVec2::new(cx, floor - 2), TILE_LIHZAHRD_ALTAR);
    w.set_tile(IVec2::new(cx - 4, floor - 6), TILE_TORCH);
    w.set_tile(IVec2::new(cx + 4, floor - 6), TILE_TORCH);
    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        cx + 3,
        floor - 2,
        STYLE_LIHZAHRD,
        temple_loot(rng),
    );
    done(
        w,
        Kind::JungleTemple,
        (
            (cx - base_half).min(corr_l),
            top_y,
            cx + base_half + 1,
            bottom_y + 1,
        ),
        chests,
    )
}

/// Build an oval stone Aether cavern with a wide Shimmer pool around `center`.
pub fn place_aether_shimmer(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    center: IVec2,
) -> StructurePlacement {
    let rx = rng.range_i32(18, 24);
    let ry = rng.range_i32(11, 15);
    let pool_bias = rng.range_i32(-1, 2);
    let phase = rng.range_i32(0, 7);
    let (outer_rx, outer_ry) = (rx + 2, ry + 2);
    let (cx, cy) = (center.x, center.y);
    let o_rx = i64::from(outer_rx) * i64::from(outer_rx);
    let o_ry = i64::from(outer_ry) * i64::from(outer_ry);
    let i_rx = i64::from(rx) * i64::from(rx);
    let i_ry = i64::from(ry) * i64::from(ry);
    let (o_lim, i_lim) = (o_rx * o_ry, i_rx * i_ry);
    let pool_top = cy + ry / 4 + pool_bias;

    for dy in -outer_ry..=outer_ry {
        let d2y = i64::from(dy) * i64::from(dy);
        for dx in -outer_rx..=outer_rx {
            let d2x = i64::from(dx) * i64::from(dx);
            if d2x * o_ry + d2y * o_rx > o_lim {
                continue;
            }
            let (x, y) = (cx + dx, cy + dy);
            let pos = IVec2::new(x, y);
            if d2x * i_ry + d2y * i_rx <= i_lim {
                w.set_tile_opt(pos, None);
                w.set_wall(pos, Some(WID_STONE));
                if y >= pool_top {
                    w.set_liquid(pos, LiquidKind::Shimmer, 255);
                } else {
                    w.clear_liquid(pos);
                }
            } else {
                let starry = (x + y * 3 - phase).rem_euclid(7) == 0;
                w.set_tile(pos, if starry { TILE_SUNPLATE } else { TILE_STONE });
                w.clear_liquid(pos);
                w.set_wall(pos, Some(WID_STONE));
            }
        }
    }
    done(
        w,
        Kind::AetherShimmer,
        (
            cx - outer_rx,
            cy - outer_ry,
            cx + outer_rx + 1,
            cy + outer_ry + 1,
        ),
        Vec::new(),
    )
}

/// Build a multi-story Obsidian Brick ruin rising from `base`.
pub fn place_underworld_ruin(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    base: IVec2,
) -> StructurePlacement {
    let width = rng.range_i32(11, 15);
    let stories = rng.range_i32(3, 5);
    let (cx, base_y) = (base.x, base.y);
    let (left, right) = (cx - width / 2, cx - width / 2 + width);
    let top_y = base_y - stories * 6;

    carve(w, (left, top_y, right, base_y + 1), WID_OBSIDIAN_BRICK);
    outline(w, (left, top_y, right, base_y + 1), 1, TILE_OBSIDIAN_BRICK);
    for k in 1..stories {
        let row = base_y - k * 6;
        fill(w, (left + 1, row, right - 3, row + 1), TILE_OBSIDIAN_BRICK);
        fill(w, (right - 3, row, right - 1, row + 1), TILE_PLATFORM);
    }
    let mut bx = left + rng.range_i32(0, 3);
    while bx + 2 <= right {
        fill(w, (bx, top_y - 1, bx + 2, top_y), TILE_OBSIDIAN_BRICK);
        bx += 3;
    }
    for k in 0..stories {
        let row = base_y - k * 6;
        w.set_tile(IVec2::new(left + 1, row - 2), TILE_TORCH);
    }
    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        cx,
        base_y - 1,
        STYLE_SHADOW,
        shadow_loot(rng),
    );
    done(
        w,
        Kind::UnderworldRuin,
        (left, top_y - 1, right, base_y + 1),
        chests,
    )
}

/// Build a sandstone desert pyramid with an underground burial chamber.
pub fn place_desert_pyramid(
    w: &mut WorldTiles,
    rng: &mut WorldRng,
    center: IVec2,
    sandstone: TileId,
    wall_id: WallId,
) -> StructurePlacement {
    let base_half = rng.range_i32(13, 18);
    let height = rng.range_i32(11, 15);
    let (cx, base_y) = (center.x, center.y);
    let top_y = base_y - height + 1;

    for y in top_y..=base_y {
        let t = (base_y - y) as f32 / (height - 1) as f32;
        let hw = ((1.0 - t) * base_half as f32 + 0.5) as i32;
        let inner_hw = hw - 2;
        for dx in -hw..=hw {
            let pos = IVec2::new(cx + dx, y);
            let interior = (top_y + 2..=base_y - 2).contains(&y) && dx.abs() <= inner_hw;
            if interior {
                w.set_tile_opt(pos, None);
                w.clear_liquid(pos);
                w.set_wall(pos, Some(wall_id));
            } else {
                w.set_tile(pos, sandstone);
            }
        }
    }

    let (ch_t, ch_l, ch_r) = (base_y + 3, cx - 5, cx + 6);
    let floor = ch_t + 6;
    carve(w, (ch_l, ch_t, ch_r, floor + 1), wall_id);
    outline(w, (ch_l, ch_t, ch_r, floor + 1), 1, sandstone);
    carve(w, (cx - 1, base_y - 2, cx + 1, ch_t + 2), wall_id);
    let mut plat_y = base_y - 1;
    while plat_y < ch_t + 1 {
        fill(w, (cx - 1, plat_y, cx + 1, plat_y + 1), TILE_PLATFORM);
        plat_y += 2;
    }
    w.set_tile(IVec2::new(cx - 2, ch_t + 2), TILE_TORCH);
    let mut chests = Vec::new();
    chest(
        w,
        &mut chests,
        cx + 2,
        floor - 1,
        STYLE_DESERT,
        desert_loot(rng),
    );
    done(
        w,
        Kind::DesertPyramid,
        (
            (cx - base_half).min(ch_l),
            top_y,
            (cx + base_half + 1).max(ch_r),
            floor + 1,
        ),
        chests,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_tile(w: &WorldTiles, t: TileId) -> usize {
        w.cells().iter().filter(|c| c.active == Some(t)).count()
    }

    fn count_wall(w: &WorldTiles, t: WallId) -> usize {
        w.cells().iter().filter(|c| c.wall == Some(t)).count()
    }

    fn count_liquid(w: &WorldTiles, k: LiquidKind) -> usize {
        w.cells()
            .iter()
            .filter(|c| c.liquid_kind == k && c.liquid_amount > 0)
            .count()
    }

    fn assert_in_bounds(w: &WorldTiles, p: &StructurePlacement) {
        for &pos in w.dirty_positions() {
            assert!(w.in_bounds(pos));
        }
        let wb = w.bounds();
        assert!(p.bounds.x >= 0 && p.bounds.y >= 0);
        assert!(p.bounds.right() <= wb.right() && p.bounds.bottom() <= wb.bottom());
        assert!(!p.bounds.is_empty());
        for c in &p.chests {
            assert!(w.in_bounds(c.pos) && p.bounds.contains(c.pos));
            assert_eq!(w.get(c.pos).unwrap().active, Some(TILE_CHEST));
            assert!(!c.loot.is_empty() && c.loot.iter().all(|e| e.count > 0));
        }
    }

    fn assert_chest<'a>(w: &WorldTiles, p: &'a StructurePlacement, style: u8) -> &'a PlacedChest {
        assert_eq!(p.chests.len(), 1);
        let c = &p.chests[0];
        assert_eq!(c.biome_style, style);
        assert_eq!(w.get(c.pos).unwrap().active, Some(TILE_CHEST));
        assert!(!c.loot.is_empty());
        c
    }

    #[test]
    fn underground_cabin_builds_room_walls_and_loot_chest() {
        let mut w = WorldTiles::new(80, 60);
        let (wood, wall_id) = (tile(30), wall(4));
        let p = place_underground_cabin(
            &mut w,
            &mut WorldRng::new(0xCAB1),
            IVec2::new(40, 30),
            wood,
            wall_id,
        );
        assert_eq!(p.kind, Kind::UndergroundCabin);
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, wood) > 20 && count_wall(&w, wall_id) > 30);
        assert!(count_tile(&w, TILE_PLATFORM) >= 2 && count_tile(&w, TILE_DOOR) == 3);
        assert_eq!(count_tile(&w, TILE_TORCH), 1);
        let c = assert_chest(&w, &p, STYLE_WOOD);
        assert!(c.loot.iter().any(|e| e.item_id == ITEM_TORCH));
    }

    #[test]
    fn living_tree_builds_canopy_trunk_shaft_and_root_chest() {
        let mut w = WorldTiles::new(100, 110);
        let p = place_living_tree(&mut w, &mut WorldRng::new(0x7EE), IVec2::new(50, 60));
        assert_eq!(p.kind, Kind::LivingTree);
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, TILE_LIVING_WOOD) > 100);
        assert!(count_tile(&w, TILE_LEAF) > 50 && count_tile(&w, TILE_PLATFORM) >= 3);
        assert!(count_wall(&w, WID_LIVING_WOOD) > 20);
        let c = assert_chest(&w, &p, STYLE_LIVING_TREE);
        assert_eq!(w.get(c.pos).unwrap().wall, Some(WID_LIVING_WOOD));
    }

    #[test]
    fn floating_island_builds_clouds_house_and_skyware_chest() {
        let mut w = WorldTiles::new(100, 80);
        let p = place_floating_island(&mut w, &mut WorldRng::new(0x51A1), IVec2::new(50, 35));
        assert_eq!(p.kind, Kind::FloatingIsland);
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, TILE_CLOUD) > 20 && count_tile(&w, TILE_RAIN_CLOUD) > 0);
        assert!(count_tile(&w, TILE_DIRT) > 20 && count_tile(&w, TILE_GRASS) > 10);
        assert!(count_tile(&w, TILE_SUNPLATE) > 15 && count_tile(&w, TILE_PLATFORM) >= 2);
        assert!(count_wall(&w, WID_SKYWARE) > 10);
        let c = assert_chest(&w, &p, STYLE_SKYWARE);
        assert!(c.loot.iter().any(|e| e.item_id == ITEM_TORCH));
    }

    #[test]
    fn dungeon_entrance_builds_pillars_stairs_and_dungeon_chest() {
        for side in [-1_i8, 1] {
            let mut w = WorldTiles::new(120, 100);
            let (brick, wall_id, surface) = (tile(41), wall(7), IVec2::new(60, 35));
            let p = place_dungeon_entrance(
                &mut w,
                &mut WorldRng::new(0xD0D0),
                surface,
                side,
                brick,
                wall_id,
            );
            assert_eq!(p.kind, Kind::DungeonEntrance);
            assert_in_bounds(&w, &p);
            assert!(count_tile(&w, brick) > 100 && count_wall(&w, wall_id) > 100);
            assert!(p.bounds.y < surface.y);
            let above = (0..surface.y)
                .flat_map(|y| (0..w.width() as i32).map(move |x| (x, y)))
                .filter(|&(x, y)| w.get(IVec2::new(x, y)).unwrap().active == Some(brick))
                .count();
            assert!(above > 10);
            let c = assert_chest(&w, &p, STYLE_DUNGEON);
            assert!(c.pos.y > surface.y + 5);
        }
    }

    #[test]
    fn jungle_temple_builds_enclosure_corridor_and_altar() {
        let mut w = WorldTiles::new(120, 100);
        let p = place_jungle_temple(&mut w, &mut WorldRng::new(0x71E), IVec2::new(60, 50));
        assert_eq!(p.kind, Kind::JungleTemple);
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, TILE_LIHZAHRD_BRICK) > 200);
        assert_eq!(count_tile(&w, TILE_LIHZAHRD_ALTAR), 1);
        assert!(count_wall(&w, WID_LIHZAHRD) > 150 && p.bounds.x < 40);
        assert_chest(&w, &p, STYLE_LIHZAHRD);
    }

    #[test]
    fn aether_shimmer_builds_oval_frame_and_wide_pool() {
        let mut w = WorldTiles::new(120, 100);
        let p = place_aether_shimmer(&mut w, &mut WorldRng::new(0xA37E), IVec2::new(60, 50));
        assert_eq!(p.kind, Kind::AetherShimmer);
        assert!(p.chests.is_empty());
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, TILE_STONE) > 100 && count_tile(&w, TILE_SUNPLATE) > 20);
        assert!(count_liquid(&w, LiquidKind::Shimmer) > 200);
        for cell in w.cells() {
            if cell.liquid_kind != LiquidKind::None {
                assert_eq!(cell.liquid_kind, LiquidKind::Shimmer);
                assert_eq!(cell.liquid_amount, 255);
            }
        }
    }

    #[test]
    fn underworld_ruin_builds_tower_platforms_and_shadow_chest() {
        let mut w = WorldTiles::new(100, 100);
        let p = place_underworld_ruin(&mut w, &mut WorldRng::new(0x0B51), IVec2::new(50, 85));
        assert_eq!(p.kind, Kind::UnderworldRuin);
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, TILE_OBSIDIAN_BRICK) > 60);
        assert!(count_tile(&w, TILE_PLATFORM) >= 4 && count_tile(&w, TILE_TORCH) >= 3);
        assert!(count_wall(&w, WID_OBSIDIAN_BRICK) > 100);
        let c = assert_chest(&w, &p, STYLE_SHADOW);
        assert!(c.loot.iter().any(|e| e.item_id == ITEM_HELLSTONE_BAR));
    }

    #[test]
    fn desert_pyramid_builds_shell_chamber_and_chest() {
        let mut w = WorldTiles::new(100, 80);
        let (sand, wall_id) = (tile(151), wall(1));
        let p = place_desert_pyramid(
            &mut w,
            &mut WorldRng::new(0xDE5E),
            IVec2::new(50, 40),
            sand,
            wall_id,
        );
        assert_eq!(p.kind, Kind::DesertPyramid);
        assert_in_bounds(&w, &p);
        assert!(count_tile(&w, sand) > 80 && count_wall(&w, wall_id) > 50);
        assert!(count_tile(&w, TILE_PLATFORM) >= 2);
        assert_chest(&w, &p, STYLE_DESERT);
    }

    fn run_twice<F>(width: usize, height: usize, build: F)
    where
        F: Fn(&mut WorldTiles, &mut WorldRng) -> StructurePlacement,
    {
        let (mut a, mut b) = (
            WorldTiles::new(width, height),
            WorldTiles::new(width, height),
        );
        let pa = build(&mut a, &mut WorldRng::new(0xD37E_2211));
        let pb = build(&mut b, &mut WorldRng::new(0xD37E_2211));
        assert_eq!(a.cells(), b.cells());
        assert_eq!(pa, pb);
        assert_in_bounds(&a, &pa);
    }

    #[test]
    fn all_structures_are_deterministic_for_fixed_seed() {
        run_twice(80, 60, |w, r| {
            place_underground_cabin(w, r, IVec2::new(40, 30), tile(30), wall(4))
        });
        run_twice(100, 110, |w, r| place_living_tree(w, r, IVec2::new(50, 60)));
        run_twice(100, 80, |w, r| {
            place_floating_island(w, r, IVec2::new(50, 35))
        });
        run_twice(120, 100, |w, r| {
            place_dungeon_entrance(w, r, IVec2::new(60, 35), 1, tile(41), wall(7))
        });
        run_twice(120, 100, |w, r| {
            place_jungle_temple(w, r, IVec2::new(60, 50))
        });
        run_twice(120, 100, |w, r| {
            place_aether_shimmer(w, r, IVec2::new(60, 50))
        });
        run_twice(100, 100, |w, r| {
            place_underworld_ruin(w, r, IVec2::new(50, 85))
        });
        run_twice(100, 80, |w, r| {
            place_desert_pyramid(w, r, IVec2::new(50, 40), tile(151), wall(1))
        });
    }
}
