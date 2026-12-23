//! NPC aiStyle dispatch, including boss-specific state machines.
//!
//! Positions are top-left hitbox corners in pixels. Every step visits pool
//! slots in ascending index order without any random source.

use alloc::vec::Vec;
use tr_core::{IVec2, NpcId, Vec2};

use crate::tiles::{TILE_SIZE_F32, WorldTiles};

/// Maximum number of simultaneous NPCs, matching the vanilla pool.
pub const MAX_NPCS: usize = 200;

const GRAVITY: f32 = 0.3;
const MAX_FALL_SPEED: f32 = 10.0;
const SLIME_HOP_PERIOD: f32 = 45.0;
const SLIME_HOP_VX: f32 = 2.2;
const SLIME_HOP_VY: f32 = -5.5;
const KING_SLIME_HOP_PERIOD: f32 = 90.0;
const KING_SLIME_HOP_VX: f32 = 3.4;
const KING_SLIME_HOP_VY: f32 = -7.2;
const DEMON_EYE_SPEED: f32 = 2.4;
const DEMON_EYE_FLEE_SPEED: f32 = 2.6;
const FIGHTER_SPEED: f32 = 1.4;
const FIGHTER_JUMP_SPEED: f32 = 5.2;
const TOWN_WALK_SPEED: f32 = 0.6;
const TOWN_WANDER_RADIUS: f32 = 48.0;
const TOWN_WANDER_TICKS: f32 = 120.0;
/// EoC phase tuple: `(hover speed, dash speed, hover ticks, dash ticks)`.
const EOC_PHASE_1: (f32, f32, f32, f32) = (1.8, 6.0, 60.0, 25.0);
const EOC_PHASE_2: (f32, f32, f32, f32) = (2.6, 9.0, 35.0, 30.0);

/// Vanilla-style NPC behavior selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum NpcAiStyle {
    Slime = 1,
    DemonEye = 2,
    Fighter = 3,
    EyeOfCthulhu = 4,
    Flying = 5,
    Worm = 6,
    TownNpc = 7,
    Caster = 8,
    SkeletronHead = 11,
    Bat = 14,
    KingSlime = 15,
    WallOfFlesh = 27,
    QueenBee = 43,
    Custom(u16),
}

/// Static spawn definition for one NPC type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NpcTemplate {
    pub id: NpcId,
    pub name: &'static str,
    pub ai_style: NpcAiStyle,
    pub width: f32,
    pub height: f32,
    pub life: i32,
    pub damage: i32,
    pub defense: i32,
    pub friendly: bool,
    pub boss: bool,
    pub no_gravity: bool,
    pub no_tile_collide: bool,
}

fn make_template(
    raw_id: u16,
    name: &'static str,
    ai_style: NpcAiStyle,
    size: (f32, f32),
    life: i32,
    damage: i32,
    defense: i32,
) -> NpcTemplate {
    let aerial = matches!(
        ai_style,
        NpcAiStyle::EyeOfCthulhu
            | NpcAiStyle::SkeletronHead
            | NpcAiStyle::WallOfFlesh
            | NpcAiStyle::QueenBee
    );
    NpcTemplate {
        id: NpcId::new(raw_id).unwrap_or(NpcId::MIN),
        name,
        ai_style,
        width: size.0,
        height: size.1,
        life,
        damage,
        defense,
        friendly: matches!(raw_id, 17 | 22),
        boss: matches!(raw_id, 4 | 35 | 50 | 113 | 222),
        no_gravity: aerial,
        no_tile_collide: aerial,
    }
}

