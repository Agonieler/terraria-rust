//! Projectile aiStyle dispatch and per-instance state.
//!
//! The pool is fixed at [`MAX_PROJECTILES`] slots and every step is
//! deterministic: slots are visited in ascending index order, tile queries
//! are visited in row-major order, and hit events are emitted in encounter
//! order.

use alloc::vec::Vec;
use tr_core::{IVec2, ProjId, Vec2};

use crate::tiles::{TILE_SIZE_F32, WorldTiles};

/// Maximum number of simultaneous projectiles, matching the vanilla pool.
pub const MAX_PROJECTILES: usize = 1000;

/// Vertical acceleration applied to an arrow after its flight delay.
pub const ARROW_GRAVITY: f32 = 0.3;
/// Number of ticks before an arrow starts accelerating downward.
pub const ARROW_GRAVITY_DELAY: f32 = 15.0;
/// Vertical acceleration applied to thrown projectiles.
pub const THROWN_GRAVITY: f32 = 0.2;
/// Vertical acceleration applied to falling sand.
pub const FALLING_GRAVITY: f32 = 0.4;
/// Default blast radius of an explosive in pixels.
pub const EXPLOSION_RADIUS: f32 = 64.0;
/// Number of outbound ticks before a boomerang starts returning.
pub const BOOMERANG_RETURN_TICKS: f32 = 30.0;
/// Radius used to detect a returning boomerang catching its owner.
pub const BOOMERANG_CATCH_RADIUS: f32 = 16.0;

const EMPTY_RADIUS: f32 = 8.0;
const MAX_MOVE_SUBSTEPS: u32 = 64;
const SUBSTEP_SIZE: f32 = 8.0;

/// Vanilla-style projectile AI behavior selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjAiStyle {
    /// Straight arrow (aiStyle 1) with a delayed gravity arc.
    Arrow,
    /// Thrown projectile (aiStyle 2) with gravity.
    Thrown,
    /// Boomerang (aiStyle 3) that returns to and is caught by its owner.
    Boomerang,
    /// Straight bullet (aiStyle 0).
    Bullet,
    /// Straight spear (aiStyle 19).
    Spear,
    /// Grapple hook (aiStyle 7) that latches onto solid tiles.
    GrappleHook,
    /// Magic bolt (aiStyle 9), straight by default and optionally homing.
    MagicBolt,
    /// Sword beam (aiStyle 27).
    SwordBeam,
    /// Explosive projectile (aiStyle 16) with a fuse and blast radius.
    Explosive,
    /// Falling sand (aiStyle 10).
    FallingSand,
    /// Minion projectile (aiStyle 26).
    Minion,
    /// Unknown or custom aiStyle value.
    Custom(u16),
}

impl ProjAiStyle {
    /// Return the raw Terraria aiStyle number.
    pub const fn as_u16(self) -> u16 {
        match self {
            Self::Bullet => 0,
            Self::Arrow => 1,
            Self::Thrown => 2,
            Self::Boomerang => 3,
            Self::GrappleHook => 7,
            Self::MagicBolt => 9,
            Self::FallingSand => 10,
            Self::Explosive => 16,
            Self::Spear => 19,
            Self::Minion => 26,
            Self::SwordBeam => 27,
            Self::Custom(value) => value,
        }
    }

    /// Alias for [`Self::as_u16`].
    pub const fn id(self) -> u16 {
        self.as_u16()
    }

    /// Alias for [`Self::as_u16`].
    pub const fn style_id(self) -> u16 {
        self.as_u16()
    }

    /// Map a raw aiStyle number to a known style or [`Self::Custom`].
    pub const fn from_u16(value: u16) -> Self {
        match value {
            0 => Self::Bullet,
            1 => Self::Arrow,
            2 => Self::Thrown,
            3 => Self::Boomerang,
            7 => Self::GrappleHook,
            9 => Self::MagicBolt,
            10 => Self::FallingSand,
            16 => Self::Explosive,
            19 => Self::Spear,
            26 => Self::Minion,
            27 => Self::SwordBeam,
            other => Self::Custom(other),
        }
    }
}

impl From<u16> for ProjAiStyle {
    fn from(value: u16) -> Self {
        Self::from_u16(value)
    }
}

impl From<ProjAiStyle> for u16 {
    fn from(value: ProjAiStyle) -> Self {
        value.as_u16()
    }
}

