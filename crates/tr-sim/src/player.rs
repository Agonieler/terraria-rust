//! Deterministic player controller, tools, mining/placing, and world item drops.

use alloc::vec::Vec;

use crate::combat::{BuffSet, DifficultyMode, PLAYER_HURT_IMMUNITY_TICKS, Vitals};
use crate::framing;
use crate::inventory::{HOTBAR_SLOTS, ItemStack, PlayerInventory};
use crate::physics::{DefaultTileCollider, MoveInput, PhysicsBody, PhysicsParams, step_body};
use crate::tiles::{TILE_SIZE_F32, WorldTiles};
use tr_core::{IVec2, ItemId, TileId, Vec2, WallId};

pub const MAX_WORLD_ITEMS: usize = 400;
pub const TILE_BREAK_THRESHOLD: u16 = 100;
pub const TILE_DAMAGE_DECAY_INTERVAL: u16 = 30;
pub const DASH_DURATION_TICKS: u16 = 12;
pub const DASH_COOLDOWN_TICKS: u16 = 30;
pub const DASH_SPEED: f32 = 9.0;
pub const RESPAWN_TICKS_CLASSIC: u16 = 600;
pub const RESPAWN_TICKS_EXPERT: u16 = 900;
pub const RESPAWN_TICKS_MASTER: u16 = 900;
pub const RESPAWN_TICKS_JOURNEY: u16 = 300;

const DEFAULT_MAX_LIFE: i32 = 100;
const DEFAULT_MAX_MANA: i32 = 20;
const DEFAULT_REACH_X: i32 = 6;
const DEFAULT_REACH_Y: i32 = 6;
const WORLD_ITEM_SIZE: f32 = 12.0;
const ITEM_GRAVITY: f32 = 0.2;
const ITEM_MAX_FALL_SPEED: f32 = 7.0;
const ITEM_GRAB_RANGE: f32 = 64.0;
const ITEM_PICKUP_RADIUS: f32 = 16.0;
const ITEM_MAGNET_SPEED: f32 = 6.0;
const ITEM_MAGNET_ACCEL: f32 = 0.5;
const ITEM_GROUND_FRICTION: f32 = 0.25;
const DEFAULT_PICKUP_DELAY: u16 = 8;
const DEFAULT_NO_GRAB_DELAY: u16 = 8;
const EXTRA_JUMP_SPEED: f32 = 5.01;
const WING_HOVER_SPEED: f32 = -1.2;
const WING_LIFT_ACCEL: f32 = 0.45;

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

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn axis_speed(delta: f32, speed: f32) -> f32 {
    if delta > 0.0 {
        speed
    } else if delta < 0.0 {
        -speed
    } else {
        0.0
    }
}

fn magnet_velocity(current: f32, delta: f32) -> f32 {
    approach(
        current,
        axis_speed(delta, ITEM_MAGNET_SPEED),
        ITEM_MAGNET_ACCEL,
    )
}

fn world_to_tile(point: Vec2) -> IVec2 {
    IVec2::new(
        floor_to_i32(point.x / TILE_SIZE_F32),
        floor_to_i32(point.y / TILE_SIZE_F32),
    )
}

fn tile_center(tile: IVec2) -> Vec2 {
    Vec2::new(
        tile.x as f32 * TILE_SIZE_F32 + TILE_SIZE_F32 * 0.5,
        tile.y as f32 * TILE_SIZE_F32 + TILE_SIZE_F32 * 0.5,
    )
}

/// A dropped item in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WorldItem {
    pub active: bool,
    pub position: Vec2,
    pub velocity: Vec2,
    pub stack: ItemStack,
    pub pickup_delay: u16,
    pub no_grab_delay: u16,
}

/// Fixed-capacity pool of dropped items.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldItemPool {
    pub items: [WorldItem; MAX_WORLD_ITEMS],
}

impl Default for WorldItemPool {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldItemPool {
    pub fn new() -> Self {
        Self {
            items: [WorldItem::default(); MAX_WORLD_ITEMS],
        }
    }

    pub fn active_count(&self) -> usize {
        self.items.iter().filter(|item| item.active).count()
    }

    pub fn spawn(&mut self, position: Vec2, velocity: Vec2, stack: ItemStack) -> bool {
        self.spawn_with_delays(
            position,
            velocity,
            stack,
            DEFAULT_PICKUP_DELAY,
            DEFAULT_NO_GRAB_DELAY,
        )
    }