/// Return the vanilla template for `id`, or a generic custom template for an
/// unknown ID.
pub fn vanilla_template(id: NpcId) -> NpcTemplate {
    match id.get() {
        1 => make_template(1, "Blue Slime", NpcAiStyle::Slime, (32.0, 24.0), 25, 7, 0),
        2 => make_template(
            2,
            "Demon Eye",
            NpcAiStyle::DemonEye,
            (32.0, 32.0),
            60,
            18,
            0,
        ),
        3 => make_template(3, "Zombie", NpcAiStyle::Fighter, (28.0, 44.0), 45, 14, 2),
        4 => make_template(
            4,
            "Eye of Cthulhu",
            NpcAiStyle::EyeOfCthulhu,
            (100.0, 100.0),
            2800,
            15,
            12,
        ),
        17 => make_template(
            17,
            "Merchant",
            NpcAiStyle::TownNpc,
            (20.0, 42.0),
            250,
            12,
            25,
        ),
        22 => make_template(22, "Guide", NpcAiStyle::TownNpc, (20.0, 42.0), 250, 10, 15),
        35 => make_template(
            35,
            "Skeletron",
            NpcAiStyle::SkeletronHead,
            (122.0, 122.0),
            4400,
            70,
            14,
        ),
        50 => make_template(
            50,
            "King Slime",
            NpcAiStyle::KingSlime,
            (98.0, 92.0),
            2000,
            40,
            10,
        ),
        113 => make_template(
            113,
            "Wall of Flesh",
            NpcAiStyle::WallOfFlesh,
            (100.0, 100.0),
            8000,
            50,
            12,
        ),
        222 => make_template(
            222,
            "Queen Bee",
            NpcAiStyle::QueenBee,
            (92.0, 80.0),
            3400,
            30,
            8,
        ),
        raw => make_template(
            raw,
            "Unknown",
            NpcAiStyle::Custom(raw),
            (32.0, 32.0),
            100,
            10,
            0,
        ),
    }
}

/// One NPC instance stored in an [`NpcPool`] slot.
///
/// `local_ai[0..2]` holds the spawn anchor. `ai` is per-style scratch state:
/// Slime/KingSlime `ai[0]` hop timer; EyeOfCthulhu `ai[0]` phase (`1` or `2`),
/// `ai[1]` timer, `ai[2]` state (`0` hover, `1` dash); TownNpc `ai[0]` timer,
/// `ai[1]` direction; QueenBee `ai[0]` timer, `ai[1]` dash flag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Npc {
    pub active: bool,
    pub slot: usize,
    pub npc_id: NpcId,
    pub ai_style: NpcAiStyle,
    pub position: Vec2,
    pub velocity: Vec2,
    pub width: f32,
    pub height: f32,
    pub life: i32,
    pub max_life: i32,
    pub damage: i32,
    pub defense: i32,
    pub direction: i8,
    pub ai: [f32; 4],
    pub local_ai: [f32; 4],
    pub target_player: Option<usize>,
    pub on_ground: bool,
    pub no_gravity: bool,
    pub no_tile_collide: bool,
    pub friendly: bool,
    pub boss: bool,
}

impl Default for Npc {
    fn default() -> Self {
        Self {
            active: false,
            slot: 0,
            npc_id: NpcId::MIN,
            ai_style: NpcAiStyle::Custom(0),
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            width: 0.0,
            height: 0.0,
            life: 0,
            max_life: 0,
            damage: 0,
            defense: 0,
            direction: 1,
            ai: [0.0; 4],
            local_ai: [0.0; 4],
            target_player: None,
            on_ground: false,
            no_gravity: false,
            no_tile_collide: false,
            friendly: false,
            boss: false,
        }
    }
}

impl Npc {
    /// Construct an active NPC from a template at `position`.
    pub fn new(template: NpcTemplate, position: Vec2) -> Self {
        let mut npc = Self {
            active: true,
            npc_id: template.id,
            ai_style: template.ai_style,
            position,
            width: template.width,
            height: template.height,
            life: template.life,
            max_life: template.life,
            damage: template.damage,
            defense: template.defense,
            local_ai: [position.x, position.y, 0.0, 0.0],
            no_gravity: template.no_gravity,
            no_tile_collide: template.no_tile_collide,
            friendly: template.friendly,
            boss: template.boss,
            ..Self::default()
        };
        match npc.ai_style {
            NpcAiStyle::Slime => npc.ai[0] = 20.0,
            NpcAiStyle::KingSlime => npc.ai[0] = KING_SLIME_HOP_PERIOD,
            NpcAiStyle::EyeOfCthulhu => {
                npc.ai[0] = 1.0;
                npc.ai[1] = EOC_PHASE_1.2;
            }
            NpcAiStyle::TownNpc => {
                npc.ai[0] = TOWN_WANDER_TICKS;
                npc.ai[1] = 1.0;
            }
            NpcAiStyle::QueenBee => npc.ai[0] = 60.0,
            _ => {}
        }
        npc
    }