/// One projectile instance stored in a [`ProjectilePool`] slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    /// Whether this slot currently holds a live projectile.
    pub active: bool,
    /// Pool slot index.
    pub slot: usize,
    /// Validated projectile catalog ID.
    pub proj_id: ProjId,
    /// Selected behavior.
    pub ai_style: ProjAiStyle,
    /// Index of the owning entity in `owner_positions`.
    pub owner: usize,
    /// Whether this projectile belongs to a friendly entity.
    pub friendly: bool,
    /// Whether this projectile belongs to a hostile entity.
    pub hostile: bool,
    /// Top-left position of the projectile's hitbox in pixels.
    pub position: Vec2,
    /// Velocity in pixels per tick.
    pub velocity: Vec2,
    /// Hitbox width in pixels.
    pub width: f32,
    /// Hitbox height in pixels.
    pub height: f32,
    /// Damage dealt on an entity hit.
    pub damage: i32,
    /// Knockback strength applied on an entity hit.
    pub knockback: f32,
    /// Number of entity hits it can still make. `-1` means infinite.
    pub penetrate: i32,
    /// Remaining lifetime in ticks.
    pub time_left: u32,
    /// Whether solid tiles stop or deflect this projectile.
    pub tile_collide: bool,
    /// Maximum number of tile bounces.
    pub max_bounces: u8,
    /// Number of tile bounces already used.
    pub bounces: u8,
    /// Per-style scratch state. `ai[0]` is the tick counter for arrows, the
    /// fuse for explosives, and `2.0` after a grapple latches.
    pub ai: [f32; 3],
    /// Projectile rotation in radians.
    pub rotation: f32,
}

impl Default for Projectile {
    fn default() -> Self {
        Self {
            active: false,
            slot: 0,
            proj_id: ProjId::MIN,
            ai_style: ProjAiStyle::Bullet,
            owner: 0,
            friendly: true,
            hostile: false,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            width: 8.0,
            height: 8.0,
            damage: 0,
            knockback: 0.0,
            penetrate: 1,
            time_left: 600,
            tile_collide: true,
            max_bounces: 0,
            bounces: 0,
            ai: [0.0; 3],
            rotation: 0.0,
        }
    }
}

impl Projectile {
    /// Construct an active projectile with sensible defaults.
    pub fn new(
        proj_id: ProjId,
        ai_style: ProjAiStyle,
        owner: usize,
        position: Vec2,
        velocity: Vec2,
        damage: i32,
    ) -> Self {
        Self {
            active: true,
            proj_id,
            ai_style,
            owner,
            position,
            velocity,
            damage,
            ..Self::default()
        }
    }
}

/// Kind of collision event emitted by a projectile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjectileHitKind {
    /// The projectile contacted the solid tile at this grid coordinate.
    TileHit(IVec2),
    /// The projectile contacted the entity at this index in `owner_positions`.
    EntityHit(usize),
}

/// Alias for [`ProjectileHitKind`].
pub type HitKind = ProjectileHitKind;

/// Alias for [`ProjectileHitKind`].
pub type ProjectileHitType = ProjectileHitKind;

/// A collision emitted while stepping the projectile pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectileHitEvent {
    /// Slot index of the projectile that produced the event.
    pub proj_slot: usize,
    /// Collision details.
    pub kind: ProjectileHitKind,
}

impl ProjectileHitEvent {
    /// Build a tile-hit event.
    pub const fn tile(proj_slot: usize, tile: IVec2) -> Self {
        Self {
            proj_slot,
            kind: ProjectileHitKind::TileHit(tile),
        }
    }

    /// Build an entity-hit event.
    pub const fn entity(proj_slot: usize, entity: usize) -> Self {
        Self {
            proj_slot,
            kind: ProjectileHitKind::EntityHit(entity),
        }
    }
}

/// Fixed-capacity pool of deterministic projectiles.
#[derive(Clone, Debug)]
pub struct ProjectilePool {
    /// All slots, always exactly [`MAX_PROJECTILES`] entries long.
    pub slots: Vec<Projectile>,
    hit_pairs: Vec<(usize, usize)>,
}

impl Default for ProjectilePool {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectilePool {
    /// Allocate an empty pool with [`MAX_PROJECTILES`] inactive slots.
    pub fn new() -> Self {
        let mut slots = Vec::with_capacity(MAX_PROJECTILES);
        for slot in 0..MAX_PROJECTILES {
            slots.push(Projectile {
                slot,
                ..Projectile::default()
            });
        }
        Self {
            slots,
            hit_pairs: Vec::new(),
        }
    }

    /// Insert a projectile into the first inactive slot, returning its index.
    ///
    /// Returns `None` when all [`MAX_PROJECTILES`] slots are occupied.
    pub fn spawn(&mut self, mut projectile: Projectile) -> Option<usize> {
        let slot = self.slots.iter().position(|entry| !entry.active)?;
        projectile.active = true;
        projectile.slot = slot;
        self.slots[slot] = projectile;
        self.hit_pairs.retain(|&(hit_slot, _)| hit_slot != slot);
        Some(slot)
    }

    /// Deactivate the projectile in `slot`. Returns whether it was active.
    pub fn kill(&mut self, slot: usize) -> bool {
        let was_active = match self.slots.get_mut(slot) {
            Some(projectile) if projectile.active => {
                projectile.active = false;
                projectile.velocity = Vec2::ZERO;
                true
            }
            _ => false,
        };
        if was_active {
            self.hit_pairs.retain(|&(hit_slot, _)| hit_slot != slot);
        }
        was_active
    }