    pub fn spawn_with_delays(
        &mut self,
        position: Vec2,
        velocity: Vec2,
        stack: ItemStack,
        pickup_delay: u16,
        no_grab_delay: u16,
    ) -> bool {
        if stack.is_empty() || stack.max_stack == 0 {
            return false;
        }
        let Some(slot) = self.items.iter_mut().find(|item| !item.active) else {
            return false;
        };
        slot.active = true;
        slot.position = position;
        slot.velocity = velocity;
        slot.stack = stack;
        slot.pickup_delay = pickup_delay;
        slot.no_grab_delay = no_grab_delay;
        true
    }

    pub fn step(
        &mut self,
        world: &WorldTiles,
        player_center: Vec2,
        inventory: &mut PlayerInventory,
    ) -> u16 {
        let mut picked_up = 0u16;
        for item in &mut self.items {
            if !item.active {
                continue;
            }
            if item.stack.is_empty() {
                item.active = false;
                item.velocity = Vec2::ZERO;
                continue;
            }
            item.pickup_delay = item.pickup_delay.saturating_sub(1);
            item.no_grab_delay = item.no_grab_delay.saturating_sub(1);
            let dx = player_center.x - (item.position.x + WORLD_ITEM_SIZE * 0.5);
            let dy = player_center.y - (item.position.y + WORLD_ITEM_SIZE * 0.5);
            let dist_sq = dx * dx + dy * dy;
            let can_grab = item.pickup_delay == 0 && item.no_grab_delay == 0;
            if can_grab && dist_sq <= ITEM_GRAB_RANGE * ITEM_GRAB_RANGE {
                if dist_sq <= ITEM_PICKUP_RADIUS * ITEM_PICKUP_RADIUS {
                    let before = item.stack.stack;
                    let remainder = inventory.pickup_item(item.stack);
                    let left = remainder.map_or(0, |stack| stack.stack);
                    picked_up = picked_up.saturating_add(before.saturating_sub(left));
                    item.stack = remainder.unwrap_or_default();
                    if item.stack.is_empty() {
                        item.active = false;
                        item.velocity = Vec2::ZERO;
                        continue;
                    }
                } else {
                    item.velocity.x = magnet_velocity(item.velocity.x, dx);
                    item.velocity.y = magnet_velocity(item.velocity.y, dy);
                }
            }
            item.velocity.y = (item.velocity.y + ITEM_GRAVITY).min(ITEM_MAX_FALL_SPEED);
            if item.velocity.x != 0.0 {
                let next_x = item.position.x + item.velocity.x;
                if item_collides(world, next_x, item.position.y) {
                    item.velocity.x = 0.0;
                } else {
                    item.position.x = next_x;
                }
            }
            let next_y = item.position.y + item.velocity.y;
            if !item_collides(world, item.position.x, next_y) {
                item.position.y = next_y;
            } else {
                if item.velocity.y > 0.0 {
                    let row = floor_to_i32((next_y + WORLD_ITEM_SIZE - 1e-3) / TILE_SIZE_F32);
                    let snapped = row as f32 * TILE_SIZE_F32 - WORLD_ITEM_SIZE;
                    if snapped >= item.position.y && !item_collides(world, item.position.x, snapped)
                    {
                        item.position.y = snapped;
                    }
                }
                item.velocity.y = 0.0;
                item.velocity.x = approach(item.velocity.x, 0.0, ITEM_GROUND_FRICTION);
            }
        }
        picked_up
    }
}

fn item_collides(world: &WorldTiles, x: f32, y: f32) -> bool {
    let min_tx = floor_to_i32(x / TILE_SIZE_F32);
    let max_tx = floor_to_i32((x + WORLD_ITEM_SIZE - 1e-3) / TILE_SIZE_F32);
    let min_ty = floor_to_i32(y / TILE_SIZE_F32);
    let max_ty = floor_to_i32((y + WORLD_ITEM_SIZE - 1e-3) / TILE_SIZE_F32);
    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let solid = matches!(
                world.get(IVec2::new(tx, ty)),
                Some(cell) if cell.active.is_some() && !cell.actuated
            );
            if solid {
                return true;
            }
        }
    }
    false
}

/// Partial mining progress per tile with time decay.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileDamageGrid {
    hits: Vec<(IVec2, u16)>,
    decay_timer: u16,
}

impl TileDamageGrid {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn hits(&self, pos: IVec2) -> u16 {
        self.hits
            .iter()
            .find(|(p, _)| *p == pos)
            .map(|(_, value)| *value)
            .unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }

    /// Apply mining damage, returning `true` when the tile breaks.
    pub fn damage(&mut self, pos: IVec2, power: u16) -> bool {
        if power == 0 {
            return false;
        }
        if let Some(index) = self.hits.iter().position(|(p, _)| *p == pos) {
            let total = self.hits[index].1.saturating_add(power);
            if total >= TILE_BREAK_THRESHOLD {
                self.hits.remove(index);
                true
            } else {
                self.hits[index].1 = total;
                false
            }
        } else if power >= TILE_BREAK_THRESHOLD {
            true
        } else {
            self.hits.push((pos, power));
            false
        }
    }

    pub fn tick(&mut self) {
        if self.hits.is_empty() {
            self.decay_timer = 0;
            return;
        }
        self.decay_timer = self.decay_timer.saturating_add(1);
        if self.decay_timer >= TILE_DAMAGE_DECAY_INTERVAL {
            self.decay_timer = 0;
            for (_, value) in &mut self.hits {
                *value = value.saturating_sub(1);
            }
            self.hits.retain(|(_, value)| *value > 0);
        }
    }

    pub fn clear(&mut self) {
        self.hits.clear();
        self.decay_timer = 0;
    }
}

/// Movement capabilities and reach of a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MovementAbilities {
    pub extra_jumps: u8,
    pub remaining_extra_jumps: u8,
    pub wing_flight_ticks: u16,
    pub wing_max_ticks: u16,
    pub dash_cooldown: u16,
    pub dash_timer: u16,
    pub facing: i8,
    pub reach_x: i32,
    pub reach_y: i32,
}

impl Default for MovementAbilities {
    fn default() -> Self {
        Self {
            extra_jumps: 1,
            remaining_extra_jumps: 1,
            wing_flight_ticks: 0,
            wing_max_ticks: 0,
            dash_cooldown: 0,
            dash_timer: 0,
            facing: 1,
            reach_x: DEFAULT_REACH_X,
            reach_y: DEFAULT_REACH_Y,
        }
    }
}

/// Per-tick player input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerAction {
    pub r#move: MoveInput,
    pub aim_world: Vec2,
    pub use_primary: bool,
    pub use_just_pressed: bool,
    pub select_hotbar: Option<u8>,
    pub quick_heal: bool,
    pub quick_mana: bool,
    pub grapple: bool,
    pub dash_dir: i8,
}

/// Tool properties used for one player tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToolSpec {
    pub pick_power: u16,
    pub axe_power: u16,
    pub hammer_power: u16,
    pub place_tile: Option<TileId>,
    pub place_wall: Option<WallId>,
    pub use_time: u16,
    pub damage: i32,
    pub heal_life: i32,
    pub heal_mana: i32,
}

/// Events produced by one [`Player::step`] call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerTickEvents {
    pub died: bool,
    pub respawned: bool,
    pub mined_tile: Option<IVec2>,
    pub placed_tile: Option<IVec2>,
    pub placed_wall: Option<IVec2>,
    pub picked_up_items: u16,
    pub healed_life: i32,
    pub healed_mana: i32,
    pub jumped: bool,
    pub dashed: bool,
    pub tool_used: bool,
}

/// Complete deterministic player state.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub body: PhysicsBody,
    pub inventory: PlayerInventory,
    pub vitals: Vitals,
    pub buffs: BuffSet,
    pub abilities: MovementAbilities,
    pub spawn_tile: IVec2,
    pub alive: bool,
    pub respawn_timer: u16,
    pub use_cooldown: u16,
    pub immune_ticks: u16,
    pub tile_damage: TileDamageGrid,
}

impl Player {
    pub fn new(spawn_tile: IVec2) -> Self {
        let body = PhysicsBody::default();
        let position = Self::spawn_position(spawn_tile, body.width, body.height);
        Self {
            body: PhysicsBody { position, ..body },
            inventory: PlayerInventory::new(),
            vitals: Vitals::new(DEFAULT_MAX_LIFE, DEFAULT_MAX_MANA),
            buffs: BuffSet::new(),
            abilities: MovementAbilities::default(),
            spawn_tile,
            alive: true,
            respawn_timer: 0,
            use_cooldown: 0,
            immune_ticks: 0,
            tile_damage: TileDamageGrid::new(),
        }
    }

    fn spawn_position(spawn_tile: IVec2, width: f32, height: f32) -> Vec2 {
        Vec2::new(
            spawn_tile.x as f32 * TILE_SIZE_F32 + (TILE_SIZE_F32 - width) * 0.5,
            (spawn_tile.y as f32 + 1.0) * TILE_SIZE_F32 - height,
        )
    }