    /// Center of the hitbox in pixels.
    pub fn center(&self) -> Vec2 {
        Vec2::new(
            self.position.x + self.width * 0.5,
            self.position.y + self.height * 0.5,
        )
    }
}

/// Player target supplied to [`NpcPool::step_all`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetInfo {
    pub player_index: usize,
    pub center: Vec2,
    pub alive: bool,
}

/// Fixed-capacity pool of deterministic NPCs.
#[derive(Clone, Debug)]
pub struct NpcPool {
    /// All slots, always exactly [`MAX_NPCS`] entries long.
    pub slots: Vec<Npc>,
}

impl Default for NpcPool {
    fn default() -> Self {
        Self::new()
    }
}

impl NpcPool {
    /// Allocate an empty pool with [`MAX_NPCS`] inactive slots.
    pub fn new() -> Self {
        let mut slots = Vec::with_capacity(MAX_NPCS);
        for slot in 0..MAX_NPCS {
            slots.push(Npc {
                slot,
                ..Npc::default()
            });
        }
        Self { slots }
    }

    /// Insert an NPC into the first inactive slot, returning its index.
    pub fn spawn(&mut self, mut npc: Npc) -> Option<usize> {
        let slot = self.slots.iter().position(|entry| !entry.active)?;
        npc.active = true;
        npc.slot = slot;
        self.slots[slot] = npc;
        Some(slot)
    }

    /// Deactivate the NPC in `slot`. Returns whether it was active.
    pub fn despawn(&mut self, slot: usize) -> bool {
        match self.slots.get_mut(slot) {
            Some(npc) if npc.active => {
                npc.active = false;
                npc.velocity = Vec2::ZERO;
                true
            }
            _ => false,
        }
    }

    /// Borrow a slot, active or not.
    pub fn get(&self, slot: usize) -> Option<&Npc> {
        self.slots.get(slot)
    }

    /// Mutably borrow a slot, active or not.
    pub fn get_mut(&mut self, slot: usize) -> Option<&mut Npc> {
        self.slots.get_mut(slot)
    }

    /// Number of currently active NPCs.
    pub fn active_count(&self) -> usize {
        self.slots.iter().filter(|npc| npc.active).count()
    }

    /// Apply raw damage to an active NPC. Defense and variance are resolved by
    /// the caller. Returns whether damage was applied; zero life despawns.
    pub fn apply_damage(&mut self, slot: usize, damage: i32) -> bool {
        let Some(npc) = self.slots.get_mut(slot) else {
            return false;
        };
        if !npc.active || damage <= 0 {
            return false;
        }
        npc.life = (npc.life - damage).max(0);
        if npc.life == 0 {
            npc.active = false;
            npc.velocity = Vec2::ZERO;
        }
        true
    }

    /// Advance every active NPC by one deterministic tick.
    pub fn step_all(&mut self, world: &WorldTiles, targets: &[TargetInfo], is_day: bool) {
        for npc in &mut self.slots {
            if npc.active {
                step_npc(npc, world, targets, is_day);
            }
        }
    }
}

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn overlaps_solid(world: &WorldTiles, position: Vec2, width: f32, height: f32) -> bool {
    if width <= 0.0 || height <= 0.0 {
        return false;
    }
    let min_x = floor_to_i32(position.x / TILE_SIZE_F32);
    let min_y = floor_to_i32(position.y / TILE_SIZE_F32);
    let max_x = floor_to_i32((position.x + width - 0.01) / TILE_SIZE_F32);
    let max_y = floor_to_i32((position.y + height - 0.01) / TILE_SIZE_F32);
    for ty in min_y..=max_y {
        for tx in min_x..=max_x {
            let solid = world
                .get(IVec2::new(tx, ty))
                .is_some_and(|cell| cell.active.is_some() && !cell.actuated);
            if solid {
                return true;
            }
        }
    }
    false
}

