//! Motion, collision resolution, platforms, and slopes.
//!
//! The simulation advances bodies with deterministic axis-separated sweeps.
//! Coordinates and sizes are in pixels; positions are the top-left corner of
//! the body's axis-aligned bounding box.

use crate::tiles::{LiquidKind, Slope, TILE_SIZE_F32, WorldTiles};
use tr_core::{IVec2, TileId, Vec2};

const EPS: f32 = 1e-3;
const PLATFORM_TILE_ID: u16 = 19;

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn ceil_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value > truncated as f32 {
        truncated + 1
    } else {
        truncated
    }
}

/// How a tile behaves during physics collision queries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TileCollisionKind {
    /// No collision.
    #[default]
    Empty = 0,
    /// Fully blocking terrain (possibly shaped by its slope).
    Solid = 1,
    /// A one-way platform that can be landed on from above.
    Platform = 2,
}

/// Maps validated tile IDs to physics collision kinds.
pub trait TileCollider {
    /// Return the collision kind for a tile ID.
    fn collision_kind(&self, id: TileId) -> TileCollisionKind;
}

/// Default collider: tile 19 is a one-way platform and every other active
/// tile is solid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefaultTileCollider;

impl TileCollider for DefaultTileCollider {
    fn collision_kind(&self, id: TileId) -> TileCollisionKind {
        if id.get() == PLATFORM_TILE_ID {
            TileCollisionKind::Platform
        } else {
            TileCollisionKind::Solid
        }
    }
}

/// Per-tick player or entity movement input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveInput {
    /// Horizontal movement intent in `-1.0..=1.0`.
    pub move_x: f32,
    /// Whether the jump button is currently held.
    pub jump: bool,
    /// Whether the jump button was pressed on this tick.
    pub jump_pressed: bool,
    /// Whether the down button is held (drops through platforms).
    pub down: bool,
}

/// Tunable movement constants for [`step_body`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsParams {
    /// Downward acceleration per tick in open air.
    pub gravity: f32,
    /// Maximum downward speed in open air.
    pub max_fall_speed: f32,
    /// Horizontal acceleration per tick while input is held.
    pub run_accel: f32,
    /// Horizontal deceleration per tick without input.
    pub run_decel: f32,
    /// Maximum horizontal running speed.
    pub max_run_speed: f32,
    /// Initial upward jump speed.
    pub jump_speed: f32,
    /// Number of subsequent airborne ticks that holding jump reduces gravity.
    pub jump_hold_ticks: u8,
    /// Maximum height a grounded body can step up in one horizontal sweep.
    pub step_up_height: f32,
    /// Downward acceleration per tick while inside a liquid.
    pub water_gravity: f32,
    /// Maximum downward speed while inside a liquid.
    pub water_max_fall: f32,
    /// Velocity multiplier applied per tick while inside honey.
    pub honey_drag: f32,
}

impl Default for PhysicsParams {
    fn default() -> Self {
        Self {
            gravity: 0.4,
            max_fall_speed: 10.0,
            run_accel: 0.15,
            run_decel: 0.25,
            max_run_speed: 3.0,
            jump_speed: 5.01,
            jump_hold_ticks: 15,
            step_up_height: 16.0,
            water_gravity: 0.2,
            water_max_fall: 5.0,
            honey_drag: 0.5,
        }
    }
}

/// Mutable state for one physics body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsBody {
    /// Top-left position in pixels.
    pub position: Vec2,
    /// Velocity in pixels per tick.
    pub velocity: Vec2,
    /// Collision width in pixels.
    pub width: f32,
    /// Collision height in pixels.
    pub height: f32,
    /// Whether the body is resting on solid ground or a platform.
    pub on_ground: bool,
    /// Whether the body hit a ceiling during the last step.
    pub hit_ceiling: bool,
    /// Whether the body hit a wall during the last step.
    pub hit_wall: bool,
    /// Remaining variable-height jump hold ticks.
    pub jump_ticks_remaining: u8,
    /// Whether the body overlaps water.
    pub wet: bool,
    /// Whether the body overlaps lava.
    pub lava_wet: bool,
    /// Whether the body overlaps honey.
    pub honey_wet: bool,
    /// Whether the body overlaps shimmer.
    pub shimmer_wet: bool,
}