    /// Number of currently active projectiles.
    pub fn active_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|projectile| projectile.active)
            .count()
    }

    /// Borrow a projectile slot.
    pub fn get(&self, slot: usize) -> Option<&Projectile> {
        self.slots.get(slot)
    }

    /// Mutably borrow a projectile slot.
    pub fn get_mut(&mut self, slot: usize) -> Option<&mut Projectile> {
        self.slots.get_mut(slot)
    }

    /// Borrow all slots as a slice.
    pub fn slots(&self) -> &[Projectile] {
        &self.slots
    }

    /// Borrow all projectiles as a slice.
    pub fn projectiles(&self) -> &[Projectile] {
        &self.slots
    }

    /// Iterate over all slots, active or not.
    pub fn iter(&self) -> core::slice::Iter<'_, Projectile> {
        self.slots.iter()
    }

    /// Advance every active projectile by one deterministic tick.
    pub fn step_all(
        &mut self,
        world: &WorldTiles,
        owner_positions: &[Vec2],
    ) -> Vec<ProjectileHitEvent> {
        let mut events = Vec::new();
        let Self { slots, hit_pairs } = self;
        for (slot, projectile) in slots.iter_mut().enumerate() {
            if !projectile.active {
                continue;
            }
            {
                let mut context = StepContext {
                    world,
                    owner_positions,
                    slot,
                    events: &mut events,
                    hit_pairs: &mut *hit_pairs,
                };
                context.step(projectile);
            }
            if !projectile.active {
                hit_pairs.retain(|&(hit_slot, _)| hit_slot != slot);
            }
        }
        events
    }
}

#[derive(Clone, Copy)]
enum CollisionAxis {
    X,
    Y,
}

struct StepContext<'a> {
    world: &'a WorldTiles,
    owner_positions: &'a [Vec2],
    slot: usize,
    events: &'a mut Vec<ProjectileHitEvent>,
    hit_pairs: &'a mut Vec<(usize, usize)>,
}

