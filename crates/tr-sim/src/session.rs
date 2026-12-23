//! Unified 60 Hz headless game simulation session combining all tr-sim subsystems.
//!
//! A [`GameSession`] owns one mutable world, one local player, the NPC and
//! projectile pools, liquid and lighting state, world events, recipes, and
//! simple chest/sign records. Every [`GameSession::step`] call advances exactly
//! one deterministic 60 Hz tick from an explicit [`SessionInput`].

use alloc::string::String;
use alloc::vec::Vec;
use tr_core::{IVec2, ItemId, ProjId, TileId, Vec2};

use crate::combat::{
    BuffSet, DamageClass, DefenderStats, DifficultyMode, HitRequest, Vitals, resolve_hit,
};
use crate::events::{WorldEventNotice, WorldEvents};
use crate::framing;
use crate::inventory::{ItemStack, PlayerInventory};
use crate::lighting::{DefaultLightEmitter, LightConfig, LightGrid, RgbLight};
use crate::liquids::{LiquidSim, LiquidStepStats};
use crate::npc::{NpcPool, TargetInfo};
use crate::physics::{DefaultTileCollider, MoveInput, PhysicsBody, PhysicsParams, step_body};
use crate::projectile::{
    ProjAiStyle, Projectile, ProjectileHitEvent, ProjectileHitKind, ProjectilePool,
};
use crate::recipes::{CraftingEnvironment, ItemSource, RecipeRegistry};
use crate::tiles::{TILE_SIZE_F32, WorldTiles};
use crate::worldgen::GeneratedWorld;

/// Number of item slots in a standard chest.
pub const CHEST_SLOTS: usize = 40;

/// Maximum number of liquid cells processed per session tick.
pub const MAX_LIQUID_UPDATES_PER_TICK: usize = 4096;

/// Width of the windowed light grid in tiles.
pub const LIGHT_WINDOW_WIDTH: u32 = 64;
/// Height of the windowed light grid in tiles.
pub const LIGHT_WINDOW_HEIGHT: u32 = 48;

/// Horizontal crafting neighborhood radius in tiles.
pub const CRAFT_RADIUS_X: i32 = 4;
/// Vertical crafting neighborhood radius in tiles.
pub const CRAFT_RADIUS_Y: i32 = 4;

/// Respawn delay in ticks after player death.
pub const RESPAWN_DELAY_TICKS: u16 = 300;

const ITEM_TORCH: u16 = 8;
const ITEM_WORK_BENCH: u16 = 36;
const ITEM_COPPER_SHORTSWORD: u16 = 3507;
const ITEM_COPPER_AXE: u16 = 3508;
const ITEM_COPPER_PICKAXE: u16 = 3509;

const STARTER_LIFE: i32 = 100;
const STARTER_MANA: i32 = 20;
const STARTER_TORCHES: u16 = 20;

/// One placed chest with its position, name, and item slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChestData {
    /// Tile coordinate of the chest.
    pub position: IVec2,
    /// Display name shown for the chest.
    pub name: String,
    /// Chest item slots, empty slots represented by `None`.
    pub items: Vec<Option<ItemStack>>,
}

impl ChestData {
    /// Construct an empty named chest at `position`.
    pub fn new(position: IVec2, name: impl Into<String>) -> Self {
        Self {
            position,
            name: name.into(),
            items: alloc::vec![None; CHEST_SLOTS],
        }
    }
}

/// One placed sign with its position and text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignData {
    /// Tile coordinate of the sign.
    pub position: IVec2,
    /// Text displayed by the sign.
    pub text: String,
}

impl SignData {
    /// Construct a sign at `position` with `text`.
    pub fn new(position: IVec2, text: impl Into<String>) -> Self {
        Self {
            position,
            text: text.into(),
        }
    }
}

/// Mutable state for the local player in a [`GameSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPlayer {
    /// Physics body, position, and collision flags.
    pub body: PhysicsBody,
    /// Item inventory and hotbar selection.
    pub inventory: PlayerInventory,
    /// Life, mana, and regeneration counters.
    pub vitals: Vitals,
    /// Active buff timers.
    pub buffs: BuffSet,
    /// Spawn tile coordinate used when creating or respawning the body.
    pub spawn: IVec2,
    /// Whether the player is currently alive and simulated.
    pub alive: bool,
    /// Remaining ticks until respawn while dead.
    pub respawn_timer: u16,
}