impl Default for PhysicsBody {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            width: 20.0,
            height: 42.0,
            on_ground: false,
            hit_ceiling: false,
            hit_wall: false,
            jump_ticks_remaining: 0,
            wet: false,
            lava_wet: false,
            honey_wet: false,
            shimmer_wet: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct LiquidContact {
    water: bool,
    lava: bool,
    honey: bool,
    shimmer: bool,
}

impl LiquidContact {
    fn any(self) -> bool {
        self.water || self.lava || self.honey || self.shimmer
    }
}

fn approach(current: f32, target: f32, max_delta: f32) -> f32 {
    let delta = max_delta.abs();
    if current < target {
        (current + delta).min(target)
    } else if current > target {
        (current - delta).max(target)
    } else {
        current
    }
}

/// Inclusive tile coordinate range covering the half-open interval `min..max`.
fn tile_range(min: f32, max: f32) -> (i32, i32) {
    if max <= min {
        return (1, 0);
    }
    let start = floor_to_i32(min / TILE_SIZE_F32);
    let end = ceil_to_i32(max / TILE_SIZE_F32) - 1;
    (start, end)
}

fn tile_info<C: TileCollider>(
    world: &WorldTiles,
    collider: &C,
    tx: i32,
    ty: i32,
) -> Option<(TileCollisionKind, Slope)> {
    let cell = world.get(IVec2::new(tx, ty))?;
    if cell.actuated {
        return None;
    }
    let id = cell.active?;
    let kind = collider.collision_kind(id);
    if kind == TileCollisionKind::Empty {
        return None;
    }
    Some((kind, cell.slope))
}

fn liquid_contact(world: &WorldTiles, body: &PhysicsBody) -> LiquidContact {
    let left = body.position.x;
    let top = body.position.y;
    let right = left + body.width;
    let bottom = top + body.height;
    let (tx0, tx1) = tile_range(left, right);
    let (ty0, ty1) = tile_range(top, bottom);
    if tx0 > tx1 || ty0 > ty1 {
        return LiquidContact::default();
    }
    let mut contact = LiquidContact::default();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let Some(cell) = world.get(IVec2::new(tx, ty)) else {
                continue;
            };
            if cell.liquid_amount == 0 || cell.liquid_kind == LiquidKind::None {
                continue;
            }
            match cell.liquid_kind {
                LiquidKind::None => {}
                LiquidKind::Water => contact.water = true,
                LiquidKind::Lava => contact.lava = true,
                LiquidKind::Honey => contact.honey = true,
                LiquidKind::Shimmer => contact.shimmer = true,
            }
        }
    }
    contact
}

fn solid_shape_hits(
    slope: Slope,
    tx: i32,
    ty: i32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
) -> bool {
    let tile_left = tx as f32 * TILE_SIZE_F32;
    let tile_top = ty as f32 * TILE_SIZE_F32;
    let tile_right = tile_left + TILE_SIZE_F32;
    let tile_bottom = tile_top + TILE_SIZE_F32;
    if left >= tile_right || right <= tile_left || top >= tile_bottom || bottom <= tile_top {
        return false;
    }
    match slope {
        Slope::Full => true,
        Slope::HalfBrick => bottom > tile_top + 8.0 && top < tile_bottom,
        _ => slope.intersects_aabb(
            left - tile_left,
            top - tile_top,
            right - tile_left,
            bottom - tile_top,
        ),
    }
}

fn collides_solid_at<C: TileCollider>(
    world: &WorldTiles,
    collider: &C,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
) -> bool {
    let right = left + width;
    let bottom = top + height;
    let (tx0, tx1) = tile_range(left, right);
    let (ty0, ty1) = tile_range(top, bottom);
    if tx0 > tx1 || ty0 > ty1 {
        return false;
    }
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            if let Some((TileCollisionKind::Solid, slope)) = tile_info(world, collider, tx, ty) {
                if solid_shape_hits(slope, tx, ty, left, top, right, bottom) {
                    return true;
                }
            }
        }
    }
    false
}