impl StepContext<'_> {
    fn step(&mut self, projectile: &mut Projectile) {
        let style = projectile.ai_style;
        if projectile.time_left > 0 {
            projectile.time_left -= 1;
        }
        let mut should_detonate = projectile.time_left == 0;

        if style == ProjAiStyle::Explosive && projectile.ai[0] > 0.0 {
            projectile.ai[0] -= 1.0;
            if projectile.ai[0] <= 0.0 {
                should_detonate = true;
            }
        }

        if should_detonate {
            if style == ProjAiStyle::Explosive {
                self.detonate(projectile);
            }
            projectile.active = false;
            projectile.velocity = Vec2::ZERO;
            return;
        }

        if style == ProjAiStyle::GrappleHook && projectile.ai[0] >= 2.0 {
            projectile.ai[0] = 2.0;
            projectile.velocity = Vec2::ZERO;
            return;
        }

        match style {
            ProjAiStyle::Arrow => {
                projectile.ai[0] += 1.0;
                if projectile.ai[0] >= ARROW_GRAVITY_DELAY {
                    projectile.velocity.y += ARROW_GRAVITY;
                }
            }
            ProjAiStyle::Thrown => {
                projectile.velocity.y += THROWN_GRAVITY;
            }
            ProjAiStyle::FallingSand => {
                projectile.velocity.y += FALLING_GRAVITY;
            }
            ProjAiStyle::Boomerang => {
                if !self.update_boomerang(projectile) {
                    return;
                }
            }
            ProjAiStyle::MagicBolt if projectile.ai[0] > 0.0 => {
                self.home_magic_bolt(projectile);
            }
            _ => {}
        }

        if projectile.velocity.x != 0.0 || projectile.velocity.y != 0.0 {
            self.move_and_collide(projectile);
        }
        if !projectile.active {
            return;
        }

        if style == ProjAiStyle::Boomerang
            && projectile.ai[1] >= 1.0
            && self.check_boomerang_catch(projectile)
        {
            return;
        }

        self.check_entity_hits(projectile);
        if !projectile.active {
            return;
        }

        update_rotation(projectile);
    }

    fn update_boomerang(&mut self, projectile: &mut Projectile) -> bool {
        projectile.ai[0] += 1.0;
        let mut returning = projectile.ai[1] >= 1.0;
        if !returning && projectile.ai[0] >= BOOMERANG_RETURN_TICKS {
            projectile.ai[1] = 1.0;
            returning = true;
        }

        if returning {
            projectile.ai[1] = 1.0;
            if self.check_boomerang_catch(projectile) {
                return false;
            }
            if let Some(target) = self.owner_positions.get(projectile.owner).copied() {
                let center = projectile_center(projectile);
                let dx = target.x - center.x;
                let dy = target.y - center.y;
                let distance = sqrt_f32(dx * dx + dy * dy);
                if distance > 0.0 {
                    let current_speed = sqrt_f32(projectile.velocity.length_squared());
                    let speed = current_speed.clamp(8.0, 12.0);
                    projectile.velocity = Vec2::new(dx / distance * speed, dy / distance * speed);
                }
            }
        }
        true
    }

    fn check_boomerang_catch(&self, projectile: &mut Projectile) -> bool {
        let Some(target) = self.owner_positions.get(projectile.owner).copied() else {
            return false;
        };
        let center = projectile_center(projectile);
        let dx = target.x - center.x;
        let dy = target.y - center.y;
        let radius =
            (projectile.width.max(projectile.height) * 0.5 + 12.0).max(BOOMERANG_CATCH_RADIUS);
        if dx * dx + dy * dy <= radius * radius {
            projectile.active = false;
            projectile.velocity = Vec2::ZERO;
            true
        } else {
            false
        }
    }

    fn home_magic_bolt(&self, projectile: &mut Projectile) {
        let center = projectile_center(projectile);
        let mut best: Option<(f32, Vec2)> = None;
        for (index, position) in self.owner_positions.iter().enumerate() {
            if index == projectile.owner {
                continue;
            }
            let dx = position.x - center.x;
            let dy = position.y - center.y;
            let distance_sq = dx * dx + dy * dy;
            if best.is_none_or(|(best_distance, _)| distance_sq < best_distance) {
                best = Some((distance_sq, *position));
            }
        }
        if let Some((_, target)) = best {
            let dx = target.x - center.x;
            let dy = target.y - center.y;
            let distance = sqrt_f32(dx * dx + dy * dy);
            let speed = sqrt_f32(projectile.velocity.length_squared());
            if distance > 0.0 && speed > 0.0 {
                projectile.velocity = Vec2::new(dx / distance * speed, dy / distance * speed);
            }
        }
    }

    fn move_and_collide(&mut self, projectile: &mut Projectile) {
        let max_speed = max_f32(
            abs_f32(projectile.velocity.x),
            abs_f32(projectile.velocity.y),
        );
        let mut steps = 1u32;
        let mut covered = SUBSTEP_SIZE;
        while covered < max_speed && steps < MAX_MOVE_SUBSTEPS {
            steps += 1;
            covered += SUBSTEP_SIZE;
        }
        let dt = 1.0 / steps as f32;

        for _ in 0..steps {
            if !projectile.active {
                return;
            }
            let collide = projectile.tile_collide && !is_returning_boomerang(projectile);
            if collide {
                self.move_axis(projectile, dt, CollisionAxis::X);
                if !projectile.active {
                    return;
                }
                self.move_axis(projectile, dt, CollisionAxis::Y);
                if !projectile.active {
                    return;
                }
            } else {
                projectile.position.x += projectile.velocity.x * dt;
                projectile.position.y += projectile.velocity.y * dt;
            }
            self.check_entity_hits(projectile);
        }
    }

    fn move_axis(&mut self, projectile: &mut Projectile, dt: f32, axis: CollisionAxis) {
        match axis {
            CollisionAxis::X => {
                if projectile.velocity.x == 0.0 {
                    return;
                }
                let candidate_x = projectile.position.x + projectile.velocity.x * dt;
                let probe = Vec2::new(candidate_x, projectile.position.y);
                if let Some(tile) =
                    first_solid_tile(self.world, probe, projectile.width, projectile.height)
                {
                    if projectile.velocity.x > 0.0 {
                        projectile.position.x = tile.x as f32 * TILE_SIZE_F32 - projectile.width;
                    } else {
                        projectile.position.x = (tile.x + 1) as f32 * TILE_SIZE_F32;
                    }
                    self.handle_tile_collision(projectile, tile, CollisionAxis::X);
                } else {
                    projectile.position.x = candidate_x;
                }
            }
            CollisionAxis::Y => {
                if projectile.velocity.y == 0.0 {
                    return;
                }
                let candidate_y = projectile.position.y + projectile.velocity.y * dt;
                let probe = Vec2::new(projectile.position.x, candidate_y);
                if let Some(tile) =
                    first_solid_tile(self.world, probe, projectile.width, projectile.height)
                {
                    if projectile.velocity.y > 0.0 {
                        projectile.position.y = tile.y as f32 * TILE_SIZE_F32 - projectile.height;
                    } else {
                        projectile.position.y = (tile.y + 1) as f32 * TILE_SIZE_F32;
                    }
                    self.handle_tile_collision(projectile, tile, CollisionAxis::Y);
                } else {
                    projectile.position.y = candidate_y;
                }
            }
        }
    }

    fn handle_tile_collision(
        &mut self,
        projectile: &mut Projectile,
        tile: IVec2,
        axis: CollisionAxis,
    ) {
        self.events.push(ProjectileHitEvent::tile(self.slot, tile));
        match projectile.ai_style {
            ProjAiStyle::GrappleHook => {
                projectile.ai[0] = 2.0;
                projectile.ai[1] = projectile.position.x;
                projectile.ai[2] = projectile.position.y;
                projectile.velocity = Vec2::ZERO;
            }
            ProjAiStyle::Boomerang => {
                projectile.ai[1] = 1.0;
                projectile.velocity = Vec2::ZERO;
            }
            ProjAiStyle::Arrow | ProjAiStyle::FallingSand => {
                projectile.velocity = Vec2::ZERO;
                projectile.active = false;
            }
            ProjAiStyle::Explosive => {
                if projectile.max_bounces > 0 && projectile.bounces < projectile.max_bounces {
                    projectile.bounces += 1;
                    reflect_velocity(projectile, axis);
                } else {
                    projectile.velocity = Vec2::ZERO;
                }
            }
            _ => {
                if projectile.max_bounces > 0 && projectile.bounces < projectile.max_bounces {
                    projectile.bounces += 1;
                    reflect_velocity(projectile, axis);
                } else {
                    projectile.velocity = Vec2::ZERO;
                    projectile.active = false;
                }
            }
        }
    }

    fn check_entity_hits(&mut self, projectile: &mut Projectile) {
        if matches!(
            projectile.ai_style,
            ProjAiStyle::Explosive | ProjAiStyle::GrappleHook
        ) {
            return;
        }
        if is_returning_boomerang(projectile) {
            return;
        }

        for (entity, position) in self.owner_positions.iter().enumerate() {
            if entity == projectile.owner {
                continue;
            }
            if !projectile_hits_point(projectile, *position) {
                continue;
            }
            if self.hit_pairs.contains(&(self.slot, entity)) {
                continue;
            }
            self.events
                .push(ProjectileHitEvent::entity(self.slot, entity));
            if projectile.penetrate >= 0 {
                if projectile.penetrate == 0 {
                    projectile.active = false;
                    projectile.velocity = Vec2::ZERO;
                    return;
                }
                projectile.penetrate -= 1;
                if projectile.penetrate == 0 {
                    projectile.active = false;
                    projectile.velocity = Vec2::ZERO;
                    return;
                }
            }
            self.hit_pairs.push((self.slot, entity));
        }
    }

    fn detonate(&mut self, projectile: &Projectile) {
        let center = projectile_center(projectile);
        if !center.x.is_finite() || !center.y.is_finite() {
            return;
        }
        let radius = if projectile.ai[1] > 0.0 {
            projectile.ai[1]
        } else {
            EXPLOSION_RADIUS
        };
        if !radius.is_finite() || radius <= 0.0 {
            return;
        }

        let min_tx = floor_i32((center.x - radius) / TILE_SIZE_F32);
        let max_tx = floor_i32((center.x + radius) / TILE_SIZE_F32);
        let min_ty = floor_i32((center.y - radius) / TILE_SIZE_F32);
        let max_ty = floor_i32((center.y + radius) / TILE_SIZE_F32);
        let radius_sq = radius * radius;

        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let tile = IVec2::new(tx, ty);
                if !is_solid_tile(self.world, tile) {
                    continue;
                }
                let left = tx as f32 * TILE_SIZE_F32;
                let top = ty as f32 * TILE_SIZE_F32;
                let closest_x = center.x.max(left).min(left + TILE_SIZE_F32);
                let closest_y = center.y.max(top).min(top + TILE_SIZE_F32);
                let dx = center.x - closest_x;
                let dy = center.y - closest_y;
                if dx * dx + dy * dy <= radius_sq {
                    self.events.push(ProjectileHitEvent::tile(self.slot, tile));
                }
            }
        }

        for (entity, position) in self.owner_positions.iter().enumerate() {
            let dx = position.x - center.x;
            let dy = position.y - center.y;
            if dx * dx + dy * dy <= radius_sq {
                self.events
                    .push(ProjectileHitEvent::entity(self.slot, entity));
            }
        }
    }
}