    pub fn take_damage(&mut self, amount: i32, difficulty: DifficultyMode) -> i32 {
        if !self.alive || amount <= 0 || self.immune_ticks > 0 {
            return 0;
        }
        let before = self.vitals.life.max(0);
        let applied = amount.min(before);
        self.vitals.life = before - applied;
        self.immune_ticks = PLAYER_HURT_IMMUNITY_TICKS;
        if self.vitals.life <= 0 {
            self.die(difficulty);
        }
        applied
    }

    pub fn can_reach_tile(&self, target: IVec2) -> bool {
        let center = Vec2::new(
            self.body.position.x + self.body.width * 0.5,
            self.body.position.y + self.body.height * 0.5,
        );
        let tile = world_to_tile(center);
        let dx = (i64::from(target.x) - i64::from(tile.x)).abs();
        let dy = (i64::from(target.y) - i64::from(tile.y)).abs();
        dx <= i64::from(self.abilities.reach_x.max(0))
            && dy <= i64::from(self.abilities.reach_y.max(0))
    }

    /// Advance the player by one deterministic tick.
    pub fn step(
        &mut self,
        world: &mut WorldTiles,
        items: &mut WorldItemPool,
        action: PlayerAction,
        held_tool: ToolSpec,
        difficulty: DifficultyMode,
    ) -> PlayerTickEvents {
        let mut events = PlayerTickEvents::default();
        self.immune_ticks = self.immune_ticks.saturating_sub(1);
        self.use_cooldown = self.use_cooldown.saturating_sub(1);
        self.abilities.dash_cooldown = self.abilities.dash_cooldown.saturating_sub(1);
        self.tile_damage.tick();
        if !self.alive {
            self.respawn_timer = self.respawn_timer.saturating_sub(1);
            if self.respawn_timer == 0 {
                self.respawn();
                events.respawned = true;
            }
            return events;
        }
        if self.vitals.life <= 0 {
            self.die(difficulty);
            events.died = true;
            return events;
        }
        if let Some(slot) = action.select_hotbar {
            self.inventory.select_hotbar(usize::from(slot));
        }
        if action.quick_heal {
            let amount = held_tool
                .heal_life
                .max(0)
                .min(self.vitals.max_life - self.vitals.life);
            if amount > 0 {
                self.vitals.life += amount;
                events.healed_life = amount;
            }
        }
        if action.quick_mana {
            let amount = held_tool
                .heal_mana
                .max(0)
                .min(self.vitals.max_mana - self.vitals.mana);
            if amount > 0 {
                self.vitals.mana += amount;
                events.healed_mana = amount;
            }
        }
        if self.body.on_ground {
            self.abilities.remaining_extra_jumps = self.abilities.extra_jumps;
            self.abilities.wing_flight_ticks = 0;
        }
        let mut input = action.r#move;
        if input.move_x != 0.0 {
            self.abilities.facing = if input.move_x < 0.0 { -1 } else { 1 };
        }
        let grounded_jump = self.body.on_ground && input.jump_pressed;
        let mut used_extra_jump = false;
        if !grounded_jump
            && input.jump_pressed
            && !self.body.on_ground
            && self.abilities.remaining_extra_jumps > 0
        {
            self.body.velocity.y = -EXTRA_JUMP_SPEED;
            self.body.jump_ticks_remaining = PhysicsParams::default().jump_hold_ticks;
            self.body.on_ground = false;
            self.abilities.remaining_extra_jumps -= 1;
            used_extra_jump = true;
            events.jumped = true;
        }
        let dash_dir = action.dash_dir.clamp(-1, 1);
        if dash_dir != 0 && self.abilities.dash_timer == 0 && self.abilities.dash_cooldown == 0 {
            self.abilities.dash_timer = DASH_DURATION_TICKS;
            self.abilities.dash_cooldown = DASH_COOLDOWN_TICKS;
            self.abilities.facing = dash_dir;
            events.dashed = true;
        }
        let dashing = self.abilities.dash_timer > 0;
        let mut params = PhysicsParams::default();
        if dashing {
            input.move_x = if self.abilities.facing < 0 { -1.0 } else { 1.0 };
            params.max_run_speed = DASH_SPEED;
            params.run_accel = DASH_SPEED;
            params.run_decel = DASH_SPEED;
        }
        let wing_available = self.abilities.wing_max_ticks > 0
            && self.abilities.wing_flight_ticks < self.abilities.wing_max_ticks;
        if !self.body.on_ground
            && !grounded_jump
            && !used_extra_jump
            && input.jump
            && wing_available
        {
            params.gravity = 0.0;
            self.body.jump_ticks_remaining = 0;
            self.body.velocity.y =
                approach(self.body.velocity.y, WING_HOVER_SPEED, WING_LIFT_ACCEL);
            self.abilities.wing_flight_ticks = self.abilities.wing_flight_ticks.saturating_add(1);
        }
        step_body(&mut self.body, world, &DefaultTileCollider, &params, input);
        if dashing {
            self.abilities.dash_timer = self.abilities.dash_timer.saturating_sub(1);
        }
        if self.body.on_ground {
            self.abilities.remaining_extra_jumps = self.abilities.extra_jumps;
            self.abilities.wing_flight_ticks = 0;
        }
        if (action.use_primary || action.use_just_pressed) && self.use_cooldown == 0 {
            self.use_tool(world, items, action.aim_world, &held_tool, &mut events);
        }
        let moving = action.r#move.move_x != 0.0
            || self.body.velocity.x.abs() > 0.05
            || self.body.velocity.y.abs() > 0.05;
        self.vitals.step_regen(moving, &self.buffs);
        self.buffs.tick_all();
        if self.vitals.life <= 0 {
            self.die(difficulty);
            events.died = true;
            return events;
        }
        let center = Vec2::new(
            self.body.position.x + self.body.width * 0.5,
            self.body.position.y + self.body.height * 0.5,
        );
        events.picked_up_items = items.step(world, center, &mut self.inventory);
        events
    }