/// Explicit commands supplied for one simulation tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SessionInput {
    /// Movement and jump intent forwarded to player physics.
    pub move_input: MoveInput,
    /// Optional tile coordinate to mine this tick.
    pub mine_tile: Option<IVec2>,
    /// Optional `(position, tile_id)` to place this tick.
    pub place_tile: Option<(IVec2, TileId)>,
    /// Optional recipe index to craft this tick.
    pub craft_recipe: Option<usize>,
    /// Optional projectile use as `(projectile_id, aim_or_velocity, damage)`.
    ///
    /// A vector with both components in `-1.0..=1.0` is treated as a direction
    /// scaled to 8 pixels per tick. A vector whose largest component exceeds
    /// 32 pixels is treated as an explicit world-space spawn position with
    /// zero initial velocity. Other finite vectors are used directly as
    /// initial velocity in pixels per tick.
    pub use_projectile: Option<(ProjId, Vec2, i32)>,
}

/// Observable result summary for one simulation tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionTickSummary {
    /// Simulation tick number after this step, starting at one.
    pub tick: u64,
    /// Number of tiles cleared this tick.
    pub tiles_mined: u32,
    /// Number of tiles placed this tick.
    pub tiles_placed: u32,
    /// Crafted `(item_id, count)` when a craft command succeeded.
    pub crafted: Option<(ItemId, u16)>,
    /// World clock, weather, or event notices emitted this tick.
    pub events: Vec<WorldEventNotice>,
    /// Number of active liquid cells examined this tick.
    pub liquid_updates: usize,
    /// Active NPC count at the end of the tick.
    pub active_npcs: usize,
    /// Active projectile count at the end of the tick.
    pub active_projectiles: usize,
}

/// Unified deterministic headless simulation session.
#[derive(Clone, Debug)]
pub struct GameSession {
    /// Number of completed simulation ticks.
    pub tick: u64,
    /// Mutable tile world.
    pub world: WorldTiles,
    /// Nominal surface layer row.
    pub surface_y: i32,
    /// Nominal rock layer row.
    pub rock_y: i32,
    /// Nominal underworld layer row.
    pub underworld_y: i32,
    /// Local player state.
    pub player: SessionPlayer,
    /// Active NPC pool.
    pub npcs: NpcPool,
    /// Active projectile pool.
    pub projectiles: ProjectilePool,
    /// Cellular liquid simulation queue.
    pub liquids: LiquidSim,
    /// Windowed light grid around the player camera.
    pub light: LightGrid,
    /// World clock, weather, and event state.
    pub events: WorldEvents,
    /// Registered crafting recipes.
    pub recipes: RecipeRegistry,
    /// Placed chests.
    pub chests: Vec<ChestData>,
    /// Placed signs.
    pub signs: Vec<SignData>,
    rng_seed: u64,
}

struct InventoryItemSource<'a> {
    inventory: &'a mut PlayerInventory,
}

impl ItemSource for InventoryItemSource<'_> {
    fn count_item(&self, id: ItemId) -> u32 {
        self.inventory.count_item(id)
    }

    fn consume_item(&mut self, id: ItemId, count: u32) -> bool {
        self.inventory.consume_item(id, count)
    }
}

impl GameSession {
    /// Build a session from a generated world, using its spawn point, layers,
    /// starter kit, starter recipes, and initial lighting window.
    pub fn from_generated(generated: GeneratedWorld) -> Self {
        let mut session = Self::from_tiles(
            generated.tiles,
            generated.spawn,
            generated.surface_y,
            generated.rock_y,
            generated.underworld_y,
        );
        session.rng_seed = generated.seed;
        session
    }

    /// Build a session around an existing tile grid and landmark layers.
    pub fn from_tiles(
        world: WorldTiles,
        spawn: IVec2,
        surface_y: i32,
        rock_y: i32,
        underworld_y: i32,
    ) -> Self {
        let body = initial_body(&world, spawn);
        let player = SessionPlayer {
            body,
            inventory: starter_inventory(),
            vitals: Vitals::new(STARTER_LIFE, STARTER_MANA),
            buffs: BuffSet::new(),
            spawn,
            alive: true,
            respawn_timer: 0,
        };
        let mut session = Self {
            tick: 0,
            world,
            surface_y,
            rock_y,
            underworld_y,
            player,
            npcs: NpcPool::new(),
            projectiles: ProjectilePool::new(),
            liquids: LiquidSim::new(),
            light: LightGrid::default(),
            events: WorldEvents::new(),
            recipes: RecipeRegistry::starter_vanilla_recipes(),
            chests: Vec::new(),
            signs: Vec::new(),
            rng_seed: 0,
        };
        session.recompute_light();
        session
    }