fn is_returning_boomerang(projectile: &Projectile) -> bool {
    projectile.ai_style == ProjAiStyle::Boomerang && projectile.ai[1] >= 1.0
}

fn reflect_velocity(projectile: &mut Projectile, axis: CollisionAxis) {
    match axis {
        CollisionAxis::X => projectile.velocity.x = -projectile.velocity.x,
        CollisionAxis::Y => projectile.velocity.y = -projectile.velocity.y,
    }
}

fn update_rotation(projectile: &mut Projectile) {
    if projectile.velocity.x != 0.0 || projectile.velocity.y != 0.0 {
        projectile.rotation = atan2_f32(projectile.velocity.y, projectile.velocity.x);
    }
}

fn projectile_center(projectile: &Projectile) -> Vec2 {
    Vec2::new(
        projectile.position.x + projectile.width * 0.5,
        projectile.position.y + projectile.height * 0.5,
    )
}

fn projectile_hits_point(projectile: &Projectile, point: Vec2) -> bool {
    let min_x = projectile.position.x - EMPTY_RADIUS;
    let max_x = projectile.position.x + projectile.width + EMPTY_RADIUS;
    let min_y = projectile.position.y - EMPTY_RADIUS;
    let max_y = projectile.position.y + projectile.height + EMPTY_RADIUS;
    point.x >= min_x && point.x <= max_x && point.y >= min_y && point.y <= max_y
}

fn is_solid_tile(world: &WorldTiles, tile: IVec2) -> bool {
    world
        .get(tile)
        .is_some_and(|cell| cell.active.is_some() && !cell.actuated)
}