/// Highest floor surface of a tile over the body's horizontal footprint.
fn surface_top_for_tile(
    slope: Slope,
    tx: i32,
    ty: i32,
    body_left: f32,
    body_right: f32,
) -> Option<f32> {
    let tile_left = tx as f32 * TILE_SIZE_F32;
    let lx_min = (body_left - tile_left).max(0.0);
    let lx_max = (body_right - tile_left).min(TILE_SIZE_F32);
    if lx_max <= lx_min {
        return None;
    }
    let h_min = slope.floor_height(lx_min).min(slope.floor_height(lx_max));
    Some(ty as f32 * TILE_SIZE_F32 + h_min)
}

/// Whether a solid tile blocks horizontal movement as a rectangular wall.
fn blocks_horizontal(slope: Slope, ty: i32, body_top: f32, body_bottom: f32) -> bool {
    let tile_top = ty as f32 * TILE_SIZE_F32;
    let solid_top = match slope {
        Slope::Full => tile_top,
        Slope::HalfBrick => tile_top + 8.0,
        _ => return false,
    };
    let solid_bottom = tile_top + TILE_SIZE_F32;
    body_bottom > solid_top && body_top < solid_bottom
}

fn sweep_x<C: TileCollider>(
    world: &WorldTiles,
    collider: &C,
    body: &PhysicsBody,
    desired_x: f32,
) -> (f32, bool) {
    let old_x = body.position.x;
    let dx = desired_x - old_x;
    if dx == 0.0 {
        return (desired_x, false);
    }
    let body_top = body.position.y;
    let body_bottom = body_top + body.height;
    let (ty0, ty1) = tile_range(body_top, body_bottom);
    if ty0 > ty1 {
        return (desired_x, false);
    }

    if dx > 0.0 {
        let old_right = old_x + body.width;
        let new_right = desired_x + body.width;
        let start_tx = ceil_to_i32((old_right - EPS) / TILE_SIZE_F32);
        let mut tx = start_tx;
        loop {
            let tile_left = tx as f32 * TILE_SIZE_F32;
            if tile_left >= new_right {
                break;
            }
            if tile_left >= old_right - EPS {
                for ty in ty0..=ty1 {
                    if let Some((TileCollisionKind::Solid, slope)) =
                        tile_info(world, collider, tx, ty)
                    {
                        if blocks_horizontal(slope, ty, body_top, body_bottom) {
                            let snap = (tile_left - body.width).min(desired_x);
                            return (snap, true);
                        }
                    }
                }
            }
            tx += 1;
        }
        (desired_x, false)
    } else {
        let new_left = desired_x;
        let mut tx = floor_to_i32(old_x / TILE_SIZE_F32) - 1;
        loop {
            let tile_right = (tx + 1) as f32 * TILE_SIZE_F32;
            if tile_right <= new_left {
                break;
            }
            if tile_right <= old_x + EPS {
                for ty in ty0..=ty1 {
                    if let Some((TileCollisionKind::Solid, slope)) =
                        tile_info(world, collider, tx, ty)
                    {
                        if blocks_horizontal(slope, ty, body_top, body_bottom) {
                            let snap = tile_right.max(desired_x);
                            return (snap, true);
                        }
                    }
                }
            }
            tx -= 1;
        }
        (desired_x, false)
    }
}

/// Find the raised body position that clears a single-block ledge or slope.
fn step_up_target_y<C: TileCollider>(
    world: &WorldTiles,
    collider: &C,
    body: &PhysicsBody,
    desired_x: f32,
    max_lift: f32,
) -> Option<f32> {
    let old_top = body.position.y;
    let old_bottom = old_top + body.height;
    let right = desired_x + body.width;
    let (tx0, tx1) = tile_range(desired_x, right);
    let (ty0, ty1) = tile_range(old_top, old_bottom);
    if tx0 > tx1 || ty0 > ty1 {
        return None;
    }
    let mut required_bottom = f32::INFINITY;
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let Some((TileCollisionKind::Solid, slope)) = tile_info(world, collider, tx, ty) else {
                continue;
            };
            if !solid_shape_hits(slope, tx, ty, desired_x, old_top, right, old_bottom) {
                continue;
            }
            let Some(surface) = surface_top_for_tile(slope, tx, ty, desired_x, right) else {
                continue;
            };
            required_bottom = required_bottom.min(surface);
        }
    }
    if !required_bottom.is_finite() {
        return None;
    }
    let lift = old_bottom - required_bottom;
    if lift < -EPS || lift > max_lift + EPS {
        return None;
    }
    let new_y = required_bottom - body.height;
    if collides_solid_at(world, collider, desired_x, new_y, body.width, body.height) {
        return None;
    }
    Some(new_y)
}