    /// Advance the session by one 60 Hz deterministic tick.
    pub fn step(&mut self, input: SessionInput) -> SessionTickSummary {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;

        // 1. Advance world clock, weather, and events.
        let event_notices = self.events.tick(
            1.0,
            self.rng_seed.wrapping_add(tick.wrapping_mul(0x9E37_79B9)),
        );

        // 2. Player physics and world edits.
        self.step_player(input.move_input);
        let mut tiles_mined = 0u32;
        let mut tiles_placed = 0u32;

        if let Some(pos) = input.mine_tile
            && self.mine_tile(pos)
        {
            tiles_mined = 1;
        }
        if let Some((pos, tile)) = input.place_tile
            && self.place_tile(pos, tile)
        {
            tiles_placed = 1;
        }

        // 3. Crafting command.
        let crafted = if let Some(recipe_index) = input.craft_recipe {
            self.craft_recipe(recipe_index)
        } else {
            None
        };

        // 4. Projectile use, NPCs, projectile stepping, and combat hits.
        if let Some((proj_id, aim_or_velocity, damage)) = input.use_projectile {
            self.spawn_player_projectile(proj_id, aim_or_velocity, damage);
        }
        self.step_npcs_and_projectiles();

        // 5. Cellular liquids.
        let liquid_stats: LiquidStepStats = self
            .liquids
            .step(&mut self.world, MAX_LIQUID_UPDATES_PER_TICK);

        // 6. Windowed lighting around the player camera.
        self.recompute_light();

        SessionTickSummary {
            tick,
            tiles_mined,
            tiles_placed,
            crafted,
            events: event_notices,
            liquid_updates: liquid_stats.updates,
            active_npcs: self.npcs.active_count(),
            active_projectiles: self.projectiles.active_count(),
        }
    }

    fn step_player(&mut self, move_input: MoveInput) {
        if !self.player.alive {
            if self.player.respawn_timer > 0 {
                self.player.respawn_timer -= 1;
            }
            if self.player.respawn_timer == 0 {
                self.respawn_player();
            }
            return;
        }

        let params = PhysicsParams::default();
        let collider = DefaultTileCollider;
        step_body(
            &mut self.player.body,
            &self.world,
            &collider,
            &params,
            move_input,
        );
        let moving = move_input.move_x != 0.0 || self.player.body.velocity.x.abs() > 0.01;
        self.player.vitals.step_regen(moving, &self.player.buffs);
        self.player.buffs.tick_all();
        if self.player.vitals.life <= 0 {
            self.player.alive = false;
            self.player.respawn_timer = RESPAWN_DELAY_TICKS;
            self.player.body.velocity = Vec2::ZERO;
        }
    }

    fn respawn_player(&mut self) {
        self.player.alive = true;
        self.player.respawn_timer = 0;
        self.player.body = initial_body(&self.world, self.player.spawn);
        self.player.vitals.life = self.player.vitals.max_life;
        self.player.vitals.life_regen_counter = 0;
        self.player.vitals.mana_regen_delay = 0;
        self.player.vitals.mana_regen_counter = 0;
        self.player.buffs = BuffSet::new();
    }

    fn mine_tile(&mut self, pos: IVec2) -> bool {
        if !self.world.in_bounds(pos) {
            return false;
        }
        let has_tile = self
            .world
            .get(pos)
            .is_some_and(|cell| cell.active.is_some());
        if !has_tile || !self.world.clear_tile(pos) {
            return false;
        }
        framing::reframe_with_neighbors(&mut self.world, pos);
        enqueue_liquid_neighbors(&mut self.liquids, &self.world, pos);
        true
    }

    fn place_tile(&mut self, pos: IVec2, tile: TileId) -> bool {
        if !self.world.in_bounds(pos) {
            return false;
        }
        if self
            .world
            .get(pos)
            .is_some_and(|cell| cell.active.is_some())
        {
            return false;
        }
        if !self.world.set_tile(pos, tile) {
            return false;
        }
        let _ = self.world.clear_liquid(pos);
        framing::reframe_with_neighbors(&mut self.world, pos);
        enqueue_liquid_neighbors(&mut self.liquids, &self.world, pos);
        true
    }

    fn craft_recipe(&mut self, recipe_index: usize) -> Option<(ItemId, u16)> {
        let center = player_tile(&self.player);
        let environment =
            CraftingEnvironment::scan_around(&self.world, center, CRAFT_RADIUS_X, CRAFT_RADIUS_Y);
        let result = {
            let mut source = InventoryItemSource {
                inventory: &mut self.player.inventory,
            };
            self.recipes.craft(recipe_index, &mut source, &environment)
        }?;
        let (item_id, count) = result;
        let stack = ItemStack::new(item_id, count, max_stack_for_item(item_id));
        let _ = self.player.inventory.pickup_item(stack);
        Some((item_id, count))
    }