fn first_solid_tile(world: &WorldTiles, position: Vec2, width: f32, height: f32) -> Option<IVec2> {
    if width <= 0.0 || height <= 0.0 || !position.x.is_finite() || !position.y.is_finite() {
        return None;
    }
    let right = position.x + width;
    let bottom = position.y + height;
    let min_tx = floor_i32(position.x / TILE_SIZE_F32);
    let max_tx = floor_i32((right - 0.001) / TILE_SIZE_F32);
    let min_ty = floor_i32(position.y / TILE_SIZE_F32);
    let max_ty = floor_i32((bottom - 0.001) / TILE_SIZE_F32);

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let tile = IVec2::new(tx, ty);
            if !is_solid_tile(world, tile) {
                continue;
            }
            let tile_left = tx as f32 * TILE_SIZE_F32;
            let tile_top = ty as f32 * TILE_SIZE_F32;
            let tile_right = tile_left + TILE_SIZE_F32;
            let tile_bottom = tile_top + TILE_SIZE_F32;
            if position.x < tile_right
                && right > tile_left
                && position.y < tile_bottom
                && bottom > tile_top
            {
                return Some(tile);
            }
        }
    }
    None
}

fn floor_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated.saturating_sub(1)
    } else {
        truncated
    }
}

fn abs_f32(value: f32) -> f32 {
    if value < 0.0 { -value } else { value }
}

fn max_f32(left: f32, right: f32) -> f32 {
    if left >= right { left } else { right }
}

fn sqrt_f32(value: f32) -> f32 {
    if value <= 0.0 || !value.is_finite() {
        return 0.0;
    }
    let mut guess = if value > 1.0 { value } else { 1.0 };
    for _ in 0..24 {
        guess = 0.5 * (guess + value / guess);
    }
    guess
}