fn move_horizontal<C: TileCollider>(
    body: &mut PhysicsBody,
    world: &WorldTiles,
    collider: &C,
    params: &PhysicsParams,
    can_step_up: bool,
) {
    let old_x = body.position.x;
    if body.velocity.x == 0.0 {
        return;
    }
    let desired_x = old_x + body.velocity.x;
    let (swept_x, blocked) = sweep_x(world, collider, body, desired_x);
    let candidate_x = if blocked { swept_x } else { desired_x };
    let blocked_or_slope = blocked
        || collides_solid_at(
            world,
            collider,
            candidate_x,
            body.position.y,
            body.width,
            body.height,
        );

    if blocked_or_slope {
        if can_step_up {
            if let Some(new_y) =
                step_up_target_y(world, collider, body, desired_x, params.step_up_height)
            {
                body.position.x = desired_x;
                body.position.y = new_y;
                body.velocity.y = 0.0;
                body.on_ground = true;
                return;
            }
        }

        if blocked {
            body.position.x = candidate_x;
            body.velocity.x = 0.0;
            body.hit_wall = true;
            if collides_solid_at(
                world,
                collider,
                body.position.x,
                body.position.y,
                body.width,
                body.height,
            ) {
                body.position.x = old_x;
            }
            return;
        }

        // A triangular slope that could not be stepped over blocks the body.
        body.position.x = old_x;
        body.velocity.x = 0.0;
        body.hit_wall = true;
        return;
    }

    body.position.x = desired_x;
}

fn move_vertical<C: TileCollider>(
    body: &mut PhysicsBody,
    world: &WorldTiles,
    collider: &C,
    params: &PhysicsParams,
    input: MoveInput,
    was_on_ground: bool,
    jumped_now: bool,
) {
    let old_top = body.position.y;
    let old_bottom = old_top + body.height;
    let dy = body.velocity.y;
    let left = body.position.x;
    let right = left + body.width;
    let (tx0, tx1) = tile_range(left, right);
    if tx0 > tx1 {
        body.position.y = old_top + dy;
        body.on_ground = false;
        return;
    }

    if dy >= 0.0 {
        let new_bottom = old_bottom + dy;
        let snap_down = was_on_ground && !jumped_now && dy >= 0.0 && body.velocity.y >= 0.0;
        let max_snap = if snap_down {
            params.step_up_height
        } else {
            0.0
        };
        let small_step_down = if snap_down {
            (params.max_run_speed.abs() + params.gravity.abs() + EPS)
                .min(params.step_up_height.max(0.0))
        } else {
            0.0
        };
        let scan_bottom = new_bottom.max(old_bottom + max_snap);
        let start_ty = floor_to_i32((old_bottom - EPS) / TILE_SIZE_F32);
        let end_ty = floor_to_i32((scan_bottom + EPS) / TILE_SIZE_F32);
        let mut hit: Option<f32> = None;
        if start_ty <= end_ty {
            for ty in start_ty..=end_ty {
                for tx in tx0..=tx1 {
                    let Some((kind, slope)) = tile_info(world, collider, tx, ty) else {
                        continue;
                    };
                    match kind {
                        TileCollisionKind::Empty => {}
                        TileCollisionKind::Solid => {
                            let Some(surface) = surface_top_for_tile(slope, tx, ty, left, right)
                            else {
                                continue;
                            };
                            let regular_land =
                                surface >= old_bottom - EPS && new_bottom >= surface - EPS;
                            let snap_limit = if slope.is_triangular() {
                                max_snap
                            } else {
                                small_step_down
                            };
                            let slope_snap = snap_down
                                && surface >= old_bottom - EPS
                                && surface <= old_bottom + snap_limit + EPS;
                            if regular_land || slope_snap {
                                hit = Some(match hit {
                                    Some(previous) => previous.min(surface),
                                    None => surface,
                                });
                            }
                        }
                        TileCollisionKind::Platform => {
                            if input.down {
                                continue;
                            }
                            let surface = ty as f32 * TILE_SIZE_F32;
                            if surface >= old_bottom - EPS && new_bottom >= surface - EPS {
                                hit = Some(match hit {
                                    Some(previous) => previous.min(surface),
                                    None => surface,
                                });
                            }
                        }
                    }
                }
            }
        }
        if let Some(surface) = hit {
            body.position.y = surface - body.height;
            if body.velocity.y > 0.0 {
                body.velocity.y = 0.0;
            }
            body.on_ground = true;
            body.jump_ticks_remaining = 0;
        } else {
            body.position.y = old_top + dy;
            body.on_ground = false;
        }
        return;
    }

    // Upward movement: only solid ceilings stop the body.
    let new_top = old_top + dy;
    let mut ceiling: Option<f32> = None;
    let start_ty = floor_to_i32(new_top / TILE_SIZE_F32);
    let end_ty = floor_to_i32((old_top + EPS) / TILE_SIZE_F32);
    if start_ty <= end_ty {
        for ty in start_ty..=end_ty {
            let tile_bottom = (ty + 1) as f32 * TILE_SIZE_F32;
            if tile_bottom > old_top + EPS || new_top >= tile_bottom {
                continue;
            }
            for tx in tx0..=tx1 {
                let Some((TileCollisionKind::Solid, slope)) = tile_info(world, collider, tx, ty)
                else {
                    continue;
                };
                if slope.is_triangular()
                    && !solid_shape_hits(slope, tx, ty, left, new_top, right, new_top + body.height)
                {
                    continue;
                }
                ceiling = Some(match ceiling {
                    Some(previous) => previous.max(tile_bottom),
                    None => tile_bottom,
                });
            }
        }
    }
    if let Some(bottom) = ceiling {
        body.position.y = bottom;
        if body.velocity.y < 0.0 {
            body.velocity.y = 0.0;
        }
        body.hit_ceiling = true;
        body.on_ground = false;
        body.jump_ticks_remaining = 0;
    } else {
        body.position.y = new_top;
        body.on_ground = false;
    }
}