    fn spawn_player_projectile(&mut self, proj_id: ProjId, aim_or_velocity: Vec2, damage: i32) {
        let center = player_center(&self.player);
        let (position, velocity) = resolve_projectile_spawn(center, aim_or_velocity);
        let mut projectile =
            Projectile::new(proj_id, ProjAiStyle::Bullet, 0, position, velocity, damage);
        projectile.knockback = 4.0;
        projectile.width = 8.0;
        projectile.height = 8.0;
        projectile.penetrate = 1;
        projectile.time_left = 600;
        projectile.tile_collide = true;
        projectile.friendly = true;
        projectile.hostile = false;
        let _ = self.projectiles.spawn(projectile);
    }

    fn step_npcs_and_projectiles(&mut self) {
        let center = player_center(&self.player);
        let targets = [TargetInfo {
            player_index: 0,
            center,
            alive: self.player.alive,
        }];
        let is_day = self.events.day_time;
        self.npcs.step_all(&self.world, &targets, is_day);

        let mut owner_positions = Vec::with_capacity(1 + self.npcs.active_count());
        let mut npc_slots = Vec::with_capacity(self.npcs.active_count());
        owner_positions.push(center);
        for (slot, npc) in self.npcs.slots.iter().enumerate() {
            if npc.active {
                owner_positions.push(npc.center());
                npc_slots.push(slot);
            }
        }

        let hit_events = self.projectiles.step_all(&self.world, &owner_positions);
        for event in hit_events {
            self.resolve_projectile_event(event, &npc_slots);
        }
    }

    fn resolve_projectile_event(&mut self, event: ProjectileHitEvent, npc_slots: &[usize]) {
        let ProjectileHitKind::EntityHit(entity) = event.kind else {
            return;
        };
        if entity == 0 {
            return;
        }
        let Some(&npc_slot) = npc_slots.get(entity - 1) else {
            return;
        };
        let Some(projectile) = self.projectiles.get(event.proj_slot).copied() else {
            return;
        };
        if !projectile.friendly {
            return;
        }
        let Some(npc) = self.npcs.get(npc_slot).copied() else {
            return;
        };
        if !npc.active {
            return;
        }

        let direction = if projectile.velocity.x < 0.0 { -1 } else { 1 };
        let request = HitRequest {
            base_damage: projectile.damage,
            knockback: projectile.knockback,
            crit_chance_pct: 0,
            armor_penetration: 0,
            damage_class: DamageClass::Ranged,
            hit_direction: direction,
            variance_roll: 0.0,
            crit_roll: 100,
        };
        let defender = DefenderStats {
            defense: npc.defense,
            damage_reduction: 0.0,
            knockback_resist: 0.0,
            is_player: false,
            difficulty: DifficultyMode::Classic,
            immune_ticks: 0,
        };
        let Some(hit) = resolve_hit(request, defender) else {
            return;
        };
        self.npcs.apply_damage(npc_slot, hit.final_damage);
        if let Some(npc_mut) = self.npcs.get_mut(npc_slot) {
            npc_mut.velocity.x += hit.knockback_velocity.x;
            npc_mut.velocity.y += hit.knockback_velocity.y;
        }
    }

    fn recompute_light(&mut self) {
        let world_width = self.world.width() as u32;
        let world_height = self.world.height() as u32;
        let width = LIGHT_WINDOW_WIDTH.min(world_width);
        let height = LIGHT_WINDOW_HEIGHT.min(world_height);
        if width == 0 || height == 0 {
            self.light = LightGrid::new(IVec2::new(0, 0), 0, 0);
            return;
        }

        let center = player_tile(&self.player);
        let max_x = (world_width - width) as i32;
        let max_y = (world_height - height) as i32;
        let origin_x = (center.x - width as i32 / 2).clamp(0, max_x);
        let origin_y = (center.y - height as i32 / 2).clamp(0, max_y);

        self.light.origin = IVec2::new(origin_x, origin_y);
        self.light.width = width;
        self.light.height = height;
        let count = (width as usize).saturating_mul(height as usize);
        self.light.values.clear();
        self.light.values.resize(count, RgbLight::BLACK);
        self.light.compute(
            &self.world,
            &DefaultLightEmitter,
            self.sky_color(),
            self.surface_y,
            &LightConfig::default(),
        );
    }

    fn sky_color(&self) -> RgbLight {
        if self.events.blood_moon {
            RgbLight::new([0.42, 0.16, 0.14])
        } else if self.events.day_time {
            RgbLight::new([0.85, 0.88, 0.95])
        } else {
            RgbLight::new([0.08, 0.10, 0.20])
        }
    }
}