fn move_npc(world: &WorldTiles, npc: &mut Npc) {
    if npc.no_tile_collide {
        npc.position.x += npc.velocity.x;
        npc.position.y += npc.velocity.y;
        npc.on_ground = false;
        return;
    }
    if npc.velocity.x != 0.0 {
        let next = Vec2::new(npc.position.x + npc.velocity.x, npc.position.y);
        if overlaps_solid(world, next, npc.width, npc.height) {
            npc.velocity.x = 0.0;
        } else {
            npc.position = next;
        }
    }
    npc.on_ground = false;
    let next = Vec2::new(npc.position.x, npc.position.y + npc.velocity.y);
    if overlaps_solid(world, next, npc.width, npc.height) {
        if npc.velocity.y > 0.0 {
            npc.on_ground = true;
        }
        npc.velocity.y = 0.0;
    } else {
        npc.position = next;
    }
    if !npc.on_ground {
        let probe = Vec2::new(npc.position.x, npc.position.y + 1.0);
        if overlaps_solid(world, probe, npc.width, npc.height) {
            npc.on_ground = true;
        }
    }
}

fn sign_axis(value: f32) -> f32 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn normalized(direction: Vec2) -> Vec2 {
    let scale = direction.x.abs().max(direction.y.abs());
    if scale > f32::EPSILON {
        Vec2::new(direction.x / scale, direction.y / scale)
    } else {
        Vec2::ZERO
    }
}

fn acquire_target(npc: &mut Npc, targets: &[TargetInfo]) -> Option<TargetInfo> {
    if let Some(index) = npc.target_player
        && let Some(&target) = targets
            .iter()
            .find(|target| target.player_index == index && target.alive)
    {
        return Some(target);
    }
    let center = npc.center();
    let mut best: Option<(f32, TargetInfo)> = None;
    for &target in targets.iter().filter(|target| target.alive) {
        let dx = target.center.x - center.x;
        let dy = target.center.y - center.y;
        let distance = dx * dx + dy * dy;
        if best.is_none_or(|(nearest, _)| distance < nearest) {
            best = Some((distance, target));
        }
    }
    let target = best.map(|(_, target)| target);
    npc.target_player = target.map(|target| target.player_index);
    target
}

fn direction_to(npc: &Npc, target: TargetInfo) -> Vec2 {
    normalized(target.center - npc.center())
}

fn steer_toward(npc: &mut Npc, direction: Vec2, speed: f32, blend: f32) {
    let desired = direction * speed;
    npc.velocity.x += (desired.x - npc.velocity.x) * blend;
    npc.velocity.y += (desired.y - npc.velocity.y) * blend;
}

fn step_hopper(npc: &mut Npc, target: Option<TargetInfo>, period: f32, vx: f32, vy: f32) {
    if !npc.on_ground {
        return;
    }
    npc.velocity.x *= 0.8;
    npc.ai[0] -= 1.0;
    if npc.ai[0] > 0.0 {
        return;
    }
    let dir = match target {
        Some(target) => {
            let dx = target.center.x - npc.center().x;
            if dx.abs() > 1.0 {
                sign_axis(dx)
            } else {
                npc.direction as f32
            }
        }
        None => npc.direction as f32,
    };
    npc.velocity = Vec2::new(dir * vx, vy);
    npc.direction = if dir >= 0.0 { 1 } else { -1 };
    npc.on_ground = false;
    npc.ai[0] = period;
}

fn step_demon_eye(npc: &mut Npc, target: Option<TargetInfo>, is_day: bool) {
    if is_day {
        npc.velocity.x *= 0.9;
        npc.velocity.y += (-DEMON_EYE_FLEE_SPEED - npc.velocity.y) * 0.2;
    } else if let Some(target) = target {
        let dir = direction_to(npc, target);
        steer_toward(npc, dir, DEMON_EYE_SPEED, 0.12);
    } else {
        npc.velocity.x *= 0.95;
        npc.velocity.y *= 0.95;
    }
}