    fn use_tool(
        &mut self,
        world: &mut WorldTiles,
        items: &mut WorldItemPool,
        aim_world: Vec2,
        tool: &ToolSpec,
        events: &mut PlayerTickEvents,
    ) {
        let target = world_to_tile(aim_world);
        if !self.can_reach_tile(target) || !world.in_bounds(target) {
            return;
        }
        let Some(cell) = world.get(target) else {
            return;
        };
        let (active, wall) = (cell.active, cell.wall);
        if let Some(tile_id) = active {
            let power = tool.pick_power.max(tool.axe_power).max(tool.hammer_power);
            if power == 0 {
                return;
            }
            self.use_cooldown = tool.use_time.max(1);
            events.tool_used = true;
            if !self.tile_damage.damage(target, power) {
                return;
            }
            world.clear_tile(target);
            framing::reframe_with_neighbors(world, target);
            let center = tile_center(target);
            let position = Vec2::new(
                center.x - WORLD_ITEM_SIZE * 0.5,
                center.y - WORLD_ITEM_SIZE * 0.5,
            );
            let stack = ItemStack::new(ItemId::new(tile_id.get()).unwrap_or(ItemId::MIN), 1, 999);
            let velocity = Vec2::new(self.abilities.facing as f32 * 0.5, -1.0);
            let _ = items.spawn(position, velocity, stack);
            events.mined_tile = Some(target);
            return;
        }
        if let Some(place_tile) = tool.place_tile {
            if self.has_selected_item() && world.set_tile(target, place_tile) {
                framing::reframe_with_neighbors(world, target);
                self.consume_selected_one();
                self.use_cooldown = tool.use_time.max(1);
                events.placed_tile = Some(target);
                events.tool_used = true;
            }
            return;
        }
        if let Some(place_wall) = tool.place_wall
            && wall.is_none()
            && self.has_selected_item()
            && world.set_wall(target, Some(place_wall))
        {
            framing::reframe_with_neighbors(world, target);
            self.consume_selected_one();
            self.use_cooldown = tool.use_time.max(1);
            events.placed_wall = Some(target);
            events.tool_used = true;
        }
    }

    fn selected_slot(&self) -> usize {
        self.inventory.selected_hotbar.min(HOTBAR_SLOTS - 1)
    }

    fn has_selected_item(&self) -> bool {
        self.inventory
            .slots
            .get(self.selected_slot())
            .and_then(Option::as_ref)
            .is_some_and(|stack| !stack.is_empty())
    }

    fn consume_selected_one(&mut self) -> bool {
        let index = self.selected_slot();
        let Some(slot) = self.inventory.slots.get_mut(index) else {
            return false;
        };
        let Some(stack) = slot.as_mut() else {
            return false;
        };
        if stack.stack == 0 {
            *slot = None;
            return false;
        }
        stack.stack -= 1;
        if stack.stack == 0 {
            *slot = None;
        }
        true
    }