/// Advance one physics body by one deterministic 60 Hz tick.
pub fn step_body<C: TileCollider>(
    body: &mut PhysicsBody,
    world: &WorldTiles,
    collider: &C,
    params: &PhysicsParams,
    input: MoveInput,
) {
    let was_on_ground = body.on_ground;
    body.hit_ceiling = false;
    body.hit_wall = false;

    let contact = liquid_contact(world, body);
    let in_liquid = contact.any();
    let in_honey = contact.honey;

    // Horizontal acceleration and deceleration.
    let move_x = input.move_x.clamp(-1.0, 1.0);
    if move_x != 0.0 {
        let target = move_x * params.max_run_speed;
        let reversing = body.velocity.x * move_x < 0.0;
        let rate = if reversing {
            params.run_decel
        } else {
            params.run_accel
        };
        body.velocity.x = approach(body.velocity.x, target, rate);
    } else {
        body.velocity.x = approach(body.velocity.x, 0.0, params.run_decel);
    }
    if params.max_run_speed >= 0.0 && body.velocity.x.abs() > params.max_run_speed {
        body.velocity.x = body.velocity.x.signum() * params.max_run_speed;
    }
    if in_honey {
        body.velocity.x *= params.honey_drag;
    }

    // Jump initiation and variable-height hold.
    let mut jumped_now = false;
    if body.on_ground && input.jump_pressed {
        body.velocity.y = -params.jump_speed;
        body.jump_ticks_remaining = params.jump_hold_ticks;
        body.on_ground = false;
        jumped_now = true;
    }

    if !jumped_now {
        let holding_jump =
            input.jump && !body.on_ground && body.velocity.y < 0.0 && body.jump_ticks_remaining > 0;
        let gravity = if holding_jump {
            body.jump_ticks_remaining = body.jump_ticks_remaining.saturating_sub(1);
            0.0
        } else {
            if !input.jump {
                body.jump_ticks_remaining = 0;
            }
            if in_liquid {
                params.water_gravity
            } else {
                params.gravity
            }
        };
        body.velocity.y += gravity;
        if in_honey {
            body.velocity.y *= params.honey_drag;
        }
        let max_fall = if in_liquid {
            params.water_max_fall
        } else {
            params.max_fall_speed
        };
        if body.velocity.y > max_fall {
            body.velocity.y = max_fall;
        }
    } else if in_honey {
        body.velocity.y *= params.honey_drag;
    }

    let can_step_up = was_on_ground && !jumped_now;
    move_horizontal(body, world, collider, params, can_step_up);
    move_vertical(
        body,
        world,
        collider,
        params,
        input,
        was_on_ground,
        jumped_now,
    );

    let final_contact = liquid_contact(world, body);
    body.wet = final_contact.water;
    body.lava_wet = final_contact.lava;
    body.honey_wet = final_contact.honey;
    body.shimmer_wet = final_contact.shimmer;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::{LiquidKind, Slope, WorldTiles};
    use tr_core::IVec2;

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    fn body_at(x: f32, y: f32, width: f32, height: f32) -> PhysicsBody {
        PhysicsBody {
            position: Vec2::new(x, y),
            velocity: Vec2::ZERO,
            width,
            height,
            ..PhysicsBody::default()
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn defaults_and_default_collider_kinds() {
        let params = PhysicsParams::default();
        assert_eq!(params.gravity, 0.4);
        assert_eq!(params.max_fall_speed, 10.0);
        assert_eq!(params.run_accel, 0.15);
        assert_eq!(params.run_decel, 0.25);
        assert_eq!(params.max_run_speed, 3.0);
        assert_eq!(params.jump_speed, 5.01);
        assert_eq!(params.jump_hold_ticks, 15);
        assert_eq!(params.step_up_height, 16.0);
        assert_eq!(params.water_gravity, 0.2);
        assert_eq!(params.water_max_fall, 5.0);
        assert_eq!(params.honey_drag, 0.5);

        let collider = DefaultTileCollider;
        assert_eq!(collider.collision_kind(tile(1)), TileCollisionKind::Solid);
        assert_eq!(
            collider.collision_kind(tile(19)),
            TileCollisionKind::Platform
        );
        assert_eq!(collider.collision_kind(tile(0)), TileCollisionKind::Solid);
    }

    #[test]
    fn freefall_reaches_terminal_velocity() {
        let world = WorldTiles::new(1, 1);
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(0.0, 0.0, 8.0, 8.0);

        step_body(&mut body, &world, &collider, &params, MoveInput::default());
        assert!(close(body.velocity.y, 0.4));
        assert!(close(body.position.y, 0.4));
        assert!(!body.on_ground);

        for _ in 0..100 {
            step_body(&mut body, &world, &collider, &params, MoveInput::default());
        }
        assert!(close(body.velocity.y, params.max_fall_speed));
        assert!(!body.on_ground);
    }

    #[test]
    fn lands_on_flat_floor_and_stays_grounded() {
        let mut world = WorldTiles::new(4, 4);
        for tx in 0..4 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(8.0, 0.0, 20.0, 42.0);

        for _ in 0..30 {
            step_body(&mut body, &world, &collider, &params, MoveInput::default());
        }
        assert!(close(body.position.y, 48.0 - 42.0));
        assert!(close(body.velocity.y, 0.0));
        assert!(body.on_ground);

        // Jumping leaves the floor and holding extends the ascent.
        let mut short = body;
        let mut long = body;
        for i in 0..20 {
            let start = i == 0;
            step_body(
                &mut short,
                &world,
                &collider,
                &params,
                MoveInput {
                    jump_pressed: start,
                    jump: false,
                    ..MoveInput::default()
                },
            );
            step_body(
                &mut long,
                &world,
                &collider,
                &params,
                MoveInput {
                    jump_pressed: start,
                    jump: true,
                    ..MoveInput::default()
                },
            );
        }
        assert!(long.position.y < short.position.y);
    }

    #[test]
    fn wall_stops_horizontal_motion() {
        let mut world = WorldTiles::new(7, 4);
        for tx in 0..7 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        world.set_tile(IVec2::new(4, 1), tile(1));
        world.set_tile(IVec2::new(4, 2), tile(1));
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(4.0, 48.0 - 42.0, 20.0, 42.0);
        body.on_ground = true;

        for _ in 0..60 {
            step_body(
                &mut body,
                &world,
                &collider,
                &params,
                MoveInput {
                    move_x: 1.0,
                    ..MoveInput::default()
                },
            );
        }
        assert!(close(body.position.x, 64.0 - 20.0));
        assert!(close(body.velocity.x, 0.0));
        assert!(body.hit_wall);
        assert!(body.on_ground);
    }

    #[test]
    fn steps_up_single_block_ledge_but_not_double_wall() {
        let mut world = WorldTiles::new(9, 5);
        for tx in 0..9 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        world.set_tile(IVec2::new(3, 2), tile(1));
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(2.0, 48.0 - 42.0, 20.0, 42.0);
        body.on_ground = true;

        let mut reached_top = false;
        for _ in 0..40 {
            step_body(
                &mut body,
                &world,
                &collider,
                &params,
                MoveInput {
                    move_x: 1.0,
                    ..MoveInput::default()
                },
            );
            if body.position.x > 30.0 && close(body.position.y, 32.0 - 42.0) && body.on_ground {
                reached_top = true;
                break;
            }
        }
        assert!(reached_top);
        assert!(body.position.x > 30.0);
        assert!(close(body.position.y, 32.0 - 42.0));

        // A two-tile wall cannot be stepped up.
        let mut world = WorldTiles::new(9, 5);
        for tx in 0..9 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        world.set_tile(IVec2::new(3, 1), tile(1));
        world.set_tile(IVec2::new(3, 2), tile(1));
        let mut body = body_at(2.0, 48.0 - 42.0, 20.0, 42.0);
        body.on_ground = true;
        for _ in 0..60 {
            step_body(
                &mut body,
                &world,
                &collider,
                &params,
                MoveInput {
                    move_x: 1.0,
                    ..MoveInput::default()
                },
            );
        }
        assert!(close(body.position.x, 48.0 - 20.0));
        assert!(body.hit_wall);
    }

    #[test]
    fn platform_lands_from_above_and_drops_through() {
        let mut world = WorldTiles::new(4, 4);
        world.set_tile(IVec2::new(1, 2), tile(19));
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(18.0, 0.0, 20.0, 20.0);

        for _ in 0..30 {
            step_body(&mut body, &world, &collider, &params, MoveInput::default());
        }
        assert!(body.on_ground);
        assert!(close(body.position.y, 32.0 - 20.0));
        assert!(close(body.velocity.y, 0.0));

        let before = body.position.y;
        step_body(
            &mut body,
            &world,
            &collider,
            &params,
            MoveInput {
                down: true,
                ..MoveInput::default()
            },
        );
        assert!(body.position.y > before);
        assert!(!body.on_ground);

        for _ in 0..10 {
            step_body(
                &mut body,
                &world,
                &collider,
                &params,
                MoveInput {
                    down: true,
                    ..MoveInput::default()
                },
            );
        }
        assert!(body.position.y > 32.0);
    }

    #[test]
    fn half_brick_supports_body_at_half_height() {
        let mut world = WorldTiles::new(3, 4);
        world.set_tile(IVec2::new(1, 2), tile(1));
        world.set_slope(IVec2::new(1, 2), Slope::HalfBrick);
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(18.0, 0.0, 12.0, 20.0);

        for _ in 0..30 {
            step_body(&mut body, &world, &collider, &params, MoveInput::default());
        }
        assert!(body.on_ground);
        assert!(close(body.position.y, 32.0 + 8.0 - 20.0));
    }

    #[test]
    fn bottom_left_slope_walks_downhill() {
        let mut world = WorldTiles::new(5, 4);
        // Floor at y=32, BottomLeft slope from y=32 to y=48, floor at y=48.
        world.set_tile(IVec2::new(0, 2), tile(1));
        world.set_tile(IVec2::new(1, 2), tile(1));
        world.set_slope(IVec2::new(1, 2), Slope::BottomLeft);
        for tx in 2..5 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(2.0, 32.0 - 20.0, 12.0, 20.0);
        body.on_ground = true;

        let mut airborne_ticks = 0;
        for _ in 0..40 {
            step_body(
                &mut body,
                &world,
                &collider,
                &params,
                MoveInput {
                    move_x: 1.0,
                    ..MoveInput::default()
                },
            );
            if !body.on_ground {
                airborne_ticks += 1;
            }
            if body.position.x > 36.0 {
                break;
            }
        }
        assert_eq!(airborne_ticks, 0);
        assert!(body.position.x > 36.0);
        assert!(close(body.position.y, 48.0 - 20.0));
        assert!(body.on_ground);
    }

    #[test]
    fn bottom_right_slope_walks_uphill() {
        let mut world = WorldTiles::new(5, 4);
        // Floor at y=48, BottomRight slope from y=48 up to y=32, floor at y=32.
        for tx in 0..1 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        world.set_tile(IVec2::new(1, 2), tile(1));
        world.set_slope(IVec2::new(1, 2), Slope::BottomRight);
        for tx in 2..5 {
            world.set_tile(IVec2::new(tx, 2), tile(1));
        }
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(2.0, 48.0 - 20.0, 12.0, 20.0);
        body.on_ground = true;

        let mut airborne_ticks = 0;
        for _ in 0..40 {
            step_body(
                &mut body,
                &world,
                &collider,
                &params,
                MoveInput {
                    move_x: 1.0,
                    ..MoveInput::default()
                },
            );
            if !body.on_ground {
                airborne_ticks += 1;
            }
            if body.position.x > 36.0 {
                break;
            }
        }
        assert_eq!(airborne_ticks, 0);
        assert!(body.position.x > 36.0);
        assert!(close(body.position.y, 32.0 - 20.0));
        assert!(body.on_ground);
    }

    #[test]
    fn water_slows_fall_and_sets_flags() {
        let mut world = WorldTiles::new(3, 3);
        for ty in 0..3 {
            for tx in 0..3 {
                world.set_liquid(IVec2::new(tx, ty), LiquidKind::Water, 255);
            }
        }
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(8.0, 8.0, 8.0, 8.0);

        step_body(&mut body, &world, &collider, &params, MoveInput::default());
        assert!(close(body.velocity.y, params.water_gravity));
        assert!(body.wet);
        assert!(!body.lava_wet);
        assert!(!body.honey_wet);
        assert!(!body.shimmer_wet);

        // Terminal velocity in water is clamped to water_max_fall.
        body.velocity.y = 9.0;
        step_body(&mut body, &world, &collider, &params, MoveInput::default());
        assert!(close(body.velocity.y, params.water_max_fall));

        // Honey applies additional drag.
        let mut honey_world = WorldTiles::new(3, 3);
        for ty in 0..3 {
            for tx in 0..3 {
                honey_world.set_liquid(IVec2::new(tx, ty), LiquidKind::Honey, 255);
            }
        }
        let mut honey_body = body_at(8.0, 8.0, 8.0, 8.0);
        step_body(
            &mut honey_body,
            &honey_world,
            &collider,
            &params,
            MoveInput::default(),
        );
        assert!(honey_body.honey_wet);
        assert!(!honey_body.wet);
        assert!(honey_body.velocity.y < body.velocity.y);
    }

    #[test]
    fn water_reduces_horizontal_speed_and_respects_run_params() {
        let mut world = WorldTiles::new(4, 4);
        for tx in 0..4 {
            world.set_tile(IVec2::new(tx, 3), tile(1));
        }
        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        let mut body = body_at(8.0, 48.0 - 42.0, 20.0, 42.0);
        body.on_ground = true;

        step_body(
            &mut body,
            &world,
            &collider,
            &params,
            MoveInput {
                move_x: 1.0,
                ..MoveInput::default()
            },
        );
        assert!(close(body.velocity.x, params.run_accel));

        step_body(&mut body, &world, &collider, &params, MoveInput::default());
        assert!(close(body.velocity.x, 0.0));

        let mut water_world = world.clone();
        for ty in 0..4 {
            water_world.set_liquid(IVec2::new(1, ty), LiquidKind::Water, 255);
            water_world.set_liquid(IVec2::new(2, ty), LiquidKind::Water, 255);
        }
        let mut water_body = body_at(20.0, 48.0 - 42.0, 20.0, 42.0);
        water_body.on_ground = true;
        water_body.velocity.y = 4.5;
        step_body(
            &mut water_body,
            &water_world,
            &collider,
            &params,
            MoveInput::default(),
        );
        assert!(water_body.wet);
        assert!(water_body.velocity.y <= params.water_max_fall + EPS);
    }
}