fn step_fighter(npc: &mut Npc, world: &WorldTiles, target: Option<TargetInfo>) {
    let dir = match target {
        Some(target) => {
            let dx = target.center.x - npc.center().x;
            if dx.abs() <= 1.0 {
                npc.direction
            } else if dx > 0.0 {
                1
            } else {
                -1
            }
        }
        None => npc.direction,
    };
    npc.direction = dir;
    npc.velocity.x = dir as f32 * FIGHTER_SPEED;
    if npc.on_ground && !npc.no_tile_collide {
        let probe = Vec2::new(
            npc.position.x + dir as f32 * (FIGHTER_SPEED + 1.0),
            npc.position.y,
        );
        if overlaps_solid(world, probe, npc.width, npc.height) {
            npc.velocity.y = -FIGHTER_JUMP_SPEED;
            npc.on_ground = false;
        }
    }
}

fn step_town_npc(npc: &mut Npc, is_day: bool) {
    if !is_day {
        npc.velocity.x = 0.0;
        return;
    }
    let dx = npc.center().x - npc.local_ai[0];
    npc.ai[0] -= 1.0;
    if npc.ai[0] <= 0.0 {
        npc.ai[1] = -npc.ai[1];
        npc.ai[0] = TOWN_WANDER_TICKS;
    }
    if dx > TOWN_WANDER_RADIUS {
        npc.ai[1] = -1.0;
    } else if dx < -TOWN_WANDER_RADIUS {
        npc.ai[1] = 1.0;
    }
    let dir = if npc.ai[1] >= 0.0 { 1.0 } else { -1.0 };
    npc.ai[1] = dir;
    npc.velocity.x = dir * TOWN_WALK_SPEED;
    npc.direction = if dir > 0.0 { 1 } else { -1 };
}

fn step_eye_of_cthulhu(npc: &mut Npc, target: Option<TargetInfo>, is_day: bool) {
    if npc.ai[0] < 1.0 {
        npc.ai[0] = 1.0;
    }
    if npc.ai[0] < 2.0 && npc.max_life > 0 && npc.life * 2 <= npc.max_life {
        npc.ai[0] = 2.0;
        npc.ai[1] = EOC_PHASE_2.2;
        npc.ai[2] = 0.0;
    }
    let phase_two = npc.ai[0] >= 2.0;
    if is_day {
        npc.velocity.x *= 0.9;
        let flee = if phase_two { -4.5 } else { -3.5 };
        npc.velocity.y += (flee - npc.velocity.y) * 0.2;
        return;
    }
    let (hover_speed, dash_speed, hover_ticks, dash_ticks) =
        if phase_two { EOC_PHASE_2 } else { EOC_PHASE_1 };
    let dir = match target {
        Some(target) => direction_to(npc, target),
        None => Vec2::new(npc.direction as f32, 0.0),
    };
    npc.ai[1] -= 1.0;
    if npc.ai[2] >= 1.0 {
        npc.velocity = dir * dash_speed;
        if npc.ai[1] <= 0.0 {
            npc.ai[2] = 0.0;
            npc.ai[1] = hover_ticks;
        }
    } else {
        steer_toward(npc, dir, hover_speed, 0.1);
        if npc.ai[1] <= 0.0 {
            npc.ai[2] = 1.0;
            npc.ai[1] = dash_ticks;
        }
    }
}

fn step_queen_bee(npc: &mut Npc, target: Option<TargetInfo>) {
    npc.ai[0] -= 1.0;
    if npc.ai[0] <= 0.0 {
        npc.ai[1] = if npc.ai[1] >= 0.5 { 0.0 } else { 1.0 };
        npc.ai[0] = if npc.ai[1] >= 0.5 { 35.0 } else { 70.0 };
    }
    let dir = match target {
        Some(target) => direction_to(npc, target),
        None => Vec2::new(npc.direction as f32, 0.0),
    };
    let speed = if npc.ai[1] >= 0.5 { 6.0 } else { 2.0 };
    steer_toward(npc, dir, speed, 0.15);
}