fn initial_body(world: &WorldTiles, spawn: IVec2) -> PhysicsBody {
    let defaults = PhysicsBody::default();
    let position = Vec2::new(
        spawn.x as f32 * TILE_SIZE_F32 + (TILE_SIZE_F32 - defaults.width) * 0.5,
        (spawn.y as f32 + 1.0) * TILE_SIZE_F32 - defaults.height,
    );
    let grounded = world
        .get(IVec2::new(spawn.x, spawn.y.saturating_add(1)))
        .is_some_and(|cell| cell.active.is_some() && !cell.actuated);
    PhysicsBody {
        position,
        on_ground: grounded,
        ..defaults
    }
}

fn starter_inventory() -> PlayerInventory {
    let mut inventory = PlayerInventory::new();
    inventory.slots[0] = Some(ItemStack::new(item_id(ITEM_COPPER_PICKAXE), 1, 1));
    inventory.slots[1] = Some(ItemStack::new(item_id(ITEM_COPPER_AXE), 1, 1));
    inventory.slots[2] = Some(ItemStack::new(item_id(ITEM_COPPER_SHORTSWORD), 1, 1));
    inventory.slots[3] = Some(ItemStack::new(item_id(ITEM_TORCH), STARTER_TORCHES, 999));
    inventory.selected_hotbar = 0;
    inventory
}

fn item_id(raw: u16) -> ItemId {
    ItemId::new(raw).expect("starter item ID must be valid for release 329")
}

fn max_stack_for_item(item_id: ItemId) -> u16 {
    match item_id.get() {
        ITEM_COPPER_SHORTSWORD | ITEM_COPPER_AXE | ITEM_COPPER_PICKAXE => 1,
        ITEM_WORK_BENCH => 99,
        _ => 999,
    }
}

fn player_center(player: &SessionPlayer) -> Vec2 {
    Vec2::new(
        player.body.position.x + player.body.width * 0.5,
        player.body.position.y + player.body.height * 0.5,
    )
}

fn player_tile(player: &SessionPlayer) -> IVec2 {
    let center = player_center(player);
    IVec2::new(
        floor_to_i32(center.x / TILE_SIZE_F32),
        floor_to_i32(center.y / TILE_SIZE_F32),
    )
}

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn resolve_projectile_spawn(center: Vec2, vector: Vec2) -> (Vec2, Vec2) {
    let default_position = Vec2::new(center.x - 4.0, center.y - 4.0);
    if !vector.x.is_finite() || !vector.y.is_finite() {
        return (default_position, Vec2::ZERO);
    }
    let max_component = vector.x.abs().max(vector.y.abs());
    if max_component > 32.0 {
        return (vector, Vec2::ZERO);
    }
    if max_component > 0.0 && max_component <= 1.0 {
        return (
            default_position,
            Vec2::new(
                vector.x / max_component * 8.0,
                vector.y / max_component * 8.0,
            ),
        );
    }
    (default_position, vector)
}