    fn die(&mut self, difficulty: DifficultyMode) {
        if !self.alive {
            return;
        }
        self.alive = false;
        self.vitals.life = 0;
        self.body.velocity = Vec2::ZERO;
        self.abilities.dash_timer = 0;
        self.use_cooldown = 0;
        self.respawn_timer = match difficulty {
            DifficultyMode::Classic => RESPAWN_TICKS_CLASSIC,
            DifficultyMode::Expert => RESPAWN_TICKS_EXPERT,
            DifficultyMode::Master => RESPAWN_TICKS_MASTER,
            DifficultyMode::Journey => RESPAWN_TICKS_JOURNEY,
        };
        self.tile_damage.clear();
    }

    fn respawn(&mut self) {
        self.alive = true;
        self.respawn_timer = 0;
        self.vitals.life = self.vitals.max_life;
        self.vitals.mana = self.vitals.max_mana;
        self.vitals.life_regen_counter = 0;
        self.vitals.mana_regen_delay = 0;
        self.vitals.mana_regen_counter = 0;
        self.buffs = BuffSet::new();
        self.immune_ticks = PLAYER_HURT_IMMUNITY_TICKS;
        self.use_cooldown = 0;
        self.body.position =
            Self::spawn_position(self.spawn_tile, self.body.width, self.body.height);
        self.body.velocity = Vec2::ZERO;
        self.body.on_ground = false;
        self.body.jump_ticks_remaining = 0;
        self.abilities.remaining_extra_jumps = self.abilities.extra_jumps;
        self.abilities.wing_flight_ticks = 0;
        self.abilities.dash_timer = 0;
        self.abilities.dash_cooldown = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiles::TILE_SIZE;

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    fn item(id: u16) -> ItemId {
        ItemId::new(id).unwrap()
    }

    fn floor_world(width: usize, height: usize) -> WorldTiles {
        let mut world = WorldTiles::new(width, height);
        for x in 0..width {
            world.set_tile(IVec2::new(x as i32, 5), tile(1));
        }
        world
    }

    fn step(
        player: &mut Player,
        world: &mut WorldTiles,
        items: &mut WorldItemPool,
        action: PlayerAction,
        tool: ToolSpec,
    ) -> PlayerTickEvents {
        player.step(world, items, action, tool, DifficultyMode::Classic)
    }

    fn idle(player: &mut Player, world: &mut WorldTiles, items: &mut WorldItemPool) {
        let _ = step(
            player,
            world,
            items,
            PlayerAction::default(),
            ToolSpec::default(),
        );
    }

    fn settle(player: &mut Player, world: &mut WorldTiles, items: &mut WorldItemPool) {
        for _ in 0..30 {
            idle(player, world, items);
        }
    }

    fn aim_at(pos: IVec2) -> PlayerAction {
        PlayerAction {
            aim_world: tile_center(pos),
            ..PlayerAction::default()
        }
    }

    #[test]
    fn mining_breaks_tile_spawns_item_and_player_picks_it_up() {
        let mut world = floor_world(16, 16);
        let target = IVec2::new(4, 3);
        world.set_tile(target, tile(3));
        let mut items = WorldItemPool::new();
        let mut player = Player::new(IVec2::new(4, 4));
        settle(&mut player, &mut world, &mut items);
        assert!(player.body.on_ground);
        let tool = ToolSpec {
            pick_power: TILE_BREAK_THRESHOLD,
            use_time: 1,
            ..ToolSpec::default()
        };
        let action = PlayerAction {
            use_primary: true,
            ..aim_at(target)
        };
        let events = step(&mut player, &mut world, &mut items, action, tool);
        assert_eq!(events.mined_tile, Some(target));
        assert_eq!(world.get(target).and_then(|cell| cell.active), None);
        assert_eq!(items.active_count(), 1);

        let mut picked = 0u16;
        for _ in 0..120 {
            let events = step(
                &mut player,
                &mut world,
                &mut items,
                PlayerAction::default(),
                ToolSpec::default(),
            );
            picked = picked.saturating_add(events.picked_up_items);
        }
        assert_eq!(items.active_count(), 0);
        assert_eq!(picked, 1);
        assert_eq!(player.inventory.count_item(item(3)), 1);
    }

    #[test]
    fn partial_mining_decays_over_time() {
        let mut grid = TileDamageGrid::new();
        let pos = IVec2::new(2, 3);
        assert!(!grid.damage(pos, 40));
        assert!(!grid.damage(pos, 40));
        assert_eq!(grid.hits(pos), 80);
        for _ in 0..TILE_DAMAGE_DECAY_INTERVAL {
            grid.tick();
        }
        assert_eq!(grid.hits(pos), 79);
        assert!(grid.damage(pos, 40));
        assert!(grid.is_empty());
    }

    #[test]
    fn placing_consumes_item_and_reframes_tile_and_neighbors() {
        let mut world = floor_world(16, 16);
        let neighbor = IVec2::new(3, 3);
        let target = IVec2::new(4, 3);
        world.set_tile(neighbor, tile(7));
        let mut items = WorldItemPool::new();
        let mut player = Player::new(IVec2::new(4, 4));
        settle(&mut player, &mut world, &mut items);
        player.inventory.slots[0] = Some(ItemStack::new(item(42), 2, 999));
        let tool = ToolSpec {
            place_tile: Some(tile(7)),
            use_time: 1,
            ..ToolSpec::default()
        };
        let action = PlayerAction {
            use_just_pressed: true,
            ..aim_at(target)
        };
        let events = step(&mut player, &mut world, &mut items, action, tool);
        assert_eq!(events.placed_tile, Some(target));
        assert_eq!(
            world.get(target).and_then(|cell| cell.active),
            Some(tile(7))
        );
        assert_eq!(player.inventory.count_item(item(42)), 1);
        let (col, row) = framing::terrain_frame_coords(
            framing::NeighborMask::RIGHT,
            framing::frame_variant(neighbor),
        );
        let cell = world.get(neighbor).unwrap();
        assert_eq!(cell.frame_x, col * framing::FRAME_STEP);
        assert_eq!(cell.frame_y, row * framing::FRAME_STEP);
    }

    #[test]
    fn double_jump_dash_and_wing_cooldowns() {
        let mut world = floor_world(40, 16);
        let mut items = WorldItemPool::new();
        let mut player = Player::new(IVec2::new(4, 4));
        settle(&mut player, &mut world, &mut items);
        let tool = ToolSpec::default();
        let jump = PlayerAction {
            r#move: MoveInput {
                jump: true,
                jump_pressed: true,
                ..MoveInput::default()
            },
            ..PlayerAction::default()
        };
        assert!(!step(&mut player, &mut world, &mut items, jump, tool).jumped);
        assert!(step(&mut player, &mut world, &mut items, jump, tool).jumped);
        assert_eq!(player.abilities.remaining_extra_jumps, 0);
        assert!(!step(&mut player, &mut world, &mut items, jump, tool).jumped);
        for _ in 0..120 {
            idle(&mut player, &mut world, &mut items);
        }
        assert!(player.body.on_ground);
        assert_eq!(player.abilities.remaining_extra_jumps, 1);

        let start_x = player.body.position.x;
        let dash = PlayerAction {
            dash_dir: 1,
            ..PlayerAction::default()
        };
        assert!(step(&mut player, &mut world, &mut items, dash, tool).dashed);
        assert!(player.abilities.dash_timer > 0);
        assert!(player.body.position.x > start_x);
        let left = PlayerAction {
            dash_dir: -1,
            ..PlayerAction::default()
        };
        assert!(!step(&mut player, &mut world, &mut items, left, tool).dashed);
        for _ in 0..DASH_COOLDOWN_TICKS {
            idle(&mut player, &mut world, &mut items);
        }
        assert!(step(&mut player, &mut world, &mut items, left, tool).dashed);

        player.abilities.wing_max_ticks = 20;
        player.abilities.extra_jumps = 0;
        player.abilities.remaining_extra_jumps = 0;
        let hold = PlayerAction {
            r#move: MoveInput {
                jump: true,
                ..MoveInput::default()
            },
            ..PlayerAction::default()
        };
        let _ = step(&mut player, &mut world, &mut items, jump, tool);
        let baseline_y = player.body.position.y;
        for _ in 0..5 {
            let _ = step(&mut player, &mut world, &mut items, hold, tool);
        }
        assert!(player.abilities.wing_flight_ticks > 0);
        assert!(player.body.position.y < baseline_y);
    }

    #[test]
    fn death_and_respawn_return_to_spawn_tile() {
        let mut world = floor_world(16, 16);
        let mut items = WorldItemPool::new();
        let spawn_tile = IVec2::new(4, 4);
        let mut player = Player::new(spawn_tile);
        settle(&mut player, &mut world, &mut items);
        let right = PlayerAction {
            r#move: MoveInput {
                move_x: 1.0,
                ..MoveInput::default()
            },
            ..PlayerAction::default()
        };
        for _ in 0..20 {
            let _ = step(
                &mut player,
                &mut world,
                &mut items,
                right,
                ToolSpec::default(),
            );
        }
        let expected = Player::spawn_position(spawn_tile, player.body.width, player.body.height);
        assert!(player.body.position.x - expected.x > 1.0);
        assert_eq!(
            player.take_damage(9999, DifficultyMode::Classic),
            DEFAULT_MAX_LIFE
        );
        assert!(!player.alive);
        assert_eq!(player.respawn_timer, RESPAWN_TICKS_CLASSIC);
        let mut respawned = false;
        for _ in 0..=RESPAWN_TICKS_CLASSIC {
            let events = step(
                &mut player,
                &mut world,
                &mut items,
                PlayerAction::default(),
                ToolSpec::default(),
            );
            if events.respawned {
                respawned = true;
                break;
            }
        }
        assert!(respawned && player.alive);
        assert_eq!(player.vitals.life, player.vitals.max_life);
        assert!((player.body.position.x - expected.x).abs() < 1e-3);
        assert!((player.body.position.y - expected.y).abs() < 1e-3);
    }

    #[test]
    fn out_of_reach_rejects_mining_and_placement() {
        let mut world = floor_world(32, 16);
        let far_block = IVec2::new(20, 3);
        world.set_tile(far_block, tile(2));
        let mut items = WorldItemPool::new();
        let mut player = Player::new(IVec2::new(4, 4));
        settle(&mut player, &mut world, &mut items);
        assert!(!player.can_reach_tile(far_block));
        player.inventory.slots[0] = Some(ItemStack::new(item(9), 3, 999));
        let mine = ToolSpec {
            pick_power: 1000,
            use_time: 1,
            ..ToolSpec::default()
        };
        let action = PlayerAction {
            use_primary: true,
            ..aim_at(far_block)
        };
        let events = step(&mut player, &mut world, &mut items, action, mine);
        assert_eq!(events.mined_tile, None);
        assert_eq!(player.use_cooldown, 0);
        assert_eq!(
            world.get(far_block).and_then(|cell| cell.active),
            Some(tile(2))
        );

        let far_empty = IVec2::new(21, 4);
        let place = ToolSpec {
            place_tile: Some(tile(5)),
            use_time: 1,
            ..ToolSpec::default()
        };
        let action = PlayerAction {
            use_just_pressed: true,
            ..aim_at(far_empty)
        };
        let events = step(&mut player, &mut world, &mut items, action, place);
        assert_eq!(events.placed_tile, None);
        assert_eq!(world.get(far_empty).and_then(|cell| cell.active), None);
        assert_eq!(player.inventory.count_item(item(9)), 3);
    }

    #[test]
    fn quick_heal_mana_wall_placement_and_item_ground_stop() {
        let mut world = floor_world(16, 16);
        let mut items = WorldItemPool::new();
        let ground_y = 5.0 * TILE_SIZE as f32;
        assert!(items.spawn(
            Vec2::new(4.0 * 16.0, ground_y - 60.0),
            Vec2::ZERO,
            ItemStack::new(item(12), 1, 999)
        ));
        let mut inventory = PlayerInventory::new();
        let far_center = Vec2::new(15.0 * 16.0, 2.0 * 16.0);
        for _ in 0..120 {
            let _ = items.step(&world, far_center, &mut inventory);
        }
        let drop = items.items.iter().find(|item| item.active).unwrap();
        assert!((drop.position.y + WORLD_ITEM_SIZE - ground_y).abs() < 1e-3);
        assert_eq!(drop.velocity.y, 0.0);

        let mut player = Player::new(IVec2::new(4, 4));
        settle(&mut player, &mut world, &mut items);
        player.vitals.life = 30;
        player.vitals.mana = 5;
        player.inventory.slots[0] = Some(ItemStack::new(item(20), 1, 999));
        let tool = ToolSpec {
            place_wall: Some(WallId::new(1).unwrap()),
            use_time: 1,
            heal_life: 200,
            heal_mana: 200,
            ..ToolSpec::default()
        };
        let target = IVec2::new(4, 3);
        let action = PlayerAction {
            use_primary: true,
            quick_heal: true,
            quick_mana: true,
            ..aim_at(target)
        };
        let events = step(&mut player, &mut world, &mut items, action, tool);
        assert_eq!(events.placed_wall, Some(target));
        assert_eq!(
            world.get(target).and_then(|cell| cell.wall),
            Some(WallId::new(1).unwrap())
        );
        assert!(player.inventory.slots[0].is_none());
        assert_eq!(player.vitals.life, DEFAULT_MAX_LIFE);
        assert_eq!(player.vitals.mana, DEFAULT_MAX_MANA);
    }
}