fn step_steering(npc: &mut Npc, target: Option<TargetInfo>, speed: f32, blend: f32) {
    match target {
        Some(target) => {
            let dir = direction_to(npc, target);
            steer_toward(npc, dir, speed, blend);
        }
        None => {
            npc.velocity.x *= 0.98;
            npc.velocity.y *= 0.98;
        }
    }
}

fn step_npc(npc: &mut Npc, world: &WorldTiles, targets: &[TargetInfo], is_day: bool) {
    let target = if npc.friendly {
        None
    } else {
        acquire_target(npc, targets)
    };
    match npc.ai_style {
        NpcAiStyle::Slime => step_hopper(npc, target, SLIME_HOP_PERIOD, SLIME_HOP_VX, SLIME_HOP_VY),
        NpcAiStyle::KingSlime => step_hopper(
            npc,
            target,
            KING_SLIME_HOP_PERIOD,
            KING_SLIME_HOP_VX,
            KING_SLIME_HOP_VY,
        ),
        NpcAiStyle::DemonEye => step_demon_eye(npc, target, is_day),
        NpcAiStyle::Fighter => step_fighter(npc, world, target),
        NpcAiStyle::EyeOfCthulhu => step_eye_of_cthulhu(npc, target, is_day),
        NpcAiStyle::TownNpc => step_town_npc(npc, is_day),
        NpcAiStyle::QueenBee => step_queen_bee(npc, target),
        NpcAiStyle::Flying => step_steering(npc, target, 2.4, 0.1),
        NpcAiStyle::Bat => step_steering(npc, target, 2.6, 0.12),
        NpcAiStyle::Caster => step_steering(npc, target, 1.4, 0.08),
        NpcAiStyle::Worm => step_steering(npc, target, 2.0, 0.08),
        NpcAiStyle::SkeletronHead => step_steering(npc, target, 3.0, 0.08),
        NpcAiStyle::WallOfFlesh => step_steering(npc, target, 1.8, 0.06),
        NpcAiStyle::Custom(_) => step_steering(npc, target, 2.0, 0.08),
    }
    if !npc.no_gravity {
        npc.velocity.y = (npc.velocity.y + GRAVITY).min(MAX_FALL_SPEED);
    }
    move_npc(world, npc);
    if npc.velocity.x > 0.01 {
        npc.direction = 1;
    } else if npc.velocity.x < -0.01 {
        npc.direction = -1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::TileId;

    fn flat_world(width: usize, height: usize, floor_row: i32) -> WorldTiles {
        let mut world = WorldTiles::new(width, height);
        let tile = TileId::new(1).expect("tile 1 is valid");
        for x in 0..width as i32 {
            world.set_tile(IVec2::new(x, floor_row), tile);
        }
        world
    }

    fn template(id: u16) -> NpcTemplate {
        vanilla_template(NpcId::new(id).expect("test NPC ID"))
    }

    fn spawn(pool: &mut NpcPool, id: u16, position: Vec2) -> usize {
        pool.spawn(Npc::new(template(id), position)).expect("slot")
    }

    fn target(x: f32, y: f32) -> TargetInfo {
        TargetInfo {
            player_index: 0,
            center: Vec2::new(x, y),
            alive: true,
        }
    }

    #[test]
    fn pool_spawns_and_despawns_across_200_slots() {
        let mut pool = NpcPool::new();
        assert_eq!(pool.slots.len(), MAX_NPCS);
        let slime = template(1);
        for i in 0..MAX_NPCS {
            let slot = pool
                .spawn(Npc::new(slime, Vec2::new(i as f32 * 32.0, 0.0)))
                .expect("free slot");
            assert_eq!(slot, i);
            assert_eq!(pool.get(slot).unwrap().slot, i);
        }
        assert_eq!(pool.active_count(), MAX_NPCS);
        assert_eq!(pool.spawn(Npc::new(slime, Vec2::ZERO)), None);
        assert!(pool.despawn(17));
        assert!(!pool.despawn(17));
        assert_eq!(pool.active_count(), MAX_NPCS - 1);
        assert_eq!(pool.spawn(Npc::new(slime, Vec2::ZERO)), Some(17));
        assert!(!pool.despawn(MAX_NPCS));
        assert!(pool.get(MAX_NPCS).is_none());
    }

    #[test]
    fn slime_jumps_repeatedly_with_hop_timer() {
        let world = flat_world(64, 32, 20);
        let slime = template(1);
        let rest_y = 20.0 * TILE_SIZE_F32 - slime.height;
        let mut pool = NpcPool::new();
        let slot = spawn(&mut pool, 1, Vec2::new(64.0, rest_y));
        let targets = [target(600.0, rest_y)];
        let mut jumps = 0;
        let mut rising = false;
        let mut min_y = f32::INFINITY;
        for _ in 0..240 {
            pool.step_all(&world, &targets, false);
            let npc = pool.get(slot).unwrap();
            min_y = min_y.min(npc.position.y);
            let now_rising = npc.velocity.y < -1.0;
            if now_rising && !rising {
                jumps += 1;
            }
            rising = now_rising;
        }
        assert!(min_y < rest_y - 1.0, "slime never left the ground");
        assert!(jumps >= 2, "expected repeated hops, saw {jumps}");
        let npc = pool.get(slot).unwrap();
        assert_eq!(npc.direction, 1);
        assert!(npc.position.x > 64.0);
    }

    #[test]
    fn demon_eye_flees_upward_during_day() {
        let world = WorldTiles::new(64, 64);
        let mut pool = NpcPool::new();
        let slot = spawn(&mut pool, 2, Vec2::new(200.0, 300.0));
        let targets = [target(400.0, 700.0)];
        for _ in 0..30 {
            pool.step_all(&world, &targets, true);
        }
        let npc = pool.get(slot).unwrap();
        assert!(npc.velocity.y < 0.0);
        assert!(npc.position.y < 300.0);
    }

    #[test]
    fn fighter_walks_and_jumps_when_blocked_by_wall() {
        let mut world = flat_world(64, 32, 20);
        let tile = TileId::new(1).unwrap();
        for y in 18..20 {
            world.set_tile(IVec2::new(8, y), tile);
        }
        let zombie = template(3);
        let rest_y = 20.0 * TILE_SIZE_F32 - zombie.height;
        let start_x = 64.0;
        let mut pool = NpcPool::new();
        let slot = spawn(&mut pool, 3, Vec2::new(start_x, rest_y));
        let targets = [target(30.0 * TILE_SIZE_F32, rest_y)];
        let mut jumped = false;
        for _ in 0..80 {
            pool.step_all(&world, &targets, false);
            jumped |= pool.get(slot).unwrap().velocity.y < -1.0;
        }
        assert!(jumped, "fighter should jump at the wall");
        assert!(pool.get(slot).unwrap().position.x > start_x + 1.0);
    }

    #[test]
    fn eye_of_cthulhu_transitions_to_phase_two_below_half_life() {
        let world = WorldTiles::new(64, 64);
        let max_life = template(4).life;
        let mut pool = NpcPool::new();
        let slot = spawn(&mut pool, 4, Vec2::new(100.0, 100.0));
        let targets = [target(500.0, 400.0)];
        pool.step_all(&world, &targets, false);
        assert!((pool.get(slot).unwrap().ai[0] - 1.0).abs() < 1e-6);
        assert!(pool.apply_damage(slot, max_life / 2 - 1));
        pool.step_all(&world, &targets, false);
        assert!((pool.get(slot).unwrap().ai[0] - 1.0).abs() < 1e-6);
        assert!(pool.apply_damage(slot, 2));
        let npc = pool.get(slot).unwrap();
        assert!(npc.life * 2 <= npc.max_life && npc.active);
        pool.step_all(&world, &targets, false);
        assert!((pool.get(slot).unwrap().ai[0] - 2.0).abs() < 1e-6);
    }
}