fn enqueue_liquid_neighbors(liquids: &mut LiquidSim, world: &WorldTiles, pos: IVec2) {
    const OFFSETS: [IVec2; 5] = [
        IVec2::new(0, 0),
        IVec2::new(0, 1),
        IVec2::new(0, -1),
        IVec2::new(-1, 0),
        IVec2::new(1, 0),
    ];
    for offset in OFFSETS {
        let neighbor = IVec2::new(
            pos.x.saturating_add(offset.x),
            pos.y.saturating_add(offset.y),
        );
        if world
            .get(neighbor)
            .is_some_and(|cell| cell.liquid_kind.is_liquid() && cell.liquid_amount > 0)
        {
            liquids.enqueue(neighbor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npc::{Npc, vanilla_template};
    use crate::worldgen::{EvilKind, WorldGenConfig, WorldSize, generate_world};
    use alloc::vec;
    use tr_core::{NpcId, TileId};

    const WIDTH: u32 = 240;
    const HEIGHT: u32 = 120;
    const ITEM_WOOD: u16 = 9;
    const TILE_TORCH: u16 = 4;

    fn generated_session(seed: u64) -> GameSession {
        let config = WorldGenConfig::new(
            seed,
            WorldSize::Custom {
                width: WIDTH,
                height: HEIGHT,
            },
            EvilKind::Corruption,
        );
        GameSession::from_generated(generate_world(config))
    }

    fn tile(id: u16) -> TileId {
        TileId::new(id).unwrap()
    }

    fn item(id: u16) -> ItemId {
        ItemId::new(id).unwrap()
    }

    fn assert_sessions_equal(a: &GameSession, b: &GameSession) {
        assert_eq!(a.tick, b.tick);
        assert_eq!(a.world, b.world);
        assert_eq!(a.surface_y, b.surface_y);
        assert_eq!(a.rock_y, b.rock_y);
        assert_eq!(a.underworld_y, b.underworld_y);
        assert_eq!(a.player, b.player);
        assert_eq!(a.npcs.slots, b.npcs.slots);
        assert_eq!(a.projectiles.slots, b.projectiles.slots);
        assert_eq!(a.liquids.tick(), b.liquids.tick());
        assert_eq!(a.liquids.pending(), b.liquids.pending());
        assert_eq!(a.liquids.is_idle(), b.liquids.is_idle());
        assert_eq!(a.light, b.light);
        assert_eq!(a.events, b.events);
        assert_eq!(a.recipes.recipes(), b.recipes.recipes());
        assert_eq!(a.recipes.groups(), b.recipes.groups());
        assert_eq!(a.chests, b.chests);
        assert_eq!(a.signs, b.signs);
        assert_eq!(a.rng_seed, b.rng_seed);
    }

    #[test]
    fn generated_session_starts_with_starter_kit_and_lighting() {
        let config = WorldGenConfig::new(
            0x5EED_1234,
            WorldSize::Custom {
                width: WIDTH,
                height: HEIGHT,
            },
            EvilKind::Corruption,
        );
        let generated = generate_world(config);
        let spawn = generated.spawn;
        let session = GameSession::from_generated(generated);

        assert_eq!(session.tick, 0);
        assert_eq!(session.player.spawn, spawn);
        assert!(session.player.alive);
        assert_eq!(session.player.vitals.life, STARTER_LIFE);
        assert_eq!(session.player.vitals.max_life, STARTER_LIFE);
        assert_eq!(session.player.vitals.mana, STARTER_MANA);
        assert_eq!(session.player.inventory.count_item(item(ITEM_TORCH)), 20);
        assert_eq!(
            session
                .player
                .inventory
                .count_item(item(ITEM_COPPER_PICKAXE)),
            1
        );
        assert_eq!(
            session.player.inventory.count_item(item(ITEM_COPPER_AXE)),
            1
        );
        assert_eq!(
            session
                .player
                .inventory
                .count_item(item(ITEM_COPPER_SHORTSWORD)),
            1
        );
        assert!(!session.recipes.is_empty());
        assert!(session.player.body.on_ground);

        assert_eq!(session.light.width, LIGHT_WINDOW_WIDTH);
        assert_eq!(session.light.height, LIGHT_WINDOW_HEIGHT);
        let spawn_tile = IVec2::new(spawn.x, spawn.y);
        assert!(session.light.sample(spawn_tile).max_component() > 0.0);
        assert!(session.chests.is_empty());
        assert!(session.signs.is_empty());
    }

    #[test]
    fn from_tiles_supports_edits_crafting_and_liquid_enqueue() {
        let mut world = WorldTiles::new(20, 14);
        let floor = tile(0);
        for x in 0..20 {
            world.set_tile(IVec2::new(x, 10), floor);
        }
        let spawn = IVec2::new(5, 9);
        let mut session = GameSession::from_tiles(world, spawn, 4, 8, 12);
        assert!(session.player.body.on_ground);

        let stone = tile(1);
        let block_pos = IVec2::new(8, 9);
        let initial_tile_count = session
            .world
            .cells()
            .iter()
            .filter(|cell| cell.active.is_some())
            .count();
        assert!(session.world.set_tile(block_pos, stone));
        let mut summary = session.step(SessionInput {
            mine_tile: Some(block_pos),
            ..SessionInput::default()
        });
        assert_eq!(summary.tick, 1);
        assert_eq!(summary.tiles_mined, 1);
        assert_eq!(session.world.get(block_pos).unwrap().active, None);
        assert_eq!(
            session
                .world
                .cells()
                .iter()
                .filter(|cell| cell.active.is_some())
                .count(),
            initial_tile_count
        );

        let torch_pos = IVec2::new(6, 8);
        summary = session.step(SessionInput {
            place_tile: Some((torch_pos, tile(TILE_TORCH))),
            ..SessionInput::default()
        });
        assert_eq!(summary.tiles_placed, 1);
        assert_eq!(
            session.world.get(torch_pos).unwrap().active,
            Some(tile(TILE_TORCH))
        );

        // Mining clear space next to a liquid enqueues that liquid this tick.
        let water_pos = IVec2::new(5, 8);
        assert!(
            session
                .world
                .set_liquid(water_pos, crate::tiles::LiquidKind::Water, 255)
        );
        session.liquids.enqueue(water_pos);
        let liquid_tick_before = session.liquids.tick();
        summary = session.step(SessionInput::default());
        assert!(summary.liquid_updates > 0);
        assert_eq!(session.liquids.tick(), liquid_tick_before + 1);

        // Crafting needs ingredients; failed crafts leave inventory untouched.
        let wood = item(ITEM_WOOD);
        let work_bench = item(ITEM_WORK_BENCH);
        assert_eq!(session.player.inventory.count_item(wood), 0);
        summary = session.step(SessionInput {
            craft_recipe: Some(0),
            ..SessionInput::default()
        });
        assert_eq!(summary.crafted, None);
        assert_eq!(session.player.inventory.count_item(work_bench), 0);

        let stacks = session
            .player
            .inventory
            .pickup_item(ItemStack::new(wood, 10, 999));
        assert!(stacks.is_none());
        summary = session.step(SessionInput {
            craft_recipe: Some(0),
            ..SessionInput::default()
        });
        assert_eq!(summary.crafted, Some((work_bench, 1)));
        assert_eq!(session.player.inventory.count_item(wood), 0);
        assert_eq!(session.player.inventory.count_item(work_bench), 1);

        // Chest and sign records carry their expected metadata.
        let chest = ChestData::new(IVec2::new(2, 9), String::from("Storage"));
        assert_eq!(chest.items.len(), CHEST_SLOTS);
        let sign = SignData::new(IVec2::new(3, 9), String::from("Spawn"));
        assert_eq!(sign.text, "Spawn");
    }

    #[test]
    fn integration_walking_mining_torch_water_crafting_combat_and_determinism() {
        let seed = 0x1234_5678_9ABC_DEF0;
        let mut first = generated_session(seed);
        let mut second = generated_session(seed);
        assert_sessions_equal(&first, &second);

        let spawn = first.player.spawn;
        let start_x = first.player.body.position.x;

        // Give both sessions identical wood for the work bench recipe.
        let wood = item(ITEM_WOOD);
        assert!(
            first
                .player
                .inventory
                .pickup_item(ItemStack::new(wood, 10, 999))
                .is_none()
        );
        assert!(
            second
                .player
                .inventory
                .pickup_item(ItemStack::new(wood, 10, 999))
                .is_none()
        );

        // Spawn an identical Slime on the right-hand grass clearing.
        let slime_template = vanilla_template(NpcId::new(1).unwrap());
        let slime_pos = Vec2::new(
            (spawn.x + 2) as f32 * TILE_SIZE_F32,
            (spawn.y + 1) as f32 * TILE_SIZE_F32 - slime_template.height,
        );
        assert_eq!(
            first.npcs.spawn(Npc::new(slime_template, slime_pos)),
            Some(0)
        );
        assert_eq!(
            second.npcs.spawn(Npc::new(slime_template, slime_pos)),
            Some(0)
        );

        let mine_pos = IVec2::new(spawn.x - 2, spawn.y + 1);
        let torch_pos = IVec2::new(spawn.x - 2, spawn.y);
        let water_pos = IVec2::new(spawn.x + 1, spawn.y);
        assert!(first.world.get(mine_pos).unwrap().active.is_some());
        assert_eq!(first.world.get(torch_pos).unwrap().active, None);
        assert_eq!(first.world.get(water_pos).unwrap().active, None);
        let torch_light_before = first.light.sample(torch_pos);

        let projectile_id = ProjId::new(1).unwrap();
        let mut summaries_first = Vec::with_capacity(120);
        let mut summaries_second = Vec::with_capacity(120);
        let mut torch_light_after = RgbLight::BLACK;
        let mut max_x = start_x;
        let mut saw_liquid_updates = false;
        let mut saw_combat_damage = false;

        for tick in 1..=120u64 {
            if tick == 13 {
                for session in [&mut first, &mut second] {
                    assert!(session.world.set_liquid(
                        water_pos,
                        crate::tiles::LiquidKind::Water,
                        255
                    ));
                    session.liquids.enqueue(water_pos);
                }
            }

            let move_x = if tick <= 60 { 1.0 } else { -1.0 };
            let mut input = SessionInput {
                move_input: MoveInput {
                    move_x,
                    ..MoveInput::default()
                },
                ..SessionInput::default()
            };
            match tick {
                10 => input.mine_tile = Some(mine_pos),
                12 => input.place_tile = Some((torch_pos, tile(TILE_TORCH))),
                14 => input.craft_recipe = Some(0),
                16 => {
                    input.use_projectile = Some((projectile_id, Vec2::new(8.0, 0.0), 10));
                }
                _ => {}
            }

            let summary_a = first.step(input);
            let summary_b = second.step(input);
            assert_eq!(summary_a, summary_b);
            assert_eq!(summary_a.tick, tick);
            max_x = max_x.max(first.player.body.position.x);

            match tick {
                10 => {
                    assert_eq!(summary_a.tiles_mined, 1);
                    assert_eq!(first.world.get(mine_pos).unwrap().active, None);
                }
                12 => {
                    assert_eq!(summary_a.tiles_placed, 1);
                    assert_eq!(
                        first.world.get(torch_pos).unwrap().active,
                        Some(tile(TILE_TORCH))
                    );
                    torch_light_after = first.light.sample(torch_pos);
                    assert!(
                        torch_light_after.max_component() > torch_light_before.max_component(),
                        "placing a torch should brighten its cell"
                    );
                }
                13 => {
                    assert!(summary_a.liquid_updates > 0);
                    saw_liquid_updates = true;
                }
                14 => {
                    assert_eq!(summary_a.crafted, Some((item(ITEM_WORK_BENCH), 1)));
                    assert_eq!(first.player.inventory.count_item(wood), 0);
                    assert_eq!(first.player.inventory.count_item(item(ITEM_WORK_BENCH)), 1);
                }
                16 => {
                    // The projectile may already hit the Slime on its spawn tick.
                    let slime_hit = first.npcs.get(0).is_some_and(|npc| npc.life < npc.max_life);
                    assert!(summary_a.active_projectiles >= 1 || slime_hit);
                }
                _ => {}
            }

            if tick >= 16 && first.npcs.get(0).is_some_and(|npc| npc.life < npc.max_life) {
                saw_combat_damage = true;
            }

            summaries_first.push(summary_a);
            summaries_second.push(summary_b);
        }

        assert!(max_x > start_x + 5.0, "player should have walked right");
        assert!(torch_light_after.max_component() > torch_light_before.max_component());
        assert!(saw_liquid_updates);
        assert!(saw_combat_damage, "projectile should damage the Slime");
        let slime = first.npcs.get(0).unwrap();
        assert!(slime.life < slime.max_life);
        assert!(first.events.time > 119.0);
        assert_eq!(first.tick, 120);
        assert_eq!(summaries_first, summaries_second);
        assert_sessions_equal(&first, &second);
    }

    #[test]
    fn projectile_aim_target_and_direction_heuristics() {
        let center = Vec2::new(100.0, 100.0);
        assert_eq!(
            resolve_projectile_spawn(center, Vec2::new(1.0, 0.0)),
            (Vec2::new(96.0, 96.0), Vec2::new(8.0, 0.0))
        );
        assert_eq!(
            resolve_projectile_spawn(center, Vec2::new(6.0, -2.0)),
            (Vec2::new(96.0, 96.0), Vec2::new(6.0, -2.0))
        );
        assert_eq!(
            resolve_projectile_spawn(center, Vec2::new(200.0, 100.0)),
            (Vec2::new(200.0, 100.0), Vec2::ZERO)
        );
        assert_eq!(
            resolve_projectile_spawn(center, Vec2::new(f32::NAN, 1.0)),
            (Vec2::new(96.0, 96.0), Vec2::ZERO)
        );
    }

    #[test]
    fn records_and_helpers_stay_consistent() {
        let chest = ChestData::new(IVec2::new(1, 2), String::from("Chest"));
        assert_eq!(chest.position, IVec2::new(1, 2));
        assert_eq!(chest.name, "Chest");
        assert_eq!(chest.items, vec![None; CHEST_SLOTS]);

        let sign = SignData::new(IVec2::new(3, 4), String::from("Hello"));
        assert_eq!(sign.position, IVec2::new(3, 4));
        assert_eq!(sign.text, "Hello");

        let mut world = WorldTiles::new(4, 4);
        world.set_tile(IVec2::new(0, 3), tile(0));
        let player = SessionPlayer {
            body: initial_body(&world, IVec2::new(0, 2)),
            inventory: starter_inventory(),
            vitals: Vitals::new(STARTER_LIFE, STARTER_MANA),
            buffs: BuffSet::new(),
            spawn: IVec2::new(0, 2),
            alive: true,
            respawn_timer: 0,
        };
        assert_eq!(player_tile(&player), IVec2::new(0, 1));
        assert!(player.body.on_ground);
        assert_eq!(max_stack_for_item(item(ITEM_COPPER_PICKAXE)), 1);
        assert_eq!(max_stack_for_item(item(ITEM_WORK_BENCH)), 99);
        assert_eq!(max_stack_for_item(item(ITEM_WOOD)), 999);
    }
}