fn atan2_f32(y: f32, x: f32) -> f32 {
    const PI: f32 = 3.141_592_8;
    const HALF_PI: f32 = 1.570_796_4;

    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let abs_y = abs_f32(y);
    let abs_x = abs_f32(x);
    let (ratio, swapped) = if abs_y <= abs_x {
        (abs_y / abs_x, false)
    } else {
        (abs_x / abs_y, true)
    };
    let squared = ratio * ratio;
    let mut angle =
        (((-0.046_496_475 * squared + 0.159_314_22) * squared - 0.327_622_76) * squared + 1.0)
            * ratio;
    if swapped {
        angle = HALF_PI - angle;
    }
    if x < 0.0 {
        angle = PI - angle;
    }
    if y < 0.0 {
        angle = -angle;
    }
    angle
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn tile(id: u16) -> tr_core::TileId {
        tr_core::TileId::new(id).unwrap()
    }

    fn proj(style: ProjAiStyle) -> Projectile {
        Projectile {
            active: true,
            ai_style: style,
            proj_id: ProjId::new(1).unwrap(),
            width: 8.0,
            height: 8.0,
            time_left: 600,
            penetrate: -1,
            ..Projectile::default()
        }
    }

    fn approx(left: f32, right: f32) {
        assert!((left - right).abs() < 0.001, "{left} != {right}");
    }

    #[test]
    fn pool_caps_at_one_thousand_slots_and_reuses_killed_slots() {
        let mut pool = ProjectilePool::new();
        assert_eq!(MAX_PROJECTILES, 1000);
        assert_eq!(pool.slots.len(), MAX_PROJECTILES);
        assert_eq!(pool.active_count(), 0);

        for expected in 0..MAX_PROJECTILES {
            let slot = pool.spawn(proj(ProjAiStyle::Bullet));
            assert_eq!(slot, Some(expected));
            assert_eq!(pool.slots[expected].slot, expected);
        }
        assert_eq!(pool.active_count(), MAX_PROJECTILES);
        assert_eq!(pool.spawn(proj(ProjAiStyle::Bullet)), None);
        assert_eq!(pool.active_count(), MAX_PROJECTILES);

        assert!(pool.kill(42));
        assert!(!pool.kill(42));
        assert_eq!(pool.active_count(), MAX_PROJECTILES - 1);

        let reused = pool.spawn(proj(ProjAiStyle::Arrow));
        assert_eq!(reused, Some(42));
        assert_eq!(pool.active_count(), MAX_PROJECTILES);
        assert_eq!(pool.slots[42].ai_style, ProjAiStyle::Arrow);
    }

    #[test]
    fn arrow_delays_gravity_for_fifteen_ticks_then_arcs() {
        let world = WorldTiles::new(32, 32);
        let mut pool = ProjectilePool::new();
        let mut arrow = proj(ProjAiStyle::Arrow);
        arrow.position = Vec2::new(16.0, 16.0);
        arrow.velocity = Vec2::new(4.0, 0.0);
        let slot = pool.spawn(arrow).unwrap();

        for tick in 1..ARROW_GRAVITY_DELAY as usize {
            pool.step_all(&world, &[]);
            let state = pool.get(slot).unwrap();
            assert_eq!(state.ai[0], tick as f32);
            assert_eq!(state.velocity.y, 0.0);
        }

        pool.step_all(&world, &[]);
        let state = pool.get(slot).unwrap();
        assert_eq!(state.ai[0], ARROW_GRAVITY_DELAY);
        approx(state.velocity.y, ARROW_GRAVITY);
        assert!(state.position.y > 16.0);
    }

    #[test]
    fn arrow_stops_and_reports_solid_tile_hit() {
        let mut world = WorldTiles::new(10, 10);
        let wall = IVec2::new(3, 2);
        world.set_tile(wall, tile(1));
        let mut pool = ProjectilePool::new();
        let mut arrow = proj(ProjAiStyle::Arrow);
        arrow.position = Vec2::new(16.0, 32.0);
        arrow.velocity = Vec2::new(8.0, 0.0);
        let slot = pool.spawn(arrow).unwrap();

        let mut events = Vec::new();
        for _ in 0..8 {
            events.extend(pool.step_all(&world, &[]));
            if !pool.get(slot).unwrap().active {
                break;
            }
        }

        let state = pool.get(slot).unwrap();
        assert!(!state.active);
        assert_eq!(state.velocity, Vec2::ZERO);
        assert_eq!(state.position.x, 40.0);
        assert_eq!(pool.active_count(), 0);
        assert!(events.contains(&ProjectileHitEvent::tile(slot, wall)));
    }

    #[test]
    fn boomerang_flies_out_then_returns_and_is_caught() {
        let world = WorldTiles::new(64, 32);
        let owner = Vec2::new(16.0, 16.0);
        let mut pool = ProjectilePool::new();
        let mut boomerang = proj(ProjAiStyle::Boomerang);
        boomerang.position = owner;
        boomerang.velocity = Vec2::new(8.0, 0.0);
        boomerang.time_left = 500;
        let slot = pool.spawn(boomerang).unwrap();

        let mut saw_outbound = false;
        let mut saw_returning = false;
        for _ in 0..200 {
            let events = pool.step_all(&world, &[owner]);
            assert!(events.is_empty());
            let state = pool.get(slot).unwrap();
            if !state.active {
                break;
            }
            if state.ai[1] < 1.0 {
                saw_outbound = true;
                assert!(state.position.x > 16.0);
            } else {
                saw_returning = true;
            }
        }

        assert!(saw_outbound);
        assert!(saw_returning);
        assert!(!pool.get(slot).unwrap().active);
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn grapple_hook_latches_and_holds_its_anchor() {
        let mut world = WorldTiles::new(10, 10);
        let wall = IVec2::new(3, 2);
        world.set_tile(wall, tile(2));
        let mut pool = ProjectilePool::new();
        let mut hook = proj(ProjAiStyle::GrappleHook);
        hook.position = Vec2::new(16.0, 32.0);
        hook.velocity = Vec2::new(8.0, 0.0);
        hook.time_left = 500;
        let slot = pool.spawn(hook).unwrap();

        let mut events = Vec::new();
        for _ in 0..8 {
            events.extend(pool.step_all(&world, &[]));
            if pool.get(slot).unwrap().ai[0] >= 2.0 {
                break;
            }
        }

        let state = *pool.get(slot).unwrap();
        assert_eq!(state.ai[0], 2.0);
        assert_eq!(state.velocity, Vec2::ZERO);
        assert_eq!(state.position, Vec2::new(40.0, 32.0));
        assert!(state.active);
        assert_eq!(
            events
                .iter()
                .filter(|event| event.kind == ProjectileHitKind::TileHit(wall))
                .count(),
            1
        );

        let anchor = state.position;
        for _ in 0..5 {
            let more = pool.step_all(&world, &[]);
            assert!(more.is_empty());
            let held = *pool.get(slot).unwrap();
            assert!(held.active);
            assert_eq!(held.ai[0], 2.0);
            assert_eq!(held.position, anchor);
            assert_eq!(held.velocity, Vec2::ZERO);
        }
    }

    #[test]
    fn bouncing_projectile_reflects_velocity_and_consumes_a_bounce() {
        let mut world = WorldTiles::new(10, 10);
        let wall = IVec2::new(3, 2);
        world.set_tile(wall, tile(3));
        let mut pool = ProjectilePool::new();
        let mut bullet = proj(ProjAiStyle::Bullet);
        bullet.position = Vec2::new(16.0, 32.0);
        bullet.velocity = Vec2::new(8.0, 0.0);
        bullet.max_bounces = 2;
        bullet.time_left = 500;
        let slot = pool.spawn(bullet).unwrap();

        let mut events = Vec::new();
        for _ in 0..10 {
            events.extend(pool.step_all(&world, &[]));
            if pool.get(slot).unwrap().bounces > 0 {
                break;
            }
        }

        let state = *pool.get(slot).unwrap();
        assert!(state.active);
        assert_eq!(state.bounces, 1);
        assert_eq!(state.velocity.x, -8.0);
        assert_eq!(state.position.x, 40.0);
        assert!(events.contains(&ProjectileHitEvent::tile(slot, wall)));

        pool.step_all(&world, &[]);
        let moved = pool.get(slot).unwrap();
        assert!(moved.position.x < 40.0);
        assert_eq!(moved.velocity.x, -8.0);
        assert!(moved.active);
    }

    #[test]
    fn penetration_decrements_on_entity_hits_and_kills_at_zero() {
        let world = WorldTiles::new(32, 32);
        let mut pool = ProjectilePool::new();
        let mut bullet = proj(ProjAiStyle::Bullet);
        bullet.position = Vec2::new(16.0, 16.0);
        bullet.velocity = Vec2::new(8.0, 0.0);
        bullet.penetrate = 2;
        bullet.time_left = 100;
        let slot = pool.spawn(bullet).unwrap();
        let owner_positions = vec![
            Vec2::new(200.0, 200.0),
            Vec2::new(24.0, 20.0),
            Vec2::new(64.0, 20.0),
        ];

        let mut events = Vec::new();
        for _ in 0..4 {
            events.extend(pool.step_all(&world, &owner_positions));
        }

        assert!(events.contains(&ProjectileHitEvent::entity(slot, 1)));
        assert!(events.contains(&ProjectileHitEvent::entity(slot, 2)));
        assert!(
            !events
                .iter()
                .any(|event| event.kind == ProjectileHitKind::EntityHit(0))
        );
        let state = pool.get(slot).unwrap();
        assert_eq!(state.penetrate, 0);
        assert!(!state.active);
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn infinite_penetration_stays_active_and_expires_with_time_left() {
        let world = WorldTiles::new(32, 32);
        let mut pool = ProjectilePool::new();
        let mut bullet = proj(ProjAiStyle::Bullet);
        bullet.position = Vec2::new(16.0, 16.0);
        bullet.velocity = Vec2::new(8.0, 0.0);
        bullet.penetrate = -1;
        bullet.tile_collide = false;
        bullet.time_left = 2;
        let slot = pool.spawn(bullet).unwrap();
        let owner_positions = vec![Vec2::new(200.0, 200.0), Vec2::new(24.0, 20.0)];

        let first = pool.step_all(&world, &owner_positions);
        assert!(first.contains(&ProjectileHitEvent::entity(slot, 1)));
        let state = *pool.get(slot).unwrap();
        assert_eq!(state.penetrate, -1);
        assert_eq!(state.time_left, 1);
        assert!(state.active);

        let second = pool.step_all(&world, &owner_positions);
        assert!(second.is_empty());
        let expired = pool.get(slot).unwrap();
        assert_eq!(expired.time_left, 0);
        assert!(!expired.active);
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn explosive_detonates_on_fuse_and_emits_blast_events() {
        let mut world = WorldTiles::new(10, 10);
        let solid = IVec2::new(2, 2);
        let far_solid = IVec2::new(9, 9);
        world.set_tile(solid, tile(4));
        world.set_tile(far_solid, tile(4));
        let mut pool = ProjectilePool::new();
        let mut bomb = proj(ProjAiStyle::Explosive);
        bomb.position = Vec2::new(32.0, 32.0);
        bomb.velocity = Vec2::ZERO;
        bomb.time_left = 3;
        let slot = pool.spawn(bomb).unwrap();
        let owner_positions = vec![Vec2::new(40.0, 40.0), Vec2::new(400.0, 400.0)];

        let first = pool.step_all(&world, &owner_positions);
        assert!(first.is_empty());
        assert_eq!(pool.get(slot).unwrap().time_left, 2);

        let second = pool.step_all(&world, &owner_positions);
        assert!(second.is_empty());
        assert_eq!(pool.get(slot).unwrap().time_left, 1);

        let blast = pool.step_all(&world, &owner_positions);
        assert!(!pool.get(slot).unwrap().active);
        assert_eq!(pool.active_count(), 0);
        assert!(blast.contains(&ProjectileHitEvent::tile(slot, solid)));
        assert!(!blast.contains(&ProjectileHitEvent::tile(slot, far_solid)));
        assert!(blast.contains(&ProjectileHitEvent::entity(slot, 0)));
        assert!(!blast.contains(&ProjectileHitEvent::entity(slot, 1)));
    }

    #[test]
    fn explicit_explosive_ai_fuse_overrides_time_left() {
        let world = WorldTiles::new(8, 8);
        let mut pool = ProjectilePool::new();
        let mut bomb = proj(ProjAiStyle::Explosive);
        bomb.position = Vec2::new(16.0, 16.0);
        bomb.velocity = Vec2::ZERO;
        bomb.time_left = 100;
        bomb.ai[0] = 2.0;
        let slot = pool.spawn(bomb).unwrap();

        assert!(pool.step_all(&world, &[Vec2::new(16.0, 16.0)]).is_empty());
        assert!(pool.get(slot).unwrap().active);
        let blast = pool.step_all(&world, &[Vec2::new(16.0, 16.0)]);
        assert!(!pool.get(slot).unwrap().active);
        assert!(blast.contains(&ProjectileHitEvent::entity(slot, 0)));
    }
}
