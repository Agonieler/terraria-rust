//! Unified 60 Hz headless game simulation session combining all tr-sim subsystems.
//!
//! A [`GameSession`] owns one mutable world, one local player, the NPC and
//! projectile pools, liquid and lighting state, world events, recipes, and
//! simple chest/sign records. Every [`GameSession::step`] call advances exactly
//! one deterministic 60 Hz tick from an explicit [`SessionInput`].

use alloc::string::String;
use alloc::vec::Vec;
use tr_core::{DustId, IVec2, ItemId, NpcId, PrefixId, ProjId, Rect, TileId, Vec2, WallId};

use crate::bosses::{BossEncounter, BossKind, BossPhase, BossProjectileSpawn};
use crate::catalog::{GameCatalog, ItemDef, ProjDef, TileDef, UseStyle};
use crate::combat::{
    BuffSet, DamageClass, DefenderStats, DifficultyMode, HitRequest, Vitals, resolve_hit,
};
use crate::events::{BossProgression, WorldEventNotice, WorldEvents};
use crate::fishing::{
    AnglerQuestState, BobberState, CatchOutcome, FishingConditions, FishingSession,
};
use crate::framing;
use crate::hardmode::{
    self, AltarSmashReport, ClentaminatorSolution, HardmodeConversionReport, HardmodeOreState,
    HardmodeRng,
};
use crate::inventory::{ItemStack, PlayerInventory};
use crate::item_behaviors::{
    BossSummon, ConsumableContext, ConsumableOutcome, PermanentUpgrades, PlayerEquipStats,
    evaluate_equipment, use_consumable_item,
};
use crate::lighting::{
    DefaultLightEmitter, LAVA_LIGHT, LightConfig, LightEmitter, LightGrid, RgbLight, SHIMMER_LIGHT,
    TORCH_LIGHT,
};
use crate::liquids::{LiquidSim, LiquidStepStats};
use crate::loot::{
    self, DOWNED_BRAIN_OF_CTHULHU, DOWNED_EATER_OF_WORLDS, DOWNED_EYE_OF_CTHULHU, DOWNED_GOLEM,
    DOWNED_KING_SLIME, DOWNED_MOON_LORD, DOWNED_PLANTERA, DOWNED_QUEEN_BEE, DOWNED_SKELETRON,
    DOWNED_WALL_OF_FLESH, DropContext, LootDatabase, LootRng, PlayerLuck,
};
use crate::mounts_pets::{
    ActiveMount, FlightState, GrappleState, HookKind, MountId, MountKind, PetSlotState, WingSpec,
};
use crate::npc::{Npc, NpcAiStyle, NpcPool, TargetInfo, vanilla_template};
use crate::npc_dialogue::{
    self, NurseHealQuote, PrefixCategory, ProgressionTier, ReforgeRng, ShopWorldContext,
};
use crate::particles::{CombatTextKind, CombatTextPool, DustPool, GorePool, ParticleRng};
use crate::physics::{
    DefaultTileCollider, MoveInput, PhysicsBody, PhysicsParams, TileCollider, TileCollisionKind,
    step_body,
};
use crate::player::{MAX_WORLD_ITEMS, WorldItemPool};
use crate::player_anim::{AnimUseStyle, PlayerAnimInput, PlayerAnimState};
use crate::projectile::{
    ProjAiStyle, Projectile, ProjectileHitEvent, ProjectileHitKind, ProjectilePool,
};
use crate::recipes::{CraftingEnvironment, ItemSource, RecipeRegistry, VanillaRecipeBook};
use crate::shimmer::{ShimmerOutcome, ShimmerTable, resolve_item_shimmer};
use crate::spawner::{
    BIOME_WINDOW_HALF_HEIGHT, BIOME_WINDOW_HALF_WIDTH, BiomeCounts, BiomeFlags, SpawnConditions,
    SpawnEvent, SpawnModifiers, SpawnTime, SpawnerRng, compute_spawn_budget, find_spawn_tile,
    scan_biomes, select_spawn_npc,
};
use crate::tiles::{LiquidKind, TILE_SIZE_F32, TileCell, WorldTiles};
use crate::town::{
    DefaultHousingClassifier, HousingError, HousingReport, ShopInventory, TownBiome,
    calculate_happiness, validate_housing,
};
use crate::wiring::{WireColor, WireEvent, WiringEngine};
use crate::worldgen::{EvilKind, GeneratedWorld, WorldRng};

/// Alias for the boss encounter identifier used by [`GameSession::spawn_boss`].
pub type BossId = BossKind;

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
const ITEM_PWNHAMMER: u16 = 367;

const STARTER_LIFE: i32 = PermanentUpgrades::BASE_MAX_LIFE;
const STARTER_MANA: i32 = PermanentUpgrades::BASE_MAX_MANA;
const STARTER_TORCHES: u16 = 20;
const WORLD_ITEM_SIZE: f32 = 12.0;
const HARDMODE_SPREAD_INTERVAL: u64 = 60;
const CLENTAMINATOR_RANGE: i32 = 60;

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
    /// Functional armor, accessories and permanent bonuses used by movement and combat.
    pub equip_stats: PlayerEquipStats,
    /// Permanent character upgrades retained across respawns.
    pub upgrades: PermanentUpgrades,
    /// Pose after the latest tick of player physics.
    pub player_anim: PlayerAnimState,
    /// Latest biome scan around the local player.
    pub current_biome: BiomeCounts,
    /// Natural spawn attempts are opt-in for scripted sessions.
    pub auto_spawn_enabled: bool,
    /// Random stream dedicated to spawn locations and NPC selection.
    pub spawner_rng: SpawnerRng,
    /// Tile debris and hit particles.
    pub dust: DustPool,
    /// Fragments from defeated NPCs.
    pub gore: GorePool,
    /// Floating damage and recovery numbers.
    pub combat_text: CombatTextPool,
    /// Particle draws never advance gameplay random streams.
    pub particle_rng: ParticleRng,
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
    /// Ore selections and number of altars smashed in this world.
    pub hardmode_ores: HardmodeOreState,
    /// Dedicated world conversion, ore, and infection stream.
    pub hardmode_rng: HardmodeRng,
    /// Opt in to periodic infection after the Wall of Flesh is defeated.
    pub hardmode_spread_enabled: bool,
    /// Result of the first Hardmode transition witnessed by this session.
    pub last_hardmode_report: Option<HardmodeConversionReport>,
    /// Registered crafting recipes.
    pub recipes: RecipeRegistry,
    /// Placed chests.
    pub chests: Vec<ChestData>,
    /// Placed signs.
    pub signs: Vec<SignData>,
    /// Loaded immutable catalog for data-driven item and tile behavior.
    pub catalog: Option<GameCatalog>,
    /// Dropped items in the world with gravity, merging, magnetism, and pickup.
    pub dropped_items: WorldItemPool,
    /// Wire propagation engine and mechanism registry.
    pub wiring: WiringEngine,
    /// Shimmer transmutation and decrafting table.
    pub shimmer: ShimmerTable,
    /// Active boss encounter, if any.
    pub active_boss: Option<BossEncounter>,
    /// Vanilla 1.4.6.2 loot database.
    pub loot_db: LootDatabase,
    /// Deterministic RNG used for loot rolls.
    pub loot_rng: LootRng,
    /// Active fishing bobber session.
    pub fishing: FishingSession,
    /// Angler daily quest and milestone progress.
    pub angler_quests: AnglerQuestState,
    /// Active mount, if any.
    pub active_mount: Option<ActiveMount>,
    /// Active grappling hook state, if any.
    pub grapple: Option<GrappleState>,
    /// Wings and rocket-boot flight state.
    pub flight: FlightState,
    /// Normal pet and light pet slots.
    pub pets: PetSlotState,
    /// World difficulty mode.
    pub difficulty: DifficultyMode,
    rng_seed: u64,
    evil: EvilKind,
    reforge_rng: ReforgeRng,
    combat_rng: WorldRng,
    spawn_elapsed: u16,
    extra_jumps_used: u8,
    player_immune_ticks: u16,
    item_use_cooldown: u16,
    item_use_duration: u16,
    item_use_style: AnimUseStyle,
    item_aim_angle: f32,
    boss_loot_dropped: bool,
}

impl ItemSource for PlayerInventory {
    fn count_item(&self, id: ItemId) -> u32 {
        PlayerInventory::count_item(self, id)
    }

    fn consume_item(&mut self, id: ItemId, count: u32) -> bool {
        PlayerInventory::consume_item(self, id, count)
    }
}

impl GameSession {
    /// Build a session from a generated world, using its spawn point, layers,
    /// starter kit, starter recipes, and initial lighting window.
    pub fn from_generated(generated: GeneratedWorld) -> Self {
        let mut session = Self::from_seeded_tiles(
            generated.tiles,
            generated.spawn,
            generated.surface_y,
            generated.rock_y,
            generated.underworld_y,
            generated.seed,
        );
        session.evil = generated.evil;
        session.fishing = FishingSession::new(
            FishingConditions::default(),
            generated.seed ^ 0x0046_4953_4849_4E47,
        );
        session
    }

    /// Build a session around an existing tile grid and landmark layers.
    /// Without generation metadata the Hardmode evil defaults to Corruption.
    pub fn from_tiles(
        world: WorldTiles,
        spawn: IVec2,
        surface_y: i32,
        rock_y: i32,
        underworld_y: i32,
    ) -> Self {
        Self::from_seeded_tiles(world, spawn, surface_y, rock_y, underworld_y, 0)
    }

    fn from_seeded_tiles(
        world: WorldTiles,
        spawn: IVec2,
        surface_y: i32,
        rock_y: i32,
        underworld_y: i32,
        seed: u64,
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
            current_biome: scan_biomes(&world, player_tile(&player)),
            auto_spawn_enabled: false,
            spawner_rng: SpawnerRng::new(seed ^ 0x0053_5041_574e),
            equip_stats: PlayerEquipStats::default(),
            upgrades: PermanentUpgrades::default(),
            player_anim: PlayerAnimState::new(),
            dust: DustPool::new(),
            gore: GorePool::new(),
            combat_text: CombatTextPool::new(),
            particle_rng: ParticleRng::new(seed ^ 0x4455_5354),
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
            hardmode_ores: HardmodeOreState::new(),
            hardmode_rng: HardmodeRng::new(seed ^ 0x4841_5244_4d4f_4445),
            hardmode_spread_enabled: false,
            last_hardmode_report: None,
            recipes: RecipeRegistry::starter_vanilla_recipes(),
            chests: Vec::new(),
            signs: Vec::new(),
            catalog: None,
            dropped_items: WorldItemPool::new(),
            wiring: WiringEngine::new(),
            shimmer: ShimmerTable::vanilla_defaults(),
            active_boss: None,
            loot_db: LootDatabase::vanilla_1_4_6(),
            loot_rng: LootRng::new(seed),
            fishing: FishingSession::new(FishingConditions::default(), 0),
            angler_quests: AnglerQuestState::new(),
            active_mount: None,
            grapple: None,
            flight: FlightState::default(),
            pets: PetSlotState::new(),
            difficulty: DifficultyMode::Classic,
            rng_seed: seed,
            evil: EvilKind::Corruption,
            reforge_rng: ReforgeRng::new(seed ^ 0x0052_4546_4f52_4745),
            combat_rng: WorldRng::new(seed ^ 0x434f_4d42_4154),
            spawn_elapsed: 0,
            extra_jumps_used: 0,
            player_immune_ticks: 0,
            item_use_cooldown: 0,
            item_use_duration: 0,
            item_use_style: AnimUseStyle::None,
            item_aim_angle: 0.0,
            boss_loot_dropped: false,
        };
        session.recompute_light();
        session
    }

    /// Rescan immediately, for example after a teleport or a large world edit.
    pub fn refresh_biome(&mut self) -> BiomeCounts {
        self.current_biome = scan_biomes(&self.world, player_tile(&self.player));
        self.current_biome
    }

    /// Enable natural spawning or cancel pending attempts without removing existing NPCs.
    pub fn set_auto_spawn(&mut self, enabled: bool) {
        if self.auto_spawn_enabled != enabled {
            self.auto_spawn_enabled = enabled;
            self.spawn_elapsed = 0;
            if enabled {
                self.refresh_biome();
            }
        }
    }

    fn step_spawner(&mut self) {
        if !self.auto_spawn_enabled || !self.player.alive {
            return;
        }
        let center = player_center(&self.player);
        let mut nearby = 0;
        let mut modifiers = SpawnModifiers {
            night: !self.events.day_time,
            blood_moon: self.events.blood_moon,
            eclipse: self.events.solar_eclipse,
            invasion: self.events.invasion.is_active(),
            ..SpawnModifiers::default()
        };
        for npc in self.npcs.slots.iter().filter(|npc| npc.active) {
            let delta = npc.center() - center;
            if delta.x.abs() > BIOME_WINDOW_HALF_WIDTH as f32 * TILE_SIZE_F32
                || delta.y.abs() > BIOME_WINDOW_HALF_HEIGHT as f32 * TILE_SIZE_F32
            {
                continue;
            }
            if npc.ai_style == NpcAiStyle::TownNpc {
                modifiers.town_npcs += 1;
            } else {
                nearby += 1;
            }
        }
        let budget = compute_spawn_budget(self.current_biome.depth, &modifiers);
        self.spawn_elapsed += 1;
        if f32::from(self.spawn_elapsed) < budget.spawn_interval_ticks {
            return;
        }
        self.spawn_elapsed = 0;
        if nearby >= budget.max_spawns {
            return;
        }
        // Draw the location first. A failed search never rolls an NPC type.
        let Some(tile) = find_spawn_tile(
            &self.world,
            player_tile(&self.player),
            &mut self.spawner_rng,
        ) else {
            return;
        };
        let conditions = SpawnConditions {
            time: if modifiers.night {
                SpawnTime::Night
            } else {
                SpawnTime::Day
            },
            hardmode: self.events.progression.is_hardmode(),
            event: if modifiers.blood_moon {
                SpawnEvent::BloodMoon
            } else if modifiers.eclipse {
                SpawnEvent::Eclipse
            } else if modifiers.invasion {
                SpawnEvent::Invasion
            } else {
                SpawnEvent::None
            },
            critters_only: budget.critter_only,
            ..SpawnConditions::from_biome_counts(&self.current_biome)
        };
        let Some(candidate) = select_spawn_npc(&conditions, &mut self.spawner_rng) else {
            return;
        };
        let mut template = vanilla_template(candidate.npc_id);
        if candidate.is_critter {
            template.friendly = true;
            template.damage = 0;
        }
        // The finder returns the bottom-left air cell of a two-tile-wide pocket.
        let position = Vec2::new(
            (tile.x + 1) as f32 * TILE_SIZE_F32 - template.width * 0.5,
            (tile.y + 1) as f32 * TILE_SIZE_F32 - template.height,
        );
        self.npcs.spawn(Npc::new(template, position));
    }

    /// Rebuild bonuses from functional slots only. Repeating this never refills
    /// life, mana or spent midair jumps.
    pub fn recompute_equipment(&mut self) {
        let stats = self.evaluated_equipment();
        // A SessionPlayer imported from a save already has its own maxima.
        // Apply only the change in bonuses so those values survive each tick.
        let vitals = &mut self.player.vitals;
        vitals.max_life += stats.max_life_bonus - self.equip_stats.max_life_bonus;
        vitals.max_mana += stats.max_mana_bonus - self.equip_stats.max_mana_bonus;
        vitals.life = vitals.life.min(vitals.max_life);
        vitals.mana = vitals.mana.min(vitals.max_mana);
        self.equip_stats = stats;
    }

    fn evaluated_equipment(&self) -> PlayerEquipStats {
        let inventory = &self.player.inventory;
        let equipped = |slot: Option<ItemStack>| {
            slot.filter(|stack| !stack.is_empty())
                .map(|stack| stack.item_id)
        };
        let mut stats = evaluate_equipment(
            inventory.armor.map(equipped),
            &inventory.accessories.map(equipped),
        );
        stats.apply_upgrades(&self.upgrades);
        stats
    }

    /// Apply a supported consumable from the inventory. Missing items return
    /// `NotConsumable`; dead players and overlapping summons return `NotReady`.
    pub fn use_consumable(&mut self, item_id: ItemId) -> ConsumableOutcome {
        if !self.player.alive {
            return ConsumableOutcome::NotReady;
        }
        if self.player.inventory.count_item(item_id) == 0 {
            return ConsumableOutcome::NotConsumable;
        }
        self.recompute_equipment();
        let biome = self.refresh_biome();
        let context = ConsumableContext {
            is_day: self.events.day_time,
            in_corruption: biome.has(BiomeFlags::CORRUPTION),
            in_crimson: biome.has(BiomeFlags::CRIMSON),
            in_jungle: biome.has(BiomeFlags::JUNGLE),
            in_temple: biome.has(BiomeFlags::LIHZAHRD),
            hardmode: self.events.progression.is_hardmode(),
            has_philosopher_stone: self.equip_stats.has_philosophers_stone,
        };
        let before = self.player.vitals;
        let upgrades = self.upgrades;
        let outcome = use_consumable_item(
            item_id,
            &mut self.player.vitals,
            &mut self.player.buffs,
            &mut self.upgrades,
            &context,
        );
        if outcome.is_failure() {
            return outcome;
        }
        if let ConsumableOutcome::Summoned(summon) = outcome
            && !self.spawn_boss(summoned_boss(summon))
        {
            return ConsumableOutcome::NotReady;
        }
        // No effect above changes inventory, so the prechecked stack is still available.
        self.player.inventory.consume_item(item_id, 1);
        if self.upgrades != upgrades {
            // use_consumable_item already applied the upgrade to the live vitals.
            self.equip_stats = self.evaluated_equipment();
        }
        // Direct consumption uses the starter potion timing. The effect's own
        // validation (including sickness) remains independent of the pose.
        let style =
            if self.upgrades != upgrades || matches!(outcome, ConsumableOutcome::Summoned(_)) {
                AnimUseStyle::HoldUp
            } else {
                AnimUseStyle::Drink
            };
        let angle = if self.player_anim.facing_right {
            0.0
        } else {
            core::f32::consts::PI
        };
        self.begin_item_use(style, angle, 17);
        self.record_vitals_change(before);
        outcome
    }

    /// Attach a loaded catalog and return the updated session.
    pub fn with_catalog(mut self, catalog: GameCatalog) -> Self {
        self.catalog = Some(catalog);
        self
    }

    /// Attach or replace the loaded catalog on an existing session.
    pub fn set_catalog(&mut self, catalog: GameCatalog) {
        self.catalog = Some(catalog);
    }

    /// Borrow the currently loaded catalog, if any.
    pub fn catalog(&self) -> Option<&GameCatalog> {
        self.catalog.as_ref()
    }

    /// Trigger a wire pulse from `origin` for `color`, returning emitted events.
    pub fn trigger_wire(&mut self, origin: IVec2, color: WireColor) -> Vec<WireEvent> {
        self.wiring
            .trip_wire(&mut self.world, origin, color, self.tick)
    }

    /// Validate Terraria-style town NPC housing at `tile`.
    ///
    /// Successful reports carry the flooded interior and home tile. Failures
    /// are represented as an invalid report; use [`HousingReport::is_ok`],
    /// [`HousingReport::unwrap`], or [`HousingReport::err`] to inspect them.
    pub fn check_housing(&self, tile: IVec2) -> HousingReport {
        match validate_housing(&self.world, tile, &DefaultHousingClassifier::new()) {
            Ok(report) => report,
            Err(error) => housing_error_report(error, tile),
        }
    }

    /// Total carried coins, including stacks outside the dedicated coin slots.
    pub fn player_copper_balance(&self) -> u64 {
        self.player
            .inventory
            .slots
            .iter()
            .flatten()
            .map(|stack| {
                let copper = match stack.item_id {
                    loot::ITEM_COPPER_COIN => 1,
                    loot::ITEM_SILVER_COIN => 100,
                    loot::ITEM_GOLD_COIN => 10_000,
                    loot::ITEM_PLATINUM_COIN => 1_000_000,
                    _ => 0,
                };
                copper * u64::from(stack.stack)
            })
            .sum()
    }

    // Stage change in a copy so a full purse never loses a partial payment.
    fn set_player_copper(&mut self, balance: u64) -> bool {
        let mut inventory = self.player.inventory.clone();
        // Bound the allocation in split_coins even for an arbitrary u64 grant.
        let capacity = inventory.slots.len() as u64 * u64::from(loot::COIN_MAX_STACK) * 1_000_000;
        if balance > capacity {
            return false;
        }
        for slot in &mut inventory.slots {
            if slot.is_some_and(|stack| stack.is_coin()) {
                *slot = None;
            }
        }
        for stack in loot::split_coins(balance) {
            if inventory.pickup_item(stack).is_some() {
                return false;
            }
        }
        self.player.inventory = inventory;
        true
    }

    /// Pay exactly, leaving inventory unchanged if funds or room for change run out.
    pub fn spend_player_copper(&mut self, cost: u64) -> bool {
        cost == 0
            || self
                .player_copper_balance()
                .checked_sub(cost)
                .is_some_and(|balance| self.set_player_copper(balance))
    }

    /// Consolidate coins and credit the full amount if it fits in the inventory.
    pub fn give_player_copper(&mut self, amount: u64) {
        if amount > 0
            && let Some(balance) = self.player_copper_balance().checked_add(amount)
        {
            self.set_player_copper(balance);
        }
    }

    /// Current stock with happiness already included in the listed prices.
    pub fn open_npc_shop(
        &self,
        npc_id: NpcId,
        biome: TownBiome,
        neighbors: &[NpcId],
    ) -> ShopInventory {
        let progression = self.events.progression;
        let mult = calculate_happiness(npc_id, biome, neighbors).price_multiplier;
        let context =
            ShopWorldContext::new(biome, self.events.day_time, progression.is_hardmode(), mult)
                .with_blood_moon(self.events.blood_moon)
                .with_plantera_defeated(progression.contains(BossProgression::PLANTERA))
                .with_golem_defeated(progression.contains(BossProgression::GOLEM));
        npc_dialogue::build_npc_shop(npc_id, &context)
    }

    /// Buy the whole requested quantity at the live price, or leave the inventory intact.
    pub fn buy_from_npc(
        &mut self,
        npc_id: NpcId,
        biome: TownBiome,
        neighbors: &[NpcId],
        item_id: ItemId,
        count: u16,
    ) -> bool {
        if count == 0 {
            return false;
        }
        let shop = self.open_npc_shop(npc_id, biome, neighbors);
        let Some(entry) = shop.entries.iter().find(|entry| entry.item_id == item_id) else {
            return false;
        };
        let cost = u64::from(entry.base_price_copper) * u64::from(count);
        let before = self.player.inventory.slots;
        if cost == 0 || !self.spend_player_copper(cost) {
            return false;
        }
        let stack = ItemStack::new(item_id, count, self.max_stack_for(item_id));
        if self.player.inventory.pickup_item(stack).is_some() {
            self.player.inventory.slots = before;
            return false;
        }
        true
    }

    /// Sell a whole stack for one fifth of its value, scaled and rounded once.
    pub fn sell_to_npc(&mut self, slot_idx: usize, price_mult: f32) -> Option<u64> {
        let stack = self
            .player
            .inventory
            .slots
            .get(slot_idx)
            .copied()
            .flatten()?;
        if stack.is_coin() || stack.favorited || !price_mult.is_finite() || price_mult <= 0.0 {
            return None;
        }
        let value =
            u64::try_from(self.item_def(stack.item_id)?.value).ok()? * u64::from(stack.stack);
        let payout = (value as f64 * f64::from(price_mult.clamp(0.75, 1.50)) / 5.0 + 0.5) as u64;
        if payout == 0 {
            return None;
        }
        let balance = self.player_copper_balance().checked_add(payout)?;
        self.player.inventory.slots[slot_idx] = None;
        if !self.set_player_copper(balance) {
            self.player.inventory.slots[slot_idx] = Some(stack);
            return None;
        }
        Some(payout)
    }

    /// Pay the Nurse's quote, restoring life and removing only the quoted debuffs.
    pub fn nurse_heal_player(
        &mut self,
        biome: TownBiome,
        neighbors: &[NpcId],
    ) -> Option<NurseHealQuote> {
        if !self.player.alive {
            return None;
        }
        let before = self.player.vitals;
        let missing = before.max_life.saturating_sub(before.life).max(0) as u32;
        let debuffs: Vec<_> = self
            .player
            .buffs
            .iter()
            .map(|buff| buff.id)
            .filter(|&id| {
                self.catalog
                    .as_ref()
                    .and_then(|catalog| catalog.buff(id))
                    // Starter debuffs plus Cursed Inferno, Venom and Mana Sickness.
                    .map_or_else(
                        || matches!(id.get(), 20..=27 | 39 | 70 | 94),
                        |def| def.debuff,
                    )
            })
            .collect();
        if missing == 0 && debuffs.is_empty() {
            return None;
        }
        let progression = self.events.progression;
        let tier = ProgressionTier::from_progress(
            progression.is_hardmode(),
            progression.contains(BossProgression::PLANTERA),
            progression.contains(BossProgression::GOLEM),
        );
        let nurse = NpcId::new(18).expect("valid Nurse ID");
        let mult = calculate_happiness(nurse, biome, neighbors).price_multiplier;
        let quote = npc_dialogue::quote_nurse_heal(missing, debuffs.len() as u8, tier, mult);
        if !self.spend_player_copper(u64::from(quote.cost_copper)) {
            return None;
        }
        for id in debuffs {
            self.player.buffs.remove(id);
        }
        self.player.vitals.life = before.max_life;
        self.record_vitals_change(before);
        Some(quote)
    }

    /// Charge for the existing modifier before drawing a different prefix.
    pub fn goblin_reforge_slot(
        &mut self,
        slot_idx: usize,
        category: PrefixCategory,
        biome: TownBiome,
        neighbors: &[NpcId],
    ) -> Option<(PrefixId, u64)> {
        let mut stack = self
            .player
            .inventory
            .slots
            .get(slot_idx)
            .copied()
            .flatten()?;
        let def = self.item_def(stack.item_id)?;
        if stack.stack != 1 || stack.is_coin() || !(def.accessory || def.damage > 0) {
            return None;
        }
        let goblin = NpcId::new(107).expect("valid Goblin Tinkerer ID");
        let mult = calculate_happiness(goblin, biome, neighbors).price_multiplier;
        let value = u32::try_from(def.value).ok()?;
        let cost = u64::from(npc_dialogue::reforge_cost_copper(value, stack.prefix, mult));
        if cost == 0 || !self.spend_player_copper(cost) {
            return None;
        }
        let prefix = npc_dialogue::roll_reforge(category, stack.prefix, &mut self.reforge_rng);
        stack.prefix = Some(prefix);
        self.player.inventory.slots[slot_idx] = Some(stack);
        Some((prefix, cost))
    }

    /// Ask the Guide for recipe indices in the current registry, including group matches.
    pub fn guide_recipes_for_material(&self, material: ItemId) -> Vec<usize> {
        npc_dialogue::guide_recipes_using(&self.recipes, material)
    }

    /// Spawn a boss encounter anchored at the local player.
    ///
    /// Returns `false` while another boss encounter is still alive.
    pub fn spawn_boss(&mut self, boss: BossId) -> bool {
        if self
            .active_boss
            .as_ref()
            .is_some_and(|encounter| encounter.phase.is_alive())
        {
            return false;
        }
        let anchor = player_center(&self.player);
        self.active_boss = Some(BossEncounter::spawn(boss, anchor, 1.0));
        self.boss_loot_dropped = false;
        true
    }

    /// Break a Demon or Crimson Altar with the selected hammer and seed ore veins.
    pub fn smash_altar(&mut self, pos: IVec2) -> Option<AltarSmashReport> {
        let held = self.player.inventory.selected_item()?;
        if !self.events.progression.is_hardmode()
            || held.is_empty()
            || self.item_def(held.item_id)?.hammer < 80
            || self.world.get(pos)?.active?.get() != hardmode::ALTAR_TILE_ID
        {
            return None;
        }
        self.world.clear_tile(pos);
        framing::reframe_with_neighbors(&mut self.world, pos);
        enqueue_liquid_neighbors(&mut self.liquids, &self.world, pos);
        Some(hardmode::smash_altar(
            &mut self.world,
            &mut self.hardmode_ores,
            self.rock_y,
            self.underworld_y,
            &mut self.hardmode_rng,
        ))
    }

    /// Spray a 60-tile cone from the player's center and return the changed tile count.
    pub fn use_clentaminator(
        &mut self,
        direction: IVec2,
        solution: ClentaminatorSolution,
    ) -> usize {
        let report = hardmode::apply_clentaminator_cone(
            &mut self.world,
            player_tile(&self.player),
            direction,
            solution,
            CLENTAMINATOR_RANGE,
        );
        if report.converted > 0 {
            self.refresh_biome();
        }
        report.converted as usize
    }

    /// Replace the recipe registry with every group and recipe from a decoded
    /// TRREC1 vanilla recipe book.
    pub fn load_vanilla_recipe_book(&mut self, book: &VanillaRecipeBook) {
        self.recipes = RecipeRegistry::from_vanilla_book(book);
    }

    /// Use the same neighborhood for recipe previews and craft transactions.
    pub fn crafting_environment(&self) -> CraftingEnvironment {
        CraftingEnvironment::scan_around(
            &self.world,
            player_tile(&self.player),
            CRAFT_RADIUS_X,
            CRAFT_RADIUS_Y,
        )
    }

    /// Attempt to craft the recipe at `recipe_index`.
    pub fn craft(&mut self, recipe_index: usize) -> Option<(ItemId, u16)> {
        self.craft_recipe(recipe_index)
    }

    /// Equip a mount archetype, or dismount when `kind` is `None`.
    pub fn equip_mount(&mut self, kind: Option<MountKind>) {
        self.active_mount = kind.map(|kind| {
            let id = match kind {
                MountKind::Ground => MountId::Basilisk,
                MountKind::Jump => MountId::Slime,
                MountKind::Flying => MountId::Ufo,
                MountKind::Swimming => MountId::Turtle,
                MountKind::Lava => MountId::LavaShark,
                MountKind::Minecart => MountId::WoodenMinecart,
            };
            ActiveMount::new(id)
        });
    }

    /// Equip wings, or unequip them when `wings` is `None`.
    pub fn equip_wings(&mut self, wings: Option<WingSpec>) {
        self.flight.set_wing(wings);
    }

    /// Launch a grappling hook arm toward `direction` from the player.
    pub fn launch_grapple(&mut self, hook: HookKind, direction: Vec2) -> bool {
        if !self.player.alive {
            return false;
        }
        let center = player_center(&self.player);
        let mut state = match self.grapple.take() {
            Some(existing) if existing.spec.kind == hook => existing,
            _ => GrappleState::new(hook),
        };
        let launched = state.launch_hook(center, direction).is_some();
        if launched || !state.arms.is_empty() {
            self.grapple = Some(state);
        }
        launched
    }

    /// Cast a fishing line with the supplied conditions.
    pub fn cast_fishing_line(&mut self, conditions: FishingConditions) -> bool {
        if !self.player.alive || !matches!(self.fishing.state(), BobberState::Idle) {
            return false;
        }
        if *self.fishing.conditions() != conditions {
            let seed = self
                .rng_seed
                .wrapping_add(self.tick.wrapping_mul(0x9E37_79B9_7F4A_7C15))
                ^ 0x0046_4953_4849_4E47;
            self.fishing = FishingSession::new(conditions, seed);
        }
        self.fishing.set_active_quest(self.angler_quests.current());
        self.fishing.cast().is_ok()
    }

    /// Reel in a biting fish and grant its catch to the player.
    pub fn reel_fishing_line(&mut self) -> Option<CatchOutcome> {
        if !self.player.alive {
            return None;
        }
        let result = self.fishing.reel_in().ok()?;
        let outcome = result.outcome;
        match outcome {
            CatchOutcome::Item { id, stack, .. } => self.grant_player_item(id, stack),
            CatchOutcome::QuestFish(id) | CatchOutcome::Crate(id) | CatchOutcome::Junk(id) => {
                self.grant_player_item(id, 1);
            }
            CatchOutcome::BloodMoonEnemy(npc_id) | CatchOutcome::BossSummon(npc_id) => {
                self.spawn_caught_enemy(npc_id);
            }
        }
        Some(outcome)
    }

    fn grant_player_item(&mut self, item_id: ItemId, count: u16) {
        if count == 0 {
            return;
        }
        let max_stack = self.max_stack_for(item_id).max(1);
        let stack = ItemStack::new(item_id, count, max_stack);
        if let Some(remainder) = self.player.inventory.pickup_item(stack) {
            let position = player_center(&self.player);
            let _ = self
                .dropped_items
                .spawn(position, Vec2::new(0.0, -2.0), remainder);
        }
    }

    fn spawn_caught_enemy(&mut self, npc_id: tr_core::NpcId) {
        let template = vanilla_template(npc_id);
        let center = player_center(&self.player);
        let position = Vec2::new(
            center.x - template.width * 0.5,
            center.y - template.height * 0.5,
        );
        let _ = self.npcs.spawn(Npc::new(template, position));
    }

    /// Advance the session by one 60 Hz deterministic tick.
    pub fn step(&mut self, input: SessionInput) -> SessionTickSummary {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        self.player_immune_ticks = self.player_immune_ticks.saturating_sub(1);

        // 1. Advance world clock, weather, and events.
        let mut event_notices = self.events.tick(
            1.0,
            self.rng_seed.wrapping_add(tick.wrapping_mul(0x9E37_79B9)),
        );

        // 2. Player physics, companions, fishing, and world edits.
        self.recompute_equipment();
        self.step_player(input.move_input);
        self.step_player_animation();
        let pet_center = player_center(&self.player);
        let facing = if self.player.body.velocity.x < -0.01 {
            -1
        } else if self.player.body.velocity.x > 0.01 {
            1
        } else if input.move_input.move_x < 0.0 {
            -1
        } else {
            1
        };
        let _ = self.pets.step_pets(pet_center, facing, 1.0);
        let _ = self.fishing.step();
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

        // 4. Spread before the periodic biome scan and natural spawning.
        if self.hardmode_spread_enabled
            && self.events.progression.is_hardmode()
            && tick % HARDMODE_SPREAD_INTERVAL == 0
        {
            hardmode::step_biome_spread(
                &mut self.world,
                self.events.progression.contains(BossProgression::PLANTERA),
                &mut self.hardmode_rng,
            );
        }
        if tick % 30 == 0 {
            self.refresh_biome();
        }
        self.step_spawner();
        if let Some((proj_id, aim_or_velocity, damage)) = input.use_projectile {
            self.spawn_player_projectile(proj_id, aim_or_velocity, damage);
        }
        event_notices.extend(self.step_boss());
        self.step_npcs_and_projectiles();

        // 5. Cellular liquids and wire timers.
        let liquid_stats: LiquidStepStats = self
            .liquids
            .step(&mut self.world, MAX_LIQUID_UPDATES_PER_TICK);
        let _ = self.wiring.tick_timers(&mut self.world, tick);

        // 6. Dropped item physics, shimmer conversion, merging, and pickup.
        self.step_dropped_items();

        // 7. Advance effects once, including particles created by this tick.
        self.dust.step();
        self.gore
            .step(|position| tile_is_solid(&self.world, pixel_tile(position)));
        self.combat_text.step();

        // 8. Windowed lighting around the player camera.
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

    fn begin_item_use(&mut self, style: AnimUseStyle, angle: f32, duration: u16) {
        self.item_use_cooldown = duration;
        self.item_use_duration = duration;
        self.item_use_style = style;
        self.item_aim_angle = angle;
    }

    fn step_player_animation(&mut self) {
        let body = &self.player.body;
        let progress = (self.item_use_cooldown > 0)
            .then(|| 1.0 - f32::from(self.item_use_cooldown) / f32::from(self.item_use_duration));
        self.player_anim.step(PlayerAnimInput {
            velocity: body.velocity,
            on_ground: body.on_ground,
            in_water: body.wet || body.honey_wet || body.lava_wet || body.shimmer_wet,
            mounted: self.active_mount.is_some(),
            grappling: self
                .grapple
                .as_ref()
                .is_some_and(|hook| hook.latched_count() > 0),
            item_use_progress: progress,
            use_style: self.item_use_style,
            aim_angle_rad: self.item_aim_angle,
            ..PlayerAnimInput::default()
        });
        self.item_use_cooldown = self.item_use_cooldown.saturating_sub(1);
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

        let has_mount = self.active_mount.is_some();
        let has_wings = self.flight.has_flight();
        let has_grapple = self
            .grapple
            .as_ref()
            .is_some_and(|grapple| !grapple.arms.is_empty());

        let extra_jump = !has_mount
            && !has_grapple
            && !self.player.body.on_ground
            && move_input.jump_pressed
            && self.extra_jumps_used < self.equip_stats.extra_jumps;
        if extra_jump {
            let params = PhysicsParams::default();
            self.player.body.velocity.y = -params.jump_speed;
            self.player.body.jump_ticks_remaining = params.jump_hold_ticks;
            self.extra_jumps_used += 1;
            self.step_body_physics(&params, move_input);
        } else if !has_mount && !has_wings && !has_grapple {
            let params = PhysicsParams::default();
            self.step_body_physics(&params, move_input);
        } else {
            if move_input.jump_pressed
                && let Some(grapple) = self.grapple.as_mut()
            {
                grapple.release_on_jump(true);
            }
            if has_mount {
                self.step_mounted_player(move_input);
                let grounded = self.player.body.on_ground;
                let _ = self.flight.step_flight(move_input, grounded, 1.0);
            } else if has_wings {
                self.step_winged_player(move_input);
            } else {
                let params = PhysicsParams::default();
                self.step_body_physics(&params, move_input);
            }
            self.step_grapple_and_pull();
        }

        if self.player.body.on_ground {
            self.extra_jumps_used = 0;
        }
        let moving = move_input.move_x != 0.0 || self.player.body.velocity.x.abs() > 0.01;
        let before = self.player.vitals;
        self.player.vitals.step_regen(moving, &self.player.buffs);
        self.player.buffs.tick_all();
        self.record_vitals_change(before);
    }

    fn record_vitals_change(&mut self, before: Vitals) {
        let center = player_center(&self.player);
        let delta = self.player.vitals.life - before.life;
        if delta < 0 {
            self.combat_text
                .spawn(CombatTextKind::DamagePlayer, -delta, center);
            self.dust
                .spawn_blood_splatter(center, Vec2::ZERO, 5, &mut self.particle_rng);
        } else if delta > 0 {
            self.combat_text
                .spawn(CombatTextKind::HealLife, delta, center);
        }
        if self.player.vitals.mana > before.mana {
            self.combat_text.spawn(
                CombatTextKind::HealMana,
                self.player.vitals.mana - before.mana,
                center,
            );
        }
        if self.player.vitals.life <= 0 {
            self.player.alive = false;
            self.player.respawn_timer = RESPAWN_DELAY_TICKS;
            self.player.body.velocity = Vec2::ZERO;
            self.fishing.reset();
            self.grapple = None;
        }
    }

    fn step_body_physics(&mut self, params: &PhysicsParams, input: MoveInput) {
        if let Some(catalog) = self.catalog.as_ref() {
            let collider = CatalogTileCollider { catalog };
            step_body(&mut self.player.body, &self.world, &collider, params, input);
        } else {
            let collider = DefaultTileCollider;
            step_body(&mut self.player.body, &self.world, &collider, params, input);
        }
    }

    fn step_mounted_player(&mut self, move_input: MoveInput) {
        let in_water = self.player.body.wet;
        let in_lava = self.player.body.lava_wet;
        let in_rain = self.events.weather.is_raining();
        let grounded = self.player.body.on_ground;
        let Some(mount) = self.active_mount.as_mut() else {
            return;
        };
        let gravity_scale = mount.spec().gravity_scale;
        let takeoff = grounded && move_input.jump_pressed && mount.spec().can_fly();
        let mount_grounded = grounded && !takeoff;
        let step = mount.step_mount(move_input, in_water, in_lava, in_rain, mount_grounded, 1.0);
        let mut velocity = step.velocity;
        if !mount_grounded && !step.jumped && !step.flying && !step.hovering && !step.floating {
            let params = PhysicsParams::default();
            velocity.y = (velocity.y + params.gravity * gravity_scale).min(params.max_fall_speed);
        }
        self.player.body.velocity = velocity;
        let params = PhysicsParams {
            gravity: 0.0,
            water_gravity: 0.0,
            max_fall_speed: 1.0e9,
            water_max_fall: 1.0e9,
            run_accel: 0.0,
            run_decel: 0.0,
            max_run_speed: 1.0e9,
            jump_speed: 0.0,
            jump_hold_ticks: 0,
            honey_drag: 1.0,
            ..PhysicsParams::default()
        };
        let physics_input = MoveInput {
            move_x: 0.0,
            jump: false,
            jump_pressed: false,
            down: move_input.down,
        };
        self.step_body_physics(&params, physics_input);
        let body_velocity = self.player.body.velocity;
        let body_grounded = self.player.body.on_ground;
        if let Some(mount) = self.active_mount.as_mut() {
            mount.velocity = body_velocity;
            mount.grounded = body_grounded;
        }
    }

    fn step_winged_player(&mut self, move_input: MoveInput) {
        let grounded = self.player.body.on_ground;
        let flight = self.flight.step_flight(move_input, grounded, 1.0);
        if grounded {
            let params = PhysicsParams::default();
            self.step_body_physics(&params, move_input);
        } else if flight.flying || flight.hovering {
            self.player.body.velocity.y = flight.target_vertical_speed;
            let base = PhysicsParams::default();
            let params = PhysicsParams {
                gravity: 0.0,
                water_gravity: 0.0,
                max_fall_speed: 1.0e9,
                water_max_fall: 1.0e9,
                max_run_speed: base.max_run_speed * flight.horizontal_speed_multiplier.max(0.0),
                jump_speed: 0.0,
                jump_hold_ticks: 0,
                ..base
            };
            let input = MoveInput {
                move_x: move_input.move_x,
                jump: false,
                jump_pressed: false,
                down: move_input.down,
            };
            self.step_body_physics(&params, input);
        } else if flight.gliding {
            if self.player.body.velocity.y > flight.fall_speed_cap {
                self.player.body.velocity.y = flight.fall_speed_cap;
            }
            let base = PhysicsParams::default();
            let cap = flight.fall_speed_cap.max(0.0);
            let params = PhysicsParams {
                gravity: 0.0,
                water_gravity: 0.0,
                max_fall_speed: cap,
                water_max_fall: cap,
                max_run_speed: base.max_run_speed * flight.horizontal_speed_multiplier.max(0.0),
                jump_speed: 0.0,
                jump_hold_ticks: 0,
                ..base
            };
            let input = MoveInput {
                move_x: move_input.move_x,
                jump: false,
                jump_pressed: false,
                down: move_input.down,
            };
            self.step_body_physics(&params, input);
        } else {
            let params = PhysicsParams::default();
            self.step_body_physics(&params, move_input);
        }
        if self.player.body.on_ground {
            self.flight.reset_on_ground();
        }
    }

    fn step_grapple_and_pull(&mut self) {
        let player_pos = player_center(&self.player);
        let pull = if let Some(grapple) = self.grapple.as_mut() {
            let world = &self.world;
            let step = grapple.step_grapple(player_pos, |tile| tile_is_solid(world, tile));
            step.pull
        } else {
            Vec2::ZERO
        };
        if pull.x != 0.0 || pull.y != 0.0 {
            self.player.body.position.x += pull.x;
            self.player.body.position.y += pull.y;
        }
        if self
            .grapple
            .as_ref()
            .is_some_and(|grapple| grapple.arms.is_empty())
        {
            self.grapple = None;
        }
    }

    fn respawn_player(&mut self) {
        self.extra_jumps_used = 0;
        self.player_immune_ticks = 0;
        self.player.alive = true;
        self.player.respawn_timer = 0;
        self.player.body = initial_body(&self.world, self.player.spawn);
        self.player.vitals.life = self.player.vitals.max_life;
        self.player.vitals.life_regen_counter = 0;
        self.player.vitals.mana_regen_delay = 0;
        self.player.vitals.mana_regen_counter = 0;
        self.player.buffs = BuffSet::new();
        self.fishing.reset();
        self.grapple = None;
        self.flight.reset_on_ground();
        self.active_mount = None;
    }

    fn mine_tile(&mut self, pos: IVec2) -> bool {
        if !self.world.in_bounds(pos) {
            return false;
        }
        let Some(tile_id) = self.world.get(pos).and_then(|cell| cell.active) else {
            return false;
        };
        if tile_id.get() == hardmode::ALTAR_TILE_ID {
            return self.smash_altar(pos).is_some();
        }
        let tile_def = self.tile_def(tile_id);
        let drop_item = tile_def.and_then(|def| def.drop_item);
        if self.catalog.is_some()
            && let Some(def) = tile_def
        {
            let powers = self.selected_tool_powers();
            let power = if def.solid {
                powers.pick
            } else {
                powers.pick.max(powers.axe).max(powers.hammer)
            };
            let required = f32::from(def.min_pick) + def.mine_resist;
            if f32::from(power) < required {
                return false;
            }
        }
        if !self.world.clear_tile(pos) {
            return false;
        }
        let center = Vec2::new(
            (pos.x as f32 + 0.5) * TILE_SIZE_F32,
            (pos.y as f32 + 0.5) * TILE_SIZE_F32,
        );
        let dust_id = match tile_id.get() {
            2 | 23 | 60 | 109 | 199 => 2, // grasses
            5 | 19 | 30 => 3,             // wood
            1 | 25 | 117 | 203 => 6,      // stone
            53 | 112 | 116 | 234 => 7,    // sand
            _ => 1,
        };
        self.dust.spawn_tile_dig_burst(
            center,
            DustId::new(dust_id).unwrap_or(DustId::MIN),
            6,
            &mut self.particle_rng,
        );
        framing::reframe_with_neighbors(&mut self.world, pos);
        enqueue_liquid_neighbors(&mut self.liquids, &self.world, pos);
        if let Some(item_id) = drop_item {
            let drop_pos = Vec2::new(pos.x as f32 * TILE_SIZE_F32, pos.y as f32 * TILE_SIZE_F32);
            let velocity = Vec2::new(0.0, -2.0);
            let _ = self.spawn_dropped_count(drop_pos, velocity, item_id, 1);
        }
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
        let consumed_item = if self.catalog.is_some() {
            if self.tile_def(tile).is_none() {
                return false;
            }
            let Some(item_id) = self.find_place_item_for_tile(tile) else {
                return false;
            };
            if self.player.inventory.count_item(item_id) == 0 {
                return false;
            }
            Some(item_id)
        } else {
            None
        };
        if !self.place_tile_raw(pos, tile) {
            return false;
        }
        if let Some(item_id) = consumed_item
            && !self.player.inventory.consume_item(item_id, 1)
        {
            let _ = self.world.clear_tile(pos);
            framing::reframe_with_neighbors(&mut self.world, pos);
            return false;
        }
        true
    }

    fn place_tile_raw(&mut self, pos: IVec2, tile: TileId) -> bool {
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

    /// Place a wall tile directly, consuming a matching catalog wall item.
    pub fn place_wall(&mut self, pos: IVec2, wall: WallId) -> bool {
        if !self.world.in_bounds(pos) {
            return false;
        }
        if self.world.get(pos).is_some_and(|cell| cell.wall.is_some()) {
            return false;
        }
        let consumed_item = if self.catalog.is_some() {
            let Some(item_id) = self.find_place_item_for_wall(wall) else {
                return false;
            };
            if self.player.inventory.count_item(item_id) == 0 {
                return false;
            }
            Some(item_id)
        } else {
            None
        };
        if !self.world.set_wall(pos, Some(wall)) {
            return false;
        }
        if let Some(item_id) = consumed_item
            && !self.player.inventory.consume_item(item_id, 1)
        {
            let _ = self.world.set_wall(pos, None);
            return false;
        }
        true
    }

    /// Use an item according to its catalog definition, aiming in world pixels
    /// or with a unit direction vector.
    pub fn use_item(&mut self, item_id: ItemId, aim: Vec2) -> bool {
        if !self.player.alive || self.item_use_cooldown > 0 {
            return false;
        }
        let Some(def) = self.item_def(item_id) else {
            return false;
        };
        let has_item = self.player.inventory.count_item(item_id) > 0;
        if def.consumable && !has_item {
            return false;
        }
        let center = player_center(&self.player);
        let mut used = false;
        let mut consume = def.consumable;

        if let Some(tile) = def.create_tile {
            let target = resolve_item_target_tile(&self.player, aim);
            if self.place_tile_raw(target, tile) {
                if has_item {
                    let _ = self.player.inventory.consume_item(item_id, 1);
                }
                used = true;
            }
            consume = false;
        } else if let Some(wall) = def.create_wall {
            let target = resolve_item_target_tile(&self.player, aim);
            if self.world.in_bounds(target)
                && self
                    .world
                    .get(target)
                    .is_some_and(|cell| cell.wall.is_none())
                && self.world.set_wall(target, Some(wall))
            {
                if has_item {
                    let _ = self.player.inventory.consume_item(item_id, 1);
                }
                used = true;
            }
            consume = false;
        } else if def.heal_life > 0 || def.heal_mana > 0 || def.buff_type.is_some() {
            let before = self.player.vitals;
            if def.heal_life > 0 {
                self.player.vitals.life =
                    (self.player.vitals.life + def.heal_life).min(self.player.vitals.max_life);
            }
            if def.heal_mana > 0 {
                self.player.vitals.mana =
                    (self.player.vitals.mana + def.heal_mana).min(self.player.vitals.max_mana);
            }
            if let Some(buff_id) = def.buff_type
                && def.buff_time > 0
            {
                let _ = self.player.buffs.add(buff_id, def.buff_time);
            }
            self.record_vitals_change(before);
            used = true;
        } else if let Some(proj_id) = def.shoot {
            let mana_cost = i32::from(def.mana);
            if mana_cost > 0 {
                if self.player.vitals.mana < mana_cost {
                    return false;
                }
                self.player.vitals.mana -= mana_cost;
                self.player.vitals.on_mana_used();
            }
            let direction = resolve_aim_direction(center, aim, &self.player);
            let speed = if def.shoot_speed > 0.0 {
                def.shoot_speed
            } else {
                8.0
            };
            let velocity = Vec2::new(direction.x * speed, direction.y * speed);
            let proj_def = self.proj_def(proj_id);
            let mut projectile = Projectile::new(
                proj_id,
                ProjAiStyle::Bullet,
                0,
                Vec2::new(center.x - 4.0, center.y - 4.0),
                velocity,
                def.damage.max(1),
            );
            projectile.knockback = def.knockback;
            if let Some(proj) = proj_def {
                projectile.width = proj.width;
                projectile.height = proj.height;
                projectile.penetrate = proj.penetrate;
                projectile.time_left = proj.time_left;
                projectile.tile_collide = proj.tile_collide;
            }
            projectile.friendly = true;
            projectile.hostile = false;
            let _ = self.projectiles.spawn(projectile);
            used = true;
        } else if def.damage > 0 {
            used = self.melee_strike(&def);
        }

        if !used {
            return false;
        }
        if consume && has_item {
            let _ = self.player.inventory.consume_item(item_id, 1);
        }
        let angle = aim_angle(resolve_aim_direction(center, aim, &self.player));
        self.begin_item_use(animation_style(def.use_style), angle, def.use_time);
        true
    }

    /// Alias for [`Self::use_item`].
    pub fn use_item_at(&mut self, item_id: ItemId, aim: Vec2) -> bool {
        self.use_item(item_id, aim)
    }

    /// Use the currently selected hotbar item.
    pub fn use_selected_item(&mut self, aim: Vec2) -> bool {
        let Some(stack) = self.player.inventory.selected_item().copied() else {
            return false;
        };
        self.use_item(stack.item_id, aim)
    }

    fn melee_strike(&mut self, def: &ItemDef) -> bool {
        let center = player_center(&self.player);
        const REACH_SQ: f32 = 64.0 * 64.0;
        let mut best: Option<(usize, f32)> = None;
        for (slot, npc) in self.npcs.slots.iter().enumerate() {
            if !npc.active || npc.friendly {
                continue;
            }
            let npc_center = npc.center();
            let dx = npc_center.x - center.x;
            let dy = npc_center.y - center.y;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq <= REACH_SQ && best.is_none_or(|(_, best_dist)| dist_sq < best_dist) {
                best = Some((slot, dist_sq));
            }
        }
        let Some((npc_slot, _)) = best else {
            return false;
        };
        let Some(npc) = self.npcs.get(npc_slot).copied() else {
            return false;
        };
        let direction = if npc.center().x < center.x { -1 } else { 1 };
        let request = HitRequest {
            base_damage: def.damage,
            knockback: def.knockback,
            crit_chance_pct: (i32::from(def.crit) + self.equip_stats.melee_crit_bonus).clamp(0, 100)
                as u8,
            armor_penetration: 0,
            damage_class: DamageClass::Melee,
            hit_direction: direction,
            variance_roll: 0.0,
            crit_roll: self.combat_rng.range_i32(0, 100) as u8,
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
            return false;
        };
        self.apply_npc_damage(
            npc_slot,
            hit.final_damage,
            hit.knockback_velocity,
            hit.is_crit,
        );
        true
    }

    fn craft_recipe(&mut self, recipe_index: usize) -> Option<(ItemId, u16)> {
        let environment = self.crafting_environment();
        // Consumption can free a slot. Commit both changes only if the
        // complete output fits, including recipes producing multiple items.
        let mut inventory = self.player.inventory.clone();
        let (item_id, count) = self
            .recipes
            .craft(recipe_index, &mut inventory, &environment)?;
        let stack = ItemStack::new(item_id, count, self.max_stack_for(item_id));
        if inventory.pickup_item(stack).is_some() {
            return None;
        }
        self.player.inventory = inventory;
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

        // Only the first contact in slot order can land before hurt immunity.
        let body = &self.player.body;
        if self.player_immune_ticks == 0
            && let Some(npc) = self.npcs.slots.iter().find(|npc| {
                let offset = npc.center() - center;
                npc.active
                    && !npc.friendly
                    && npc.damage > 0
                    && offset.x.abs() * 2.0 < body.width + npc.width
                    && offset.y.abs() * 2.0 < body.height + npc.height
            })
        {
            self.hit_player(npc.damage);
        }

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

    fn hit_player(&mut self, damage: i32) {
        if !self.player.alive || damage <= 0 {
            return;
        }
        let request = HitRequest {
            base_damage: damage,
            knockback: 0.0,
            crit_chance_pct: 0,
            armor_penetration: 0,
            damage_class: DamageClass::Generic,
            hit_direction: 0,
            variance_roll: 0.0,
            crit_roll: 100,
        };
        let defender = DefenderStats {
            defense: self.equip_stats.defense,
            damage_reduction: self.equip_stats.damage_reduction_percent as f32 / 100.0,
            knockback_resist: 0.0,
            is_player: true,
            difficulty: self.difficulty,
            immune_ticks: self.player_immune_ticks,
        };
        if let Some(hit) = resolve_hit(request, defender) {
            let before = self.player.vitals;
            self.player.vitals.life = (before.life - hit.final_damage).max(0);
            self.player_immune_ticks = hit.granted_immune_ticks;
            self.record_vitals_change(before);
        }
    }

    fn resolve_projectile_event(&mut self, event: ProjectileHitEvent, npc_slots: &[usize]) {
        let ProjectileHitKind::EntityHit(entity) = event.kind else {
            return;
        };
        let Some(projectile) = self.projectiles.get(event.proj_slot).copied() else {
            return;
        };
        if entity == 0 {
            if projectile.hostile {
                self.hit_player(projectile.damage);
            }
            return;
        }
        let Some(&npc_slot) = npc_slots.get(entity - 1) else {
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
        self.apply_npc_hit(npc_slot, hit.final_damage, hit.knockback_velocity);
    }

    fn apply_npc_hit(&mut self, npc_slot: usize, damage: i32, knockback: Vec2) {
        self.apply_npc_damage(npc_slot, damage, knockback, false);
    }

    fn apply_npc_damage(&mut self, npc_slot: usize, damage: i32, knockback: Vec2, crit: bool) {
        if !self.npcs.apply_damage(npc_slot, damage) {
            return;
        }
        let Some(npc) = self.npcs.get_mut(npc_slot) else {
            return;
        };
        let npc_id = npc.npc_id;
        let friendly = npc.friendly;
        let center = npc.center();
        let kind = if crit {
            CombatTextKind::CritEnemy
        } else {
            CombatTextKind::DamageEnemy
        };
        self.combat_text.spawn(kind, damage, center);
        if matches!(npc.ai_style, NpcAiStyle::Slime | NpcAiStyle::KingSlime)
            || matches!(npc_id.get(), 59 | 147 | 153)
        {
            self.dust.spawn_tile_dig_burst(
                center,
                DustId::new(4).unwrap_or(DustId::MIN),
                5,
                &mut self.particle_rng,
            );
        } else {
            self.dust
                .spawn_blood_splatter(center, knockback, 5, &mut self.particle_rng);
        }
        if npc.active {
            npc.velocity.x += knockback.x;
            npc.velocity.y += knockback.y;
        } else {
            let velocity = Vec2::new(self.particle_rng.range_f32(-2.0, 2.0), -3.0);
            self.gore
                .spawn_gore(npc_id.get(), center, velocity, 1.0, 180, false);
            self.spawn_npc_drops(npc_id, center, friendly);
        }
    }

    fn spawn_npc_drops(&mut self, npc_id: tr_core::NpcId, position: Vec2, friendly: bool) {
        if friendly {
            return;
        }
        let has_enemy = self.loot_db.enemy_by_npc(npc_id).is_some();
        let has_boss = self.loot_db.boss_by_npc(npc_id).is_some();
        if has_enemy || has_boss {
            let ctx = self.drop_context();
            let drops = if has_enemy {
                self.loot_db.roll_enemy(npc_id, &ctx, &mut self.loot_rng)
            } else {
                self.loot_db.roll_boss(npc_id, &ctx, &mut self.loot_rng)
            };
            for stack in drops {
                let _ = self.spawn_dropped_stack(position, Vec2::new(0.0, -2.0), stack);
            }
            return;
        }
        let (drop_raw, count) = match npc_id.get() {
            1 => (23, 1),
            2 => (38, 1),
            5 => (23, 1),
            13 => (23, 1),
            raw => (71, 1 + (raw % 3)),
        };
        if let Ok(item) = ItemId::new(drop_raw) {
            let _ = self.spawn_dropped_count(position, Vec2::new(0.0, -2.0), item, count);
        }
    }

    fn spawn_dropped_stack(
        &mut self,
        position: Vec2,
        velocity: Vec2,
        mut stack: ItemStack,
    ) -> bool {
        if stack.is_empty() {
            return false;
        }
        if stack.max_stack == 0 {
            stack.max_stack = self.max_stack_for(stack.item_id).max(1);
        }
        self.dropped_items.spawn(position, velocity, stack)
    }

    fn drop_context(&self) -> DropContext {
        let progression = self.events.progression;
        let mut downed_bosses = 0u32;
        if progression.contains(BossProgression::KING_SLIME) {
            downed_bosses |= DOWNED_KING_SLIME;
        }
        if progression.contains(BossProgression::EYE_OF_CTHULHU) {
            downed_bosses |= DOWNED_EYE_OF_CTHULHU;
        }
        if progression.contains(BossProgression::EVIL_BOSS) {
            downed_bosses |= DOWNED_EATER_OF_WORLDS | DOWNED_BRAIN_OF_CTHULHU;
        }
        if progression.contains(BossProgression::QUEEN_BEE) {
            downed_bosses |= DOWNED_QUEEN_BEE;
        }
        if progression.contains(BossProgression::SKELETRON) {
            downed_bosses |= DOWNED_SKELETRON;
        }
        if progression.contains(BossProgression::WALL_OF_FLESH) {
            downed_bosses |= DOWNED_WALL_OF_FLESH;
        }
        if progression.contains(BossProgression::PLANTERA) {
            downed_bosses |= DOWNED_PLANTERA;
        }
        if progression.contains(BossProgression::GOLEM) {
            downed_bosses |= DOWNED_GOLEM;
        }
        if progression.contains(BossProgression::MOON_LORD) {
            downed_bosses |= DOWNED_MOON_LORD;
        }
        DropContext {
            difficulty: self.difficulty,
            hardmode: progression.is_hardmode(),
            player_luck: PlayerLuck::new()
                .with_lantern_night(self.events.lantern_night)
                .total(),
            biome_flags: 0,
            is_day: self.events.day_time,
            is_blood_moon: self.events.blood_moon,
            is_eclipse: self.events.solar_eclipse,
            downed_bosses,
            player_count: 1,
        }
    }

    fn drop_boss_loot(&mut self, kind: BossKind, position: Vec2) {
        let Some(npc_id) = boss_loot_npc_id(kind) else {
            return;
        };
        let ctx = self.drop_context();
        let drops = self.loot_db.roll_boss(npc_id, &ctx, &mut self.loot_rng);
        for stack in drops {
            let _ = self.spawn_dropped_stack(position, Vec2::new(0.0, -2.0), stack);
        }
    }

    fn spawn_dropped_count(
        &mut self,
        position: Vec2,
        velocity: Vec2,
        item_id: ItemId,
        count: u16,
    ) -> bool {
        if count == 0 {
            return false;
        }
        let max_stack = self.max_stack_for(item_id).max(1);
        let mut remaining = count;
        let mut spawned = false;
        while remaining > 0 {
            let chunk = remaining.min(max_stack);
            remaining -= chunk;
            let stack = ItemStack::new(item_id, chunk, max_stack);
            if self.dropped_items.spawn(position, velocity, stack) {
                spawned = true;
            } else {
                break;
            }
        }
        spawned
    }

    fn step_boss(&mut self) -> Vec<WorldEventNotice> {
        let center = player_center(&self.player);
        let target_alive = self.player.alive;
        let is_day = self.events.day_time;
        let mut shots: Vec<BossProjectileSpawn> = Vec::new();
        let mut defeated_loot = None;
        if let Some(boss) = self.active_boss.as_mut() {
            shots = boss.step(center, target_alive, is_day, true);
            // damage_part can finish an encounter between session ticks.
            if matches!(boss.phase, BossPhase::Defeated) && !self.boss_loot_dropped {
                let position = boss
                    .parts
                    .first()
                    .map(|part| {
                        Vec2::new(
                            part.position.x + part.width * 0.5,
                            part.position.y + part.height * 0.5,
                        )
                    })
                    .unwrap_or(center);
                defeated_loot = Some((boss.kind, position));
            }
        }
        for shot in shots {
            self.spawn_boss_projectile(shot);
        }
        let Some((kind, position)) = defeated_loot else {
            return Vec::new();
        };
        self.boss_loot_dropped = true;
        self.drop_boss_loot(kind, position);
        let Some(milestone) = boss_milestone(kind) else {
            return Vec::new();
        };
        let notices = self.events.defeat_boss(milestone);
        if notices.contains(&WorldEventNotice::HardmodeActivated) {
            let hallow_on_right = self.hardmode_rng.chance(1, 2);
            self.last_hardmode_report = Some(hardmode::trigger_hardmode_v_stripe(
                &mut self.world,
                self.evil == EvilKind::Crimson,
                hallow_on_right,
                &mut self.hardmode_rng,
            ));
            self.refresh_biome();
        }
        notices
    }

    fn spawn_boss_projectile(&mut self, shot: BossProjectileSpawn) {
        let mut projectile = Projectile::new(
            shot.proj_id,
            ProjAiStyle::Bullet,
            // Boss parts live outside owner_positions. Index zero is the player
            // and the projectile engine skips collisions with its owner.
            usize::MAX,
            shot.origin,
            shot.velocity,
            shot.damage,
        );
        projectile.friendly = false;
        projectile.hostile = true;
        if let Some(def) = self.proj_def(shot.proj_id) {
            projectile.width = def.width;
            projectile.height = def.height;
            projectile.penetrate = def.penetrate;
            projectile.time_left = def.time_left;
            projectile.tile_collide = def.tile_collide;
        }
        let _ = self.projectiles.spawn(projectile);
    }

    fn step_dropped_items(&mut self) {
        let center = if self.player.alive {
            player_center(&self.player)
        } else {
            Vec2::new(-1.0e9, -1.0e9)
        };
        {
            let Self {
                dropped_items,
                world,
                player,
                ..
            } = self;
            let _ = dropped_items.step(world, center, &mut player.inventory);
        }
        self.process_shimmer_items();
        self.merge_dropped_items();
    }

    fn process_shimmer_items(&mut self) {
        let hardmode = self.events.progression.is_hardmode();
        let moon_lord_downed = self.events.progression.contains(BossProgression::MOON_LORD);
        let mut conversions: Vec<(usize, ShimmerOutcome)> = Vec::new();
        for (index, item) in self.dropped_items.items.iter().enumerate() {
            if !item.active || item.stack.is_empty() {
                continue;
            }
            if !item_in_shimmer(&self.world, item.position) {
                continue;
            }
            let outcome = resolve_item_shimmer(
                item.stack.item_id,
                item.stack.stack,
                hardmode,
                moon_lord_downed,
                &self.shimmer,
                &self.recipes,
            );
            if !matches!(outcome, ShimmerOutcome::Unchanged) {
                conversions.push((index, outcome));
            }
        }
        for (index, outcome) in conversions {
            match outcome {
                ShimmerOutcome::Transmuted { output, count } => {
                    let max_stack = self.max_stack_for(output).max(1);
                    let first = count.min(max_stack);
                    let leftover = count - first;
                    let position = {
                        let item = &mut self.dropped_items.items[index];
                        if !item.active {
                            continue;
                        }
                        item.stack = ItemStack::new(output, first, max_stack);
                        item.velocity = Vec2::new(item.velocity.x * 0.5, -4.5);
                        item.position
                    };
                    if leftover > 0 {
                        let _ = self.spawn_dropped_count(
                            position,
                            Vec2::new(0.0, -4.5),
                            output,
                            leftover,
                        );
                    }
                }
                ShimmerOutcome::Decrafted(outputs) => {
                    let Some(&(first_id, first_count)) = outputs.first() else {
                        let item = &mut self.dropped_items.items[index];
                        item.active = false;
                        item.stack = ItemStack::default();
                        item.velocity = Vec2::ZERO;
                        continue;
                    };
                    let max_stack = self.max_stack_for(first_id).max(1);
                    let first = first_count.min(max_stack);
                    let leftover = first_count - first;
                    let position = {
                        let item = &mut self.dropped_items.items[index];
                        if !item.active {
                            continue;
                        }
                        item.stack = ItemStack::new(first_id, first, max_stack);
                        item.velocity = Vec2::new(item.velocity.x * 0.5, -4.5);
                        item.position
                    };
                    if leftover > 0 {
                        let _ = self.spawn_dropped_count(
                            position,
                            Vec2::new(0.0, -4.5),
                            first_id,
                            leftover,
                        );
                    }
                    for &(item_id, count) in &outputs[1..] {
                        let _ = self.spawn_dropped_count(
                            position,
                            Vec2::new(0.0, -4.5),
                            item_id,
                            count,
                        );
                    }
                }
                ShimmerOutcome::CoinLuckAdded(_) => {
                    let item = &mut self.dropped_items.items[index];
                    item.active = false;
                    item.stack = ItemStack::default();
                    item.velocity = Vec2::ZERO;
                }
                ShimmerOutcome::Unchanged => {}
            }
        }
    }

    fn merge_dropped_items(&mut self) {
        const MERGE_RANGE_SQ: f32 = 64.0 * 64.0;
        for i in 0..MAX_WORLD_ITEMS {
            if !self.dropped_items.items[i].active {
                continue;
            }
            let pos_i = self.dropped_items.items[i].position;
            let mut base = self.dropped_items.items[i].stack;
            if base.is_empty() {
                let item = &mut self.dropped_items.items[i];
                item.active = false;
                item.velocity = Vec2::ZERO;
                continue;
            }
            for item_j in &mut self.dropped_items.items[(i + 1)..MAX_WORLD_ITEMS] {
                if !item_j.active {
                    continue;
                }
                if !base.can_stack_with(&item_j.stack) {
                    continue;
                }
                let dx = item_j.position.x - pos_i.x;
                let dy = item_j.position.y - pos_i.y;
                if dx * dx + dy * dy > MERGE_RANGE_SQ {
                    continue;
                }
                let moved = base.merge_from(&mut item_j.stack);
                if moved > 0 && item_j.stack.is_empty() {
                    item_j.active = false;
                    item_j.velocity = Vec2::ZERO;
                }
                if base.stack >= base.max_stack {
                    break;
                }
            }
            self.dropped_items.items[i].stack = base;
        }
    }

    fn item_def(&self, item_id: ItemId) -> Option<ItemDef> {
        if let Some(catalog) = self.catalog.as_ref()
            && let Some(def) = catalog.item(item_id)
        {
            return Some(*def);
        }
        fallback_item_def(item_id)
    }

    fn tile_def(&self, tile_id: TileId) -> Option<TileDef> {
        if let Some(catalog) = self.catalog.as_ref()
            && let Some(def) = catalog.tile(tile_id)
        {
            return Some(*def);
        }
        fallback_tile_def(tile_id)
    }

    fn proj_def(&self, proj_id: ProjId) -> Option<ProjDef> {
        self.catalog
            .as_ref()
            .and_then(|catalog| catalog.proj(proj_id).copied())
    }

    fn max_stack_for(&self, item_id: ItemId) -> u16 {
        if let Some(def) = self.item_def(item_id)
            && def.max_stack > 0
        {
            return def.max_stack;
        }
        max_stack_for_item(item_id)
    }

    fn find_place_item_for_tile(&self, tile: TileId) -> Option<ItemId> {
        if let Some(stack) = self.player.inventory.selected_item()
            && self
                .item_def(stack.item_id)
                .is_some_and(|def| def.create_tile == Some(tile))
        {
            return Some(stack.item_id);
        }
        self.player
            .inventory
            .slots
            .iter()
            .flatten()
            .find_map(|stack| {
                self.item_def(stack.item_id)
                    .is_some_and(|def| def.create_tile == Some(tile))
                    .then_some(stack.item_id)
            })
    }

    fn find_place_item_for_wall(&self, wall: WallId) -> Option<ItemId> {
        if let Some(stack) = self.player.inventory.selected_item()
            && self
                .item_def(stack.item_id)
                .is_some_and(|def| def.create_wall == Some(wall))
        {
            return Some(stack.item_id);
        }
        self.player
            .inventory
            .slots
            .iter()
            .flatten()
            .find_map(|stack| {
                self.item_def(stack.item_id)
                    .is_some_and(|def| def.create_wall == Some(wall))
                    .then_some(stack.item_id)
            })
    }

    fn selected_tool_powers(&self) -> ToolPowers {
        let mut selected = ToolPowers::default();
        let mut best = ToolPowers::default();
        for stack in self.player.inventory.slots.iter().flatten() {
            let powers = self
                .item_def(stack.item_id)
                .map(|def| ToolPowers {
                    pick: def.pick,
                    axe: def.axe,
                    hammer: def.hammer,
                })
                .unwrap_or_default();
            best.pick = best.pick.max(powers.pick);
            best.axe = best.axe.max(powers.axe);
            best.hammer = best.hammer.max(powers.hammer);
        }
        if let Some(stack) = self.player.inventory.selected_item() {
            let powers = self
                .item_def(stack.item_id)
                .map(|def| ToolPowers {
                    pick: def.pick,
                    axe: def.axe,
                    hammer: def.hammer,
                })
                .unwrap_or_default();
            if powers.pick > 0 || powers.axe > 0 || powers.hammer > 0 {
                selected = powers;
            }
        }
        if selected.pick > 0 || selected.axe > 0 || selected.hammer > 0 {
            selected
        } else {
            best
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
        let sky_color = self.sky_color();
        if let Some(catalog) = self.catalog.as_ref() {
            let emitter = CatalogLightEmitter { catalog };
            self.light.compute(
                &self.world,
                &emitter,
                sky_color,
                self.surface_y,
                &LightConfig::default(),
            );
        } else {
            self.light.compute(
                &self.world,
                &DefaultLightEmitter,
                sky_color,
                self.surface_y,
                &LightConfig::default(),
            );
        }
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ToolPowers {
    pick: u16,
    axe: u16,
    hammer: u16,
}

struct CatalogTileCollider<'a> {
    catalog: &'a GameCatalog,
}

impl TileCollider for CatalogTileCollider<'_> {
    fn collision_kind(&self, id: TileId) -> TileCollisionKind {
        if id.get() == 19 {
            return TileCollisionKind::Platform;
        }
        match self.catalog.tile(id) {
            Some(def) if !def.solid => TileCollisionKind::Empty,
            Some(_) => TileCollisionKind::Solid,
            None if id.get() == 4 => TileCollisionKind::Empty,
            None => TileCollisionKind::Solid,
        }
    }
}

struct CatalogLightEmitter<'a> {
    catalog: &'a GameCatalog,
}

impl LightEmitter for CatalogLightEmitter<'_> {
    fn tile_light(&self, cell: &TileCell) -> RgbLight {
        let mut light = RgbLight::BLACK;
        if let Some(tile) = cell.active {
            if let Some(def) = self.catalog.tile(tile) {
                if def.light_rgb != [0.0, 0.0, 0.0] {
                    light = light.max_merge(RgbLight::new(def.light_rgb));
                } else if tile.get() == 4 {
                    light = light.max_merge(TORCH_LIGHT);
                }
            } else if tile.get() == 4 {
                light = light.max_merge(TORCH_LIGHT);
            }
        }
        match cell.liquid_kind {
            LiquidKind::Lava => light = light.max_merge(LAVA_LIGHT),
            LiquidKind::Shimmer => light = light.max_merge(SHIMMER_LIGHT),
            _ => {}
        }
        light
    }

    fn blocks_light(&self, cell: &TileCell) -> bool {
        if cell.actuated {
            return false;
        }
        match cell.active {
            Some(tile) => self
                .catalog
                .tile(tile)
                .map_or(tile.get() != 4, |def| def.block_light),
            None => false,
        }
    }
}

fn boss_milestone(kind: BossKind) -> Option<BossProgression> {
    Some(match kind {
        BossKind::KingSlime => BossProgression::KING_SLIME,
        BossKind::EyeOfCthulhu => BossProgression::EYE_OF_CTHULHU,
        BossKind::EaterOfWorlds | BossKind::BrainOfCthulhu => BossProgression::EVIL_BOSS,
        BossKind::QueenBee => BossProgression::QUEEN_BEE,
        BossKind::Skeletron => BossProgression::SKELETRON,
        BossKind::WallOfFlesh => BossProgression::WALL_OF_FLESH,
        BossKind::TheTwins => BossProgression::TWINS,
        BossKind::TheDestroyer => BossProgression::DESTROYER,
        BossKind::SkeletronPrime => BossProgression::SKELETRON_PRIME,
        BossKind::Plantera => BossProgression::PLANTERA,
        BossKind::Golem => BossProgression::GOLEM,
        BossKind::LunaticCultist => BossProgression::LUNATIC_CULTIST,
        BossKind::CelestialPillars => BossProgression::FOUR_PILLARS,
        BossKind::MoonLord => BossProgression::MOON_LORD,
    })
}

fn item_in_shimmer(world: &WorldTiles, position: Vec2) -> bool {
    let min_tx = floor_to_i32(position.x / TILE_SIZE_F32);
    let max_tx = floor_to_i32((position.x + WORLD_ITEM_SIZE - 1e-3) / TILE_SIZE_F32);
    let min_ty = floor_to_i32(position.y / TILE_SIZE_F32);
    let max_ty = floor_to_i32((position.y + WORLD_ITEM_SIZE - 1e-3) / TILE_SIZE_F32);
    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            if world.get(IVec2::new(tx, ty)).is_some_and(|cell| {
                cell.liquid_kind == LiquidKind::Shimmer && cell.liquid_amount > 0
            }) {
                return true;
            }
        }
    }
    false
}

fn resolve_aim_direction(center: Vec2, aim: Vec2, player: &SessionPlayer) -> Vec2 {
    if aim.x.is_finite() && aim.y.is_finite() {
        let max_component = aim.x.abs().max(aim.y.abs());
        if max_component > 0.0 && max_component <= 1.0 {
            return Vec2::new(aim.x / max_component, aim.y / max_component);
        }
        let dx = aim.x - center.x;
        let dy = aim.y - center.y;
        let max_delta = dx.abs().max(dy.abs());
        if max_delta > 0.01 {
            return Vec2::new(dx / max_delta, dy / max_delta);
        }
    }
    let direction = if player.body.velocity.x < 0.0 {
        -1.0
    } else {
        1.0
    };
    Vec2::new(direction, 0.0)
}

fn resolve_item_target_tile(player: &SessionPlayer, aim: Vec2) -> IVec2 {
    if aim.x.is_finite() && aim.y.is_finite() {
        let max_component = aim.x.abs().max(aim.y.abs());
        if max_component > 1.5 {
            return IVec2::new(
                floor_to_i32(aim.x / TILE_SIZE_F32),
                floor_to_i32(aim.y / TILE_SIZE_F32),
            );
        }
    }
    let center = player_tile(player);
    let direction = if aim.x < 0.0 {
        -1
    } else if aim.x > 0.0 {
        1
    } else if player.body.velocity.x < 0.0 {
        -1
    } else {
        1
    };
    IVec2::new(center.x + direction, center.y)
}

fn housing_error_report(error: HousingError, tile: IVec2) -> HousingReport {
    let (tag, payload, evil_score) = match error {
        HousingError::TooSmall(count) => (1, count.min(u32::MAX as usize) as u32, 0),
        HousingError::TooLarge(count) => (2, count.min(u32::MAX as usize) as u32, 0),
        HousingError::MissingWall => (3, 0, 0),
        HousingError::MissingLightSource => (4, 0, 0),
        HousingError::MissingFlatSurface => (5, 0, 0),
        HousingError::MissingComfortItem => (6, 0, 0),
        HousingError::MissingEntrance => (7, 0, 0),
        HousingError::Corrupted(score) => (8, 0, score),
        HousingError::AlreadyOccupied => (9, 0, 0),
        HousingError::NoFloorStandTile => (10, 0, 0),
        HousingError::OutOfBounds => (11, 0, 0),
    };
    HousingReport {
        interior_tiles: 0,
        bounds: Rect::new(-tag, 0, payload, 0),
        home_tile: tile,
        evil_score,
    }
}

impl HousingReport {
    fn decode_housing_error(&self) -> HousingError {
        let tag = -self.bounds.x;
        match tag {
            1 => HousingError::TooSmall(self.bounds.width as usize),
            2 => HousingError::TooLarge(self.bounds.width as usize),
            3 => HousingError::MissingWall,
            4 => HousingError::MissingLightSource,
            5 => HousingError::MissingFlatSurface,
            6 => HousingError::MissingComfortItem,
            7 => HousingError::MissingEntrance,
            8 => HousingError::Corrupted(self.evil_score),
            9 => HousingError::AlreadyOccupied,
            10 => HousingError::NoFloorStandTile,
            _ => HousingError::OutOfBounds,
        }
    }

    /// Whether this report came from a valid house.
    pub fn is_valid(&self) -> bool {
        self.bounds.x >= 0
    }

    /// Whether this report came from a valid house.
    pub fn is_ok(&self) -> bool {
        self.is_valid()
    }

    /// Whether this report represents a failed housing check.
    pub fn is_err(&self) -> bool {
        !self.is_valid()
    }

    /// Convert a valid report into `Some(report)`.
    pub fn ok(self) -> Option<Self> {
        self.is_valid().then_some(self)
    }

    /// Return the validation error for a failed report.
    pub fn err(self) -> Option<HousingError> {
        if self.is_valid() {
            None
        } else {
            Some(self.decode_housing_error())
        }
    }

    /// Unwrap a valid report, panicking for a failed check.
    pub fn unwrap(self) -> Self {
        if self.is_valid() {
            self
        } else {
            panic!("called `unwrap()` on an invalid housing report")
        }
    }

    /// Unwrap a valid report with a custom panic message.
    pub fn expect(self, message: &str) -> Self {
        if self.is_valid() {
            self
        } else {
            panic!("{message}")
        }
    }

    /// Return the validation error, panicking for a valid report.
    pub fn unwrap_err(self) -> HousingError {
        if self.is_valid() {
            panic!("called `unwrap_err()` on a valid housing report")
        } else {
            self.decode_housing_error()
        }
    }
}

impl PartialEq<Result<HousingReport, HousingError>> for HousingReport {
    fn eq(&self, other: &Result<HousingReport, HousingError>) -> bool {
        match other {
            Ok(report) => self.is_valid() && self == report,
            Err(error) => self.is_err() && self.decode_housing_error() == *error,
        }
    }
}

impl PartialEq<HousingReport> for Result<HousingReport, HousingError> {
    fn eq(&self, other: &HousingReport) -> bool {
        match self {
            Ok(report) => other.is_valid() && other == report,
            Err(error) => other.is_err() && other.decode_housing_error() == *error,
        }
    }
}

fn base_fallback_item(id: ItemId, max_stack: u16) -> ItemDef {
    ItemDef {
        id,
        max_stack,
        damage: 0,
        knockback: 0.0,
        crit: 0,
        use_time: 0,
        use_animation: 0,
        use_style: UseStyle::None,
        auto_reuse: false,
        pick: 0,
        axe: 0,
        hammer: 0,
        create_tile: None,
        place_style: 0,
        create_wall: None,
        shoot: None,
        shoot_speed: 0.0,
        mana: 0,
        heal_life: 0,
        heal_mana: 0,
        buff_type: None,
        buff_time: 0,
        defense: 0,
        accessory: false,
        consumable: false,
        value: 0,
        rare: 0,
        ammo: 0,
        use_ammo: 0,
    }
}

fn raw_tile(raw: u16) -> TileId {
    TileId::new(raw).expect("starter tile ID must be valid for release 329")
}

fn raw_proj(raw: u16) -> ProjId {
    ProjId::new(raw).expect("starter projectile ID must be valid for release 329")
}

fn fallback_item_def(id: ItemId) -> Option<ItemDef> {
    let item = match id.get() {
        1 => ItemDef {
            damage: 5,
            knockback: 2.0,
            use_time: 12,
            use_animation: 12,
            use_style: UseStyle::Swing,
            auto_reuse: true,
            pick: 40,
            value: 100,
            ..base_fallback_item(id, 1)
        },
        2 => ItemDef {
            create_tile: Some(raw_tile(0)),
            consumable: true,
            ..base_fallback_item(id, 999)
        },
        3 => ItemDef {
            create_tile: Some(raw_tile(1)),
            consumable: true,
            ..base_fallback_item(id, 999)
        },
        7 => ItemDef {
            damage: 9,
            use_time: 20,
            use_animation: 20,
            use_style: UseStyle::Swing,
            auto_reuse: true,
            hammer: 40,
            value: 100,
            ..base_fallback_item(id, 1)
        },
        8 => ItemDef {
            use_style: UseStyle::HoldUp,
            value: 50,
            create_tile: Some(raw_tile(4)),
            consumable: true,
            ..base_fallback_item(id, 99)
        },
        9 => base_fallback_item(id, 999),
        10 => ItemDef {
            damage: 7,
            use_time: 15,
            use_animation: 15,
            use_style: UseStyle::Swing,
            auto_reuse: true,
            axe: 35,
            value: 100,
            ..base_fallback_item(id, 1)
        },
        23 => base_fallback_item(id, 999),
        28 => ItemDef {
            max_stack: 30,
            use_time: 17,
            use_animation: 17,
            use_style: UseStyle::DrinkLong,
            consumable: true,
            heal_life: 50,
            value: 300,
            ..base_fallback_item(id, 30)
        },
        36 => ItemDef {
            create_tile: Some(raw_tile(18)),
            consumable: true,
            ..base_fallback_item(id, 99)
        },
        43 => ItemDef {
            damage: 4,
            knockback: 4.0,
            crit: 4,
            use_time: 29,
            use_animation: 29,
            use_style: UseStyle::Shoot,
            shoot: Some(raw_proj(1)),
            shoot_speed: 6.1,
            value: 100,
            use_ammo: 1,
            ..base_fallback_item(id, 1)
        },
        // The loot table currently drops a different ID from the catalog Pwnhammer.
        raw if raw == ITEM_PWNHAMMER || raw == loot::ITEM_PWNHAMMER.get() => ItemDef {
            hammer: 80,
            ..base_fallback_item(id, 1)
        },
        ITEM_COPPER_SHORTSWORD => ItemDef {
            value: 100,
            damage: 7,
            use_time: 12,
            use_animation: 12,
            use_style: UseStyle::Swing,
            auto_reuse: true,
            ..base_fallback_item(id, 1)
        },
        ITEM_COPPER_AXE => ItemDef {
            damage: 3,
            use_time: 20,
            use_animation: 20,
            use_style: UseStyle::Swing,
            auto_reuse: true,
            axe: 35,
            ..base_fallback_item(id, 1)
        },
        ITEM_COPPER_PICKAXE => ItemDef {
            damage: 4,
            use_time: 15,
            use_animation: 15,
            use_style: UseStyle::Swing,
            auto_reuse: true,
            pick: 40,
            ..base_fallback_item(id, 1)
        },
        _ => return None,
    };
    Some(item)
}

fn base_fallback_tile(id: TileId) -> TileDef {
    TileDef {
        id,
        solid: false,
        solid_top: false,
        frame_important: false,
        no_attach: false,
        lava_death: false,
        water_death: false,
        min_pick: 0,
        mine_resist: 0.0,
        light_rgb: [0.0, 0.0, 0.0],
        drop_item: None,
        block_light: false,
    }
}

fn fallback_tile_def(id: TileId) -> Option<TileDef> {
    let tile = match id.get() {
        0 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            drop_item: Some(item_id(2)),
            ..base_fallback_tile(id)
        },
        1 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            drop_item: Some(item_id(3)),
            ..base_fallback_tile(id)
        },
        2 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            ..base_fallback_tile(id)
        },
        4 => TileDef {
            frame_important: true,
            no_attach: true,
            water_death: true,
            lava_death: true,
            drop_item: Some(item_id(8)),
            light_rgb: [1.0, 0.85, 0.55],
            ..base_fallback_tile(id)
        },
        5 => TileDef {
            frame_important: true,
            no_attach: true,
            lava_death: true,
            drop_item: Some(item_id(9)),
            ..base_fallback_tile(id)
        },
        6 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            min_pick: 35,
            drop_item: Some(item_id(11)),
            ..base_fallback_tile(id)
        },
        7 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            drop_item: Some(item_id(12)),
            ..base_fallback_tile(id)
        },
        8 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            min_pick: 55,
            drop_item: Some(item_id(13)),
            ..base_fallback_tile(id)
        },
        9 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            min_pick: 45,
            drop_item: Some(item_id(14)),
            ..base_fallback_tile(id)
        },
        17 => TileDef {
            frame_important: true,
            solid: true,
            solid_top: true,
            block_light: true,
            light_rgb: [1.0, 0.65, 0.3],
            drop_item: Some(item_id(17)),
            ..base_fallback_tile(id)
        },
        18 => TileDef {
            frame_important: true,
            drop_item: Some(item_id(36)),
            ..base_fallback_tile(id)
        },
        19 => TileDef {
            frame_important: true,
            drop_item: Some(item_id(94)),
            ..base_fallback_tile(id)
        },
        21 => TileDef {
            frame_important: true,
            drop_item: Some(item_id(58)),
            ..base_fallback_tile(id)
        },
        30 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            drop_item: Some(item_id(9)),
            ..base_fallback_tile(id)
        },
        215 => TileDef {
            frame_important: true,
            light_rgb: [1.0, 0.65, 0.3],
            drop_item: Some(item_id(966)),
            ..base_fallback_tile(id)
        },
        346 => TileDef {
            solid: true,
            solid_top: true,
            block_light: true,
            min_pick: 200,
            mine_resist: 4.0,
            ..base_fallback_tile(id)
        },
        _ => return None,
    };
    Some(tile)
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
    pixel_tile(player_center(player))
}

fn pixel_tile(center: Vec2) -> IVec2 {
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

fn tile_is_solid(world: &WorldTiles, tile: IVec2) -> bool {
    world
        .get(tile)
        .is_some_and(|cell| cell.active.is_some() && !cell.actuated)
}

fn animation_style(style: UseStyle) -> AnimUseStyle {
    match style {
        UseStyle::None | UseStyle::HiddenAnimation => AnimUseStyle::None,
        UseStyle::Swing | UseStyle::GolfPlay | UseStyle::MowTheLawn => AnimUseStyle::Swing,
        UseStyle::Thrust | UseStyle::Rapier => AnimUseStyle::Thrust,
        UseStyle::HoldUp | UseStyle::RaiseLamp => AnimUseStyle::HoldUp,
        UseStyle::Shoot | UseStyle::Guitar => AnimUseStyle::Shoot,
        UseStyle::EatFood | UseStyle::DrinkLong | UseStyle::DrinkOld | UseStyle::DrinkLiquid => {
            AnimUseStyle::Drink
        }
    }
}

// Approximate atan on the smaller/larger component ratio, then restore the
// quadrant. resolve_aim_direction always returns a nonzero direction.
fn aim_angle(direction: Vec2) -> f32 {
    use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let x = direction.x.abs();
    let y = direction.y.abs();
    let ratio = x.min(y) / x.max(y);
    let mut angle = ratio * (FRAC_PI_4 + 0.273 * (1.0 - ratio));
    if y > x {
        angle = FRAC_PI_2 - angle;
    }
    if direction.x < 0.0 {
        angle = PI - angle;
    }
    angle.copysign(direction.y)
}

fn summoned_boss(summon: BossSummon) -> BossKind {
    match summon {
        BossSummon::KingSlime => BossKind::KingSlime,
        BossSummon::EyeOfCthulhu => BossKind::EyeOfCthulhu,
        BossSummon::EaterOfWorlds => BossKind::EaterOfWorlds,
        BossSummon::BrainOfCthulhu => BossKind::BrainOfCthulhu,
        BossSummon::QueenBee => BossKind::QueenBee,
        BossSummon::TheTwins => BossKind::TheTwins,
        BossSummon::TheDestroyer => BossKind::TheDestroyer,
        BossSummon::SkeletronPrime => BossKind::SkeletronPrime,
        BossSummon::Plantera => BossKind::Plantera,
        BossSummon::MoonLord => BossKind::MoonLord,
    }
}

fn boss_loot_npc_id(kind: BossKind) -> Option<tr_core::NpcId> {
    Some(match kind {
        BossKind::KingSlime => crate::loot::NPC_KING_SLIME,
        BossKind::EyeOfCthulhu => crate::loot::NPC_EYE_OF_CTHULHU,
        BossKind::EaterOfWorlds => crate::loot::NPC_EATER_OF_WORLDS,
        BossKind::BrainOfCthulhu => crate::loot::NPC_BRAIN_OF_CTHULHU,
        BossKind::QueenBee => crate::loot::NPC_QUEEN_BEE,
        BossKind::Skeletron => crate::loot::NPC_SKELETRON,
        BossKind::WallOfFlesh => crate::loot::NPC_WALL_OF_FLESH,
        BossKind::TheTwins => crate::loot::NPC_THE_TWINS,
        BossKind::TheDestroyer => crate::loot::NPC_THE_DESTROYER,
        BossKind::SkeletronPrime => crate::loot::NPC_SKELETRON_PRIME,
        BossKind::Plantera => crate::loot::NPC_PLANTERA,
        BossKind::Golem => crate::loot::NPC_GOLEM,
        BossKind::LunaticCultist => crate::loot::NPC_LUNATIC_CULTIST,
        BossKind::MoonLord => crate::loot::NPC_MOON_LORD,
        BossKind::CelestialPillars => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bosses::BossKind;
    use crate::catalog::GameCatalog;
    use crate::npc::{Npc, vanilla_template};
    use crate::wiring::{MechanismKind, WireColor, WireEvent};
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

    #[test]
    fn catalog_drives_placement_mining_drops_and_pickup() {
        let mut world = WorldTiles::new(20, 14);
        for x in 0..20 {
            assert!(world.set_tile(IVec2::new(x, 10), tile(0)));
        }
        let spawn = IVec2::new(5, 9);
        let mut session = GameSession::from_tiles(world, spawn, 4, 8, 12)
            .with_catalog(GameCatalog::starter_vanilla());
        assert!(session.catalog().is_some());

        let stone_block = item(3);
        assert_eq!(
            session
                .catalog()
                .and_then(|catalog| catalog.item(stone_block))
                .and_then(|def| def.create_tile),
            Some(tile(1))
        );
        assert!(
            session
                .player
                .inventory
                .pickup_item(ItemStack::new(stone_block, 2, 999))
                .is_none()
        );

        let place_pos = IVec2::new(spawn.x + 1, spawn.y);
        let summary = session.step(SessionInput {
            place_tile: Some((place_pos, tile(1))),
            ..SessionInput::default()
        });
        assert_eq!(summary.tiles_placed, 1);
        assert_eq!(session.world.get(place_pos).unwrap().active, Some(tile(1)));
        assert_eq!(session.player.inventory.count_item(stone_block), 1);

        let summary = session.step(SessionInput {
            mine_tile: Some(place_pos),
            ..SessionInput::default()
        });
        assert_eq!(summary.tiles_mined, 1);
        assert_eq!(session.world.get(place_pos).unwrap().active, None);
        assert_eq!(session.dropped_items.active_count(), 1);
        let dropped = session
            .dropped_items
            .items
            .iter()
            .find(|entry| entry.active)
            .expect("mined tile should drop an item");
        assert_eq!(dropped.stack.item_id, stone_block);
        assert_eq!(dropped.stack.stack, 1);

        let mut picked_up = false;
        for _ in 0..180 {
            session.step(SessionInput::default());
            if session.player.inventory.count_item(stone_block) == 2
                && session.dropped_items.active_count() == 0
            {
                picked_up = true;
                break;
            }
        }
        assert!(picked_up, "dropped item should be magnetized and picked up");

        let hard_pos = IVec2::new(spawn.x + 2, spawn.y);
        assert!(session.world.set_tile(hard_pos, tile(346)));
        let summary = session.step(SessionInput {
            mine_tile: Some(hard_pos),
            ..SessionInput::default()
        });
        assert_eq!(summary.tiles_mined, 0);
        assert_eq!(session.world.get(hard_pos).unwrap().active, Some(tile(346)));
    }

    #[test]
    fn shimmer_transmutes_and_decrafts_dropped_items_with_bounce() {
        let mut world = WorldTiles::new(20, 20);
        for x in 0..20 {
            world.set_tile(IVec2::new(x, 15), tile(0));
        }
        let shimmer_pos = IVec2::new(10, 14);
        assert!(world.set_liquid(shimmer_pos, LiquidKind::Shimmer, 255));
        let mut session = GameSession::from_tiles(world, IVec2::new(2, 14), 4, 10, 18);

        let torch = item(ITEM_TORCH);
        assert!(session.dropped_items.spawn(
            Vec2::new(
                shimmer_pos.x as f32 * TILE_SIZE_F32 + 2.0,
                shimmer_pos.y as f32 * TILE_SIZE_F32 - 6.0
            ),
            Vec2::new(0.0, 2.0),
            ItemStack::new(torch, 1, 99),
        ));
        let mut transmuted = false;
        let mut bounced = false;
        for _ in 0..120 {
            session.step(SessionInput::default());
            if let Some(entry) = session
                .dropped_items
                .items
                .iter()
                .find(|entry| entry.active)
                && entry.stack.item_id == item(5353)
            {
                transmuted = true;
                bounced = entry.velocity.y < 0.0;
                break;
            }
        }
        assert!(transmuted, "torch should transmute to Aether Torch");
        assert!(bounced, "transmuted item should bounce upward");

        let mut session = GameSession::from_tiles(
            {
                let mut world = WorldTiles::new(20, 20);
                for x in 0..20 {
                    world.set_tile(IVec2::new(x, 15), tile(0));
                }
                world.set_liquid(shimmer_pos, LiquidKind::Shimmer, 255);
                world
            },
            IVec2::new(2, 14),
            4,
            10,
            18,
        );
        let work_bench = item(ITEM_WORK_BENCH);
        assert!(session.dropped_items.spawn(
            Vec2::new(
                shimmer_pos.x as f32 * TILE_SIZE_F32 + 2.0,
                shimmer_pos.y as f32 * TILE_SIZE_F32 - 6.0
            ),
            Vec2::new(0.0, 2.0),
            ItemStack::new(work_bench, 1, 99),
        ));
        let mut decrafted = false;
        for _ in 0..120 {
            session.step(SessionInput::default());
            if let Some(entry) = session
                .dropped_items
                .items
                .iter()
                .find(|entry| entry.active)
                && entry.stack.item_id == item(ITEM_WOOD)
                && entry.stack.stack == 10
            {
                decrafted = entry.velocity.y < 0.0;
                break;
            }
        }
        assert!(decrafted, "work bench should decraft into wood");
    }

    #[test]
    fn wiring_pulse_toggles_actuator_and_reports_mechanisms() {
        let mut world = WorldTiles::new(10, 6);
        let origin = IVec2::new(1, 2);
        let actuator_pos = IVec2::new(3, 2);
        let torch_pos = IVec2::new(5, 2);
        for x in 1..=5 {
            let cell = world.get_mut(IVec2::new(x, 2)).unwrap();
            WireColor::Red.set_on_cell(cell, true);
        }
        assert!(world.set_tile(actuator_pos, tile(1)));
        world.get_mut(actuator_pos).unwrap().actuator = true;
        assert!(world.set_tile(torch_pos, tile(TILE_TORCH)));
        let mut session = GameSession::from_tiles(world, IVec2::new(1, 4), 2, 4, 5);
        session.wiring.register(torch_pos, MechanismKind::Torch);

        let events = session.trigger_wire(origin, WireColor::Red);
        assert!(events.contains(&WireEvent::ActuatorToggled(actuator_pos, true)));
        assert!(events.contains(&WireEvent::TorchToggled(torch_pos)));
        assert!(session.world.get(actuator_pos).unwrap().actuated);

        let events = session.trigger_wire(origin, WireColor::Red);
        assert!(events.contains(&WireEvent::ActuatorToggled(actuator_pos, false)));
        assert!(events.contains(&WireEvent::TorchToggled(torch_pos)));
        assert!(!session.world.get(actuator_pos).unwrap().actuated);
    }

    #[test]
    fn housing_check_validates_built_room_and_rejects_open_sky() {
        let mut world = WorldTiles::new(12, 12);
        let (ox, oy) = (2usize, 2usize);
        let (interior_w, interior_h) = (6usize, 6usize);
        for y in oy..oy + interior_h + 2 {
            for x in ox..ox + interior_w + 2 {
                let border =
                    x == ox || x == ox + interior_w + 1 || y == oy || y == oy + interior_h + 1;
                let pos = IVec2::new(x as i32, y as i32);
                if border {
                    world.set_tile(pos, tile(1));
                } else {
                    world.set_wall(pos, Some(tr_core::WallId::new(1).unwrap()));
                }
            }
        }
        world.set_tile(
            IVec2::new((ox + interior_w / 2) as i32, (oy + interior_h + 1) as i32),
            tile(10),
        );
        let (ix, iy) = ((ox + 1) as i32, (oy + 1) as i32);
        let bottom = iy + interior_h as i32 - 1;
        world.set_tile(IVec2::new(ix, iy), tile(TILE_TORCH));
        world.set_tile(IVec2::new(ix + 1, bottom), tile(14));
        world.set_tile(IVec2::new(ix + 2, bottom), tile(15));
        let start = IVec2::new(ix + interior_w as i32 / 2, iy + interior_h as i32 / 2);

        let session = GameSession::from_tiles(world, start, 4, 8, 10);
        let report = session.check_housing(start);
        assert!(report.is_ok());
        assert_eq!(report.interior_tiles, 36);
        assert_eq!(report.home_tile, IVec2::new(3, 9));
        assert_eq!(report.unwrap().evil_score, 0);

        let sky_session =
            GameSession::from_tiles(WorldTiles::new(10, 10), IVec2::new(5, 5), 4, 8, 9);
        let sky = sky_session.check_housing(IVec2::new(5, 3));
        assert!(sky.is_err());
        assert_eq!(sky.unwrap_err(), HousingError::OutOfBounds);
        assert!(matches!(sky.err(), Some(HousingError::OutOfBounds)));
    }

    #[test]
    fn boss_encounter_spawns_and_steps_through_session() {
        let mut world = WorldTiles::new(30, 20);
        for x in 0..30 {
            world.set_tile(IVec2::new(x, 15), tile(0));
        }
        let mut session = GameSession::from_tiles(world, IVec2::new(10, 14), 4, 10, 18);
        assert!(session.active_boss.is_none());
        assert!(session.spawn_boss(BossKind::KingSlime));
        let encounter = session.active_boss.as_ref().unwrap();
        assert_eq!(encounter.kind, BossKind::KingSlime);
        assert_eq!(encounter.timer, 0);
        assert!(encounter.living_parts() > 0);
        assert!(!session.spawn_boss(BossKind::Skeletron));

        session.step(SessionInput::default());
        let encounter = session.active_boss.as_ref().unwrap();
        assert_eq!(encounter.kind, BossKind::KingSlime);
        assert_eq!(encounter.timer, 1);
        assert!(encounter.phase.is_alive());
        assert!(
            encounter
                .parts
                .iter()
                .all(|part| part.position.x.is_finite() && part.position.y.is_finite())
        );
    }

    #[test]
    fn catalog_item_use_heals_consumes_and_shoots() {
        let mut world = WorldTiles::new(20, 14);
        for x in 0..20 {
            world.set_tile(IVec2::new(x, 10), tile(0));
        }
        let mut session = GameSession::from_tiles(world, IVec2::new(5, 9), 4, 8, 12)
            .with_catalog(GameCatalog::starter_vanilla());
        let potion = item(28);
        assert!(
            session
                .player
                .inventory
                .pickup_item(ItemStack::new(potion, 2, 30))
                .is_none()
        );
        session.player.vitals.life = 50;
        assert!(session.use_item(potion, Vec2::ZERO));
        assert_eq!(session.player.vitals.life, 100);
        assert_eq!(session.player.inventory.count_item(potion), 1);
        assert!(!session.use_item(potion, Vec2::ZERO));
        for _ in 0..17 {
            session.step(SessionInput::default());
        }
        assert!(session.use_item(potion, Vec2::ZERO));
        assert_eq!(session.player.inventory.count_item(potion), 0);
        for _ in 0..17 {
            session.step(SessionInput::default());
        }

        let bow = item(43);
        assert!(
            session
                .player
                .inventory
                .pickup_item(ItemStack::new(bow, 1, 1))
                .is_none()
        );
        let before = session.projectiles.active_count();
        assert!(session.use_item_at(bow, Vec2::new(1.0, 0.0)));
        assert_eq!(session.projectiles.active_count(), before + 1);
    }

    fn flat_session(width: usize, height: usize, floor_y: i32, spawn_x: i32) -> GameSession {
        let mut world = WorldTiles::new(width, height);
        for x in 0..width as i32 {
            world.set_tile(IVec2::new(x, floor_y), tile(0));
        }
        GameSession::from_tiles(
            world,
            IVec2::new(spawn_x, floor_y - 1),
            floor_y / 2,
            floor_y,
            height as i32 - 1,
        )
    }

    #[test]
    fn coin_purse_makes_exact_change_and_consolidates_all_denominations() {
        let mut session = flat_session(24, 18, 12, 10);
        session.player.inventory.slots[9] = Some(ItemStack::new(item(73), 1, 100));
        assert_eq!(session.player_copper_balance(), 10_000);
        assert!(session.spend_player_copper(150));
        assert_eq!(session.player.inventory.count_item(item(73)), 0);
        assert_eq!(session.player.inventory.count_item(item(72)), 98);
        assert_eq!(session.player.inventory.count_item(item(71)), 50);
        session.give_player_copper(990_150);
        assert_eq!(session.player_copper_balance(), 1_000_000);
        assert_eq!(session.player.inventory.count_item(item(74)), 1);
        let before = session.player.inventory.clone();
        assert!(!session.spend_player_copper(1_000_001));
        session.give_player_copper(u64::MAX);
        assert_eq!(session.player.inventory, before);
        assert!(session.spend_player_copper(1_000_000));
        assert_eq!(session.player_copper_balance(), 0);
        assert_eq!(
            session.player.inventory.count_item(item(8)),
            u32::from(STARTER_TORCHES)
        );
    }

    #[test]
    fn merchant_charges_the_live_price_and_buys_back_a_whole_stack() {
        let mut session = flat_session(24, 18, 12, 10).with_catalog(GameCatalog::starter_vanilla());
        let merchant = NpcId::new(17).unwrap();
        let biome = TownBiome::Forest;
        let neighbors = [NpcId::new(22).unwrap()];
        let shop = session.open_npc_shop(merchant, biome, &neighbors);
        let potion = item(28);
        let entry = shop
            .entries
            .iter()
            .find(|entry| entry.item_id == potion)
            .unwrap();
        let mult = calculate_happiness(merchant, biome, &neighbors).price_multiplier;
        assert_eq!(entry.base_price_copper, (300.0 * mult + 0.5) as u32);
        assert!(entry.base_price_copper < 300);
        assert!(!session.buy_from_npc(merchant, biome, &neighbors, potion, 1));
        session.give_player_copper(10_000);
        assert!(!session.buy_from_npc(merchant, biome, &neighbors, potion, 0));
        assert!(!session.buy_from_npc(merchant, biome, &neighbors, item(88), 1));
        assert!(session.buy_from_npc(merchant, biome, &neighbors, potion, 3));
        let paid = 3 * u64::from(entry.base_price_copper);
        assert_eq!(session.player_copper_balance(), 10_000 - paid);
        assert_eq!(session.player.inventory.count_item(potion), 3);
        let slot = session
            .player
            .inventory
            .slots
            .iter()
            .position(|slot| slot.is_some_and(|s| s.item_id == potion))
            .unwrap();
        assert_eq!(session.sell_to_npc(slot, 0.9), Some(162));
        assert_eq!(session.player_copper_balance(), 10_000 - paid + 162);
        assert_eq!(session.player.inventory.count_item(potion), 0);
        session.events.day_time = false;
        assert!(
            session
                .open_npc_shop(merchant, biome, &neighbors)
                .entries
                .iter()
                .any(|entry| entry.item_id == item(88))
        );
    }

    #[test]
    fn full_inventory_rolls_back_partial_purchases_change_and_sales() {
        let mut session = flat_session(24, 18, 12, 10);
        let merchant = NpcId::new(17).unwrap();
        session.give_player_copper(10_000);
        session.player.inventory.slots[..crate::inventory::MAIN_SLOTS].fill(Some(ItemStack::new(
            item(28),
            30,
            30,
        )));
        session.player.inventory.slots[0].as_mut().unwrap().stack = 29;
        let before = session.player.inventory.clone();
        assert!(!session.buy_from_npc(merchant, TownBiome::Forest, &[], item(28), 2));
        assert_eq!(session.player.inventory, before);
        for slot in &mut session.player.inventory.slots {
            slot.get_or_insert(ItemStack::new(item(9), 1, 999));
        }
        session.player.inventory.slots[0] = Some(ItemStack::new(item(28), 2, 30));
        let before = session.player.inventory.clone();
        assert!(!session.spend_player_copper(1));
        assert_eq!(session.sell_to_npc(0, 1.0), None);
        assert_eq!(session.player.inventory, before);
    }

    #[test]
    fn nurse_charges_the_quoted_debuffs_preserves_buffs_and_shows_actual_healing() {
        let mut session = flat_session(24, 18, 12, 10).with_catalog(GameCatalog::starter_vanilla());
        session.events.defeat_boss(BossProgression::WALL_OF_FLESH);
        session.events.defeat_boss(BossProgression::PLANTERA);
        let biome = TownBiome::Hallow;
        let neighbors = [NpcId::new(19).unwrap()];
        let poison = tr_core::BuffId::new(20).unwrap();
        let venom = tr_core::BuffId::new(70).unwrap();
        let regen = tr_core::BuffId::new(2).unwrap();
        for id in [poison, venom, regen] {
            assert!(session.player.buffs.add(id, 90));
        }
        session.player.vitals.life -= 40;
        let before = session.player.clone();
        assert_eq!(session.nurse_heal_player(biome, &neighbors), None);
        assert_eq!(session.player, before);
        assert!(!has_text(&session, CombatTextKind::HealLife, 40));
        session.give_player_copper(10_000);
        let mult = calculate_happiness(NpcId::new(18).unwrap(), biome, &neighbors).price_multiplier;
        let expected = npc_dialogue::quote_nurse_heal(40, 2, ProgressionTier::PostPlantera, mult);
        assert_eq!(session.nurse_heal_player(biome, &neighbors), Some(expected));
        assert_eq!(
            session.player_copper_balance(),
            10_000 - u64::from(expected.cost_copper)
        );
        assert_eq!(session.player.vitals.life, session.player.vitals.max_life);
        assert_eq!(session.player.buffs.len(), 1);
        assert_eq!(session.player.buffs.remaining_ticks(regen), Some(90));
        assert!(has_text(&session, CombatTextKind::HealLife, 40));
        assert_eq!(session.nurse_heal_player(biome, &neighbors), None);
    }

    #[test]
    fn goblin_prices_the_current_prefix_and_only_rolls_after_payment() {
        let mut session = flat_session(24, 18, 12, 10).with_catalog(GameCatalog::starter_vanilla());
        session.player.inventory.slots[4] = Some(ItemStack::new(item(24), 1, 1));
        let biome = TownBiome::Underground;
        let neighbors = [NpcId::new(124).unwrap()];
        let category = PrefixCategory::Melee;
        let mult =
            calculate_happiness(NpcId::new(107).unwrap(), biome, &neighbors).price_multiplier;
        let rng = session.reforge_rng;
        assert_eq!(
            session.goblin_reforge_slot(4, category, biome, &neighbors),
            None
        );
        assert_eq!(session.reforge_rng, rng);
        session.give_player_copper(10_000);
        let mut current = None;
        for _ in 0..3 {
            let before = session.player_copper_balance();
            let expected = npc_dialogue::reforge_cost_copper(500, current, mult);
            let (prefix, cost) = session
                .goblin_reforge_slot(4, category, biome, &neighbors)
                .unwrap();
            assert_ne!(Some(prefix), current);
            assert!(npc_dialogue::prefixes_for_category(category).contains(&prefix));
            assert_eq!(
                session.player.inventory.slots[4].unwrap().prefix,
                Some(prefix)
            );
            assert_eq!(cost, u64::from(expected));
            assert_eq!(session.player_copper_balance(), before - cost);
            current = Some(prefix);
        }
    }

    #[test]
    fn guide_finds_the_torch_recipe_using_gel() {
        let session = flat_session(24, 18, 12, 10);
        let recipes = session.guide_recipes_for_material(loot::ITEM_GEL);
        assert!(recipes.iter().any(|&index| {
            let recipe = &session.recipes.recipes()[index];
            recipe.output_item == item(ITEM_TORCH) && recipe.output_count == 3
        }));
    }

    fn stone_session() -> GameSession {
        let mut session = flat_session(64, 48, 12, 32);
        for y in 12..48 {
            for x in 0..64 {
                session.world.set_tile(IVec2::new(x, y), tile(1));
            }
        }
        session
    }

    fn defeat_wall(session: &mut GameSession) -> SessionTickSummary {
        assert!(session.spawn_boss(BossKind::WallOfFlesh));
        let boss = session.active_boss.as_mut().unwrap();
        assert!(boss.damage_part(0, 100_000) > 0);
        session.step(SessionInput::default())
    }

    #[test]
    fn wall_defeat_converts_both_arms_once_and_unlocks_shop_stock() {
        let mut session = stone_session();
        let steampunker = NpcId::new(178).unwrap();
        let sells_sprayer = |s: &GameSession| {
            s.open_npc_shop(steampunker, TownBiome::Forest, &[])
                .entries
                .iter()
                .any(|entry| entry.item_id == item(779))
        };
        assert!(!sells_sprayer(&session));
        assert!(session.last_hardmode_report.is_none());
        let summary = defeat_wall(&mut session);
        assert!(
            summary
                .events
                .contains(&WorldEventNotice::HardmodeActivated)
        );
        assert!(session.events.progression.is_hardmode());
        assert!(sells_sprayer(&session));
        let report = session.last_hardmode_report.unwrap();
        assert!(report.evil_converted > 0 && report.hallow_converted > 0);
        let count = |raw| {
            session
                .world
                .cells()
                .iter()
                .filter(|cell| cell.active == Some(tile(raw)))
                .count() as u32
        };
        assert_eq!(count(25), report.evil_converted);
        assert_eq!(count(117), report.hallow_converted);
        let rng = session.hardmode_rng.clone();
        assert!(
            !defeat_wall(&mut session)
                .events
                .contains(&WorldEventNotice::HardmodeActivated)
        );
        assert_eq!(session.last_hardmode_report, Some(report));
        assert_eq!(session.hardmode_rng, rng);
    }

    #[test]
    fn generated_crimson_world_keeps_its_evil_on_wall_defeat() {
        let generated = generate_world(WorldGenConfig::new(
            329,
            WorldSize::Custom {
                width: WIDTH,
                height: HEIGHT,
            },
            EvilKind::Crimson,
        ));
        let mut session = GameSession::from_generated(generated);
        let crimstone = |s: &GameSession| {
            s.world
                .cells()
                .iter()
                .filter(|cell| cell.active == Some(tile(203)))
                .count()
        };
        let before = crimstone(&session);
        defeat_wall(&mut session);
        assert!(crimstone(&session) > before);
    }

    #[test]
    fn altar_requires_hardmode_and_a_held_hammer_and_seeds_ore_once() {
        let mut session = stone_session();
        let pos = IVec2::new(35, 11);
        session.world.set_tile(pos, tile(hardmode::ALTAR_TILE_ID));
        session.player.inventory.slots[0] = Some(ItemStack::new(loot::ITEM_PWNHAMMER, 1, 1));
        let rng = session.hardmode_rng.clone();
        assert!(session.smash_altar(pos).is_none());
        session.events.defeat_boss(BossProgression::WALL_OF_FLESH);
        session.player.inventory.select_hotbar(3);
        assert!(!session.mine_tile(pos));
        let mut weak = base_fallback_item(item(7), 1);
        weak.hammer = 79;
        let mut catalog = GameCatalog::default();
        catalog.items.push(weak);
        session.set_catalog(catalog);
        session.player.inventory.slots[3] = Some(ItemStack::new(item(7), 1, 1));
        assert!(session.smash_altar(pos).is_none());
        session.player.inventory.select_hotbar(0);
        assert!(session.smash_altar(IVec2::new(35, 12)).is_none());
        assert_eq!(session.hardmode_rng, rng);
        let report = session.smash_altar(pos).unwrap();
        assert_eq!(session.world.get(pos).unwrap().active, None);
        assert_eq!(session.hardmode_ores.tier1_ore, Some(report.ore));
        assert!(report.tiles_placed > 0);
        assert_eq!(
            session
                .world
                .cells()
                .iter()
                .filter(|cell| cell.active == Some(report.ore.tile_id()))
                .count(),
            report.tiles_placed as usize
        );
        assert!(session.smash_altar(pos).is_none());
        assert_eq!(session.hardmode_ores.altars_smashed, 1);

        session.world.set_tile(pos, tile(hardmode::ALTAR_TILE_ID));
        session.player.inventory.slots[0] = Some(ItemStack::new(item(ITEM_PWNHAMMER), 1, 1));
        let summary = session.step(SessionInput {
            mine_tile: Some(pos),
            ..SessionInput::default()
        });
        assert_eq!(summary.tiles_mined, 1);
        assert_eq!(session.hardmode_ores.altars_smashed, 2);
    }

    #[test]
    fn spread_requires_opt_in_and_hardmode_and_uses_plantera_rate() {
        let mut session = stone_session();
        session.world.set_tile(IVec2::new(30, 20), tile(25));
        let mut rng = session.hardmode_rng.clone();
        assert!(!session.hardmode_spread_enabled);
        session.hardmode_spread_enabled = true;
        session.tick = HARDMODE_SPREAD_INTERVAL - 1;
        session.step(SessionInput::default());
        assert_eq!(session.hardmode_rng, rng);
        session.events.defeat_boss(BossProgression::WALL_OF_FLESH);
        session.hardmode_spread_enabled = false;
        session.tick = 2 * HARDMODE_SPREAD_INTERVAL - 1;
        session.step(SessionInput::default());
        assert_eq!(session.hardmode_rng, rng);
        session.hardmode_spread_enabled = true;
        session.events.defeat_boss(BossProgression::PLANTERA);
        session.tick = 3 * HARDMODE_SPREAD_INTERVAL - 2;
        session.step(SessionInput::default());
        assert_eq!(session.hardmode_rng, rng);
        let mut expected = session.world.clone();
        assert!(hardmode::step_biome_spread(&mut expected, true, &mut rng).converted > 0);
        session.step(SessionInput::default());
        assert_eq!(session.world.cells(), expected.cells());
        assert_eq!(session.hardmode_rng, rng);
    }

    #[test]
    fn green_solution_cleanses_only_in_the_aimed_cone() {
        let mut session = flat_session(90, 24, 16, 12);
        let center = player_tile(&session.player);
        let ahead = IVec2::new(center.x + 2, center.y);
        let behind = IVec2::new(center.x - 2, center.y);
        let far = IVec2::new(center.x + 61, center.y);
        for pos in [ahead, behind, far] {
            session.world.set_tile(pos, tile(25));
        }
        assert_eq!(
            session.use_clentaminator(IVec2::new(1, 0), ClentaminatorSolution::Green),
            1
        );
        assert_eq!(session.world.get(ahead).unwrap().active, Some(tile(1)));
        for pos in [behind, far] {
            assert_eq!(session.world.get(pos).unwrap().active, Some(tile(25)));
        }
    }

    fn has_text(session: &GameSession, kind: CombatTextKind, value: i32) -> bool {
        session
            .combat_text
            .texts()
            .iter()
            .any(|text| text.active && text.kind == kind && text.value == value)
    }

    #[test]
    fn mining_and_combat_effects_replay_and_expire_without_changing_loot() {
        let mut a = flat_session(30, 20, 15, 10);
        let mut b = a.clone();
        let pos = IVec2::new(7, 15);
        for session in [&mut a, &mut b] {
            let summary = session.step(SessionInput {
                mine_tile: Some(pos),
                ..SessionInput::default()
            });
            assert_eq!(summary.tiles_mined, 1);
            let mined = session.dust.active_count();
            assert!(mined > 0);
            assert!(
                session
                    .dust
                    .dust()
                    .iter()
                    .filter(|dust| dust.active)
                    .all(|dust| pixel_tile(dust.position) == pos)
            );
            let slime = Npc::new(
                vanilla_template(NpcId::new(1).unwrap()),
                Vec2::new(192.0, 216.0),
            );
            let target = slime.center();
            assert_eq!(session.npcs.spawn(slime), Some(0));
            session.step(SessionInput {
                use_projectile: Some((raw_proj(1), target, 5)),
                ..SessionInput::default()
            });
            assert_eq!(session.npcs.get(0).unwrap().life, 20);
            assert!(has_text(session, CombatTextKind::DamageEnemy, 5));
            assert!(session.dust.active_count() > mined);
            assert!(session.gore.is_empty());
            let weapon = ItemDef {
                damage: 10,
                crit: 100,
                ..base_fallback_item(item(24), 1)
            };
            assert!(session.melee_strike(&weapon));
            assert!(has_text(session, CombatTextKind::CritEnemy, 20));
            assert!(!session.gore.is_empty());
            assert_eq!(session.npcs.active_count(), 0);
            for drop in [item(23), item(71)] {
                assert!(
                    session
                        .dropped_items
                        .items
                        .iter()
                        .any(|entry| entry.active && entry.stack.item_id == drop)
                );
            }
        }
        for elapsed in 0..=180 {
            if matches!(elapsed, 0 | 30 | 120 | 180) {
                assert_eq!(a.dust, b.dust);
                assert_eq!(a.gore, b.gore);
                assert_eq!(a.combat_text, b.combat_text);
                assert_eq!(a.particle_rng, b.particle_rng);
            }
            if elapsed < 180 {
                assert_eq!(
                    a.step(SessionInput::default()),
                    b.step(SessionInput::default())
                );
            }
        }
        assert!(a.dust.is_empty() && a.gore.is_empty() && a.combat_text.is_empty());
    }

    #[test]
    fn armor_reduces_hostile_projectile_damage_and_immunity_blocks_contact() {
        let mut session = flat_session(30, 20, 15, 10);
        session.player.inventory.armor =
            [123, 124, 125].map(|id| Some(ItemStack::new(item(id), 1, 1)));
        let center = player_center(&session.player);
        session.spawn_boss_projectile(BossProjectileSpawn {
            origin: center,
            velocity: Vec2::ZERO,
            damage: 20,
            proj_id: raw_proj(1),
        });
        session.step(SessionInput::default());
        assert_eq!(session.equip_stats.defense, 16);
        assert_eq!(session.player.vitals.life, 88);
        assert!(has_text(&session, CombatTextKind::DamagePlayer, 12));
        assert!(!session.dust.is_empty());
        let zombie = Npc::new(
            vanilla_template(NpcId::new(3).unwrap()),
            session.player.body.position,
        );
        session.npcs.spawn(zombie);
        session.step(SessionInput::default());
        assert_eq!(session.player.vitals.life, 88);
        session.player_immune_ticks = 1;
        session.step(SessionInput::default());
        assert_eq!(session.player.vitals.life, 82);
        assert!(has_text(&session, CombatTextKind::DamagePlayer, 6));
    }

    #[test]
    fn consumables_apply_upgrades_sickness_and_summons_only_on_success() {
        use crate::item_behaviors::POTION_SICKNESS_TICKS;
        let mut session = flat_session(30, 20, 15, 10);
        let crystal = item(29);
        let potion = item(188);
        let eye = item(43);
        assert_eq!(
            session.use_consumable(crystal),
            ConsumableOutcome::NotConsumable
        );
        for id in [crystal, potion, potion, eye, eye] {
            session.grant_player_item(id, 1);
        }
        assert_eq!(session.player.vitals.max_life, 100);
        assert_eq!(session.use_consumable(crystal), ConsumableOutcome::Used);
        assert_eq!(session.player.inventory.count_item(crystal), 0);
        assert_eq!(session.player.vitals.max_life, 120);
        assert_eq!(session.equip_stats.max_life_bonus, 20);
        assert_eq!(session.upgrades.life_crystals, 1);
        session.player.vitals.life = 50;
        assert_eq!(session.use_consumable(potion), ConsumableOutcome::Used);
        assert_eq!(session.player.vitals.life, 120);
        assert!(has_text(&session, CombatTextKind::HealLife, 70));
        let sickness = tr_core::BuffId::new(21).unwrap();
        assert_eq!(
            session.player.buffs.remaining_ticks(sickness),
            Some(POTION_SICKNESS_TICKS)
        );
        assert_eq!(
            session.use_consumable(potion),
            ConsumableOutcome::OnCooldown
        );
        assert_eq!(session.player.inventory.count_item(potion), 1);
        session.step(SessionInput::default());
        assert_eq!(session.player_anim.body_frame, 2);
        assert_eq!(
            session.player.buffs.remaining_ticks(sickness),
            Some(POTION_SICKNESS_TICKS - 1)
        );
        assert_eq!(session.use_consumable(eye), ConsumableOutcome::WrongTime);
        assert_eq!(session.player.inventory.count_item(eye), 2);
        assert!(session.active_boss.is_none());
        session.events.day_time = false;
        assert_eq!(
            session.use_consumable(eye),
            ConsumableOutcome::Summoned(BossSummon::EyeOfCthulhu)
        );
        assert_eq!(
            session.active_boss.as_ref().unwrap().kind,
            BossKind::EyeOfCthulhu
        );
        assert_eq!(session.use_consumable(eye), ConsumableOutcome::NotReady);
        assert_eq!(session.player.inventory.count_item(eye), 1);
    }

    #[test]
    fn permanent_upgrades_buff_potions_and_live_biome_validation() {
        let mut session = flat_session(40, 30, 15, 20);
        for id in [1291, 109, 189, 292, 70] {
            session.grant_player_item(item(id), 1);
        }
        assert_eq!(
            session.use_consumable(item(1291)),
            ConsumableOutcome::NotReady
        );
        session.upgrades.life_crystals = PermanentUpgrades::MAX_LIFE_CRYSTALS;
        assert_eq!(session.use_consumable(item(1291)), ConsumableOutcome::Used);
        assert_eq!(session.use_consumable(item(109)), ConsumableOutcome::Used);
        session.player.vitals.mana = 0;
        assert_eq!(session.use_consumable(item(189)), ConsumableOutcome::Used);
        assert_eq!(session.use_consumable(item(292)), ConsumableOutcome::Used);
        session.step(SessionInput::default());
        assert_eq!(session.player.vitals.max_life, 405);
        assert_eq!(session.player.vitals.max_mana, 40);
        assert_eq!(session.player.vitals.mana, 40);
        for buff in [94, 5] {
            assert!(
                session
                    .player
                    .buffs
                    .has_buff(tr_core::BuffId::new(buff).unwrap())
            );
        }
        assert_eq!(
            session.use_consumable(item(70)),
            ConsumableOutcome::WrongBiome
        );
        for x in 0..40 {
            for y in 16..24 {
                session.world.set_tile(IVec2::new(x, y), tile(25));
            }
        }
        assert_eq!(
            session.use_consumable(item(70)),
            ConsumableOutcome::Summoned(BossSummon::EaterOfWorlds)
        );
        assert_eq!(session.player.inventory.count_item(item(70)), 0);
    }

    #[test]
    fn imported_vitals_survive_ticks_and_gain_each_upgrade_once() {
        let mut session = flat_session(30, 20, 15, 10);
        session.player.vitals = Vitals::new(400, 60);
        session.step(SessionInput::default());
        assert_eq!(session.player.vitals, Vitals::new(400, 60));
        for id in [1291, 109] {
            session.grant_player_item(item(id), 1);
            assert_eq!(session.use_consumable(item(id)), ConsumableOutcome::Used);
        }
        session.recompute_equipment();
        session.step(SessionInput::default());
        assert_eq!(session.player.vitals, Vitals::new(405, 80));
    }

    #[test]
    fn biome_refresh_and_opt_in_spawning_follow_the_same_seed_and_budget() {
        let mut a = flat_session(36, 24, 14, 18);
        assert!(!a.auto_spawn_enabled);
        assert!(!a.refresh_biome().has(BiomeFlags::JUNGLE));
        let initial_rng = a.spawner_rng.clone();
        for x in 0..36 {
            for y in 15..19 {
                a.world.set_tile(IVec2::new(x, y), tile(60));
            }
        }
        for _ in 0..29 {
            a.step(SessionInput::default());
        }
        assert!(!a.current_biome.has(BiomeFlags::JUNGLE));
        a.step(SessionInput::default());
        assert!(a.current_biome.has(BiomeFlags::JUNGLE));
        assert_eq!(a.refresh_biome().jungle, 144);
        assert_eq!(a.spawner_rng, initial_rng);
        let mut b = a.clone();
        a.set_auto_spawn(true);
        b.set_auto_spawn(true);
        // Extra visual draws must not change the chosen pocket or NPC.
        b.particle_rng.next_u64();
        let interval = compute_spawn_budget(a.current_biome.depth, &SpawnModifiers::default())
            .spawn_interval_ticks as u64;
        for elapsed in 1..=interval {
            let summary = a.step(SessionInput::default());
            assert_eq!(summary, b.step(SessionInput::default()));
            assert_eq!(summary.active_npcs, usize::from(elapsed == interval));
        }
        assert_eq!(a.npcs.slots, b.npcs.slots);
        assert_eq!(a.spawner_rng, b.spawner_rng);
        assert_ne!(a.spawner_rng, initial_rng);
        let npc = a.npcs.get(0).unwrap();
        assert!(matches!(npc.npc_id.get(), 42 | 153));
        assert!(!npc.friendly);
        assert!((npc.center().x - player_center(&a.player).x).abs() > 6.0 * TILE_SIZE_F32);
        a.set_auto_spawn(false);
        let disabled_rng = a.spawner_rng.clone();
        for _ in 0..interval {
            a.step(SessionInput::default());
        }
        assert_eq!(a.spawner_rng, disabled_rng);
    }

    #[test]
    fn player_animation_tracks_locomotion_and_equipped_extra_jump() {
        use crate::player_anim::{FRAME_IDLE, FRAME_JUMP, FRAME_WALK_FIRST, FRAME_WALK_LAST};
        let mut session = flat_session(36, 36, 25, 12);
        session.player.inventory.accessories[0] = Some(ItemStack::new(item(53), 1, 1));
        session.step(SessionInput::default());
        assert_eq!(session.equip_stats.extra_jumps, 1);
        assert_eq!(session.player_anim.leg_frame, FRAME_IDLE);
        session.step(SessionInput {
            move_input: MoveInput {
                move_x: 1.0,
                ..MoveInput::default()
            },
            ..SessionInput::default()
        });
        assert!((FRAME_WALK_FIRST..=FRAME_WALK_LAST).contains(&session.player_anim.leg_frame));
        let jump = SessionInput {
            move_input: MoveInput {
                jump: true,
                jump_pressed: true,
                ..MoveInput::default()
            },
            ..SessionInput::default()
        };
        session.step(jump);
        assert_eq!(session.player_anim.leg_frame, FRAME_JUMP);
        for _ in 0..18 {
            session.step(SessionInput::default());
        }
        assert!(session.player.body.velocity.y > 0.0);
        session.step(jump);
        let speed = session.player.body.velocity.y;
        assert!(speed < 0.0);
        session.recompute_equipment();
        session.step(SessionInput::default());
        session.step(jump);
        assert!(session.player.body.velocity.y > speed);
        session.player.inventory.accessories[0] = None;
        session.recompute_equipment();
        assert_eq!(session.equip_stats.extra_jumps, 0);
    }

    #[test]
    fn player_pose_follows_use_cooldown_water_and_mount() {
        use crate::player_anim::{FRAME_IDLE, FRAME_SIT_MOUNT, FRAME_SWIM_CLIMB};
        let mut session = flat_session(30, 20, 15, 10);
        assert!(session.use_item(item(43), Vec2::new(-1.0, 0.0)));
        for _ in 0..29 {
            session.step(SessionInput::default());
            assert_eq!(session.player_anim.body_frame, 2);
            assert!(!session.player_anim.facing_right);
        }
        session.step(SessionInput::default());
        assert_eq!(session.player_anim.body_frame, FRAME_IDLE);
        let center = player_tile(&session.player);
        session.world.set_liquid(center, LiquidKind::Water, 255);
        session.step(SessionInput::default());
        assert_eq!(session.player_anim.body_frame, FRAME_SWIM_CLIMB);
        session.equip_mount(Some(MountKind::Jump));
        session.step(SessionInput::default());
        assert_eq!(session.player_anim.body_frame, FRAME_SIT_MOUNT);
    }

    fn synthetic_trrec1_book(
        output: u16,
        output_count: u16,
        ingredient: u16,
        ingredient_count: u16,
    ) -> VanillaRecipeBook {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"TRREC1\0\0");
        bytes.extend_from_slice(&tr_core::CUR_RELEASE.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&output.to_le_bytes());
        bytes.extend_from_slice(&output_count.to_le_bytes());
        bytes.push(0);
        bytes.push(1);
        bytes.extend_from_slice(&ingredient.to_le_bytes());
        bytes.extend_from_slice(&ingredient_count.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.push(0);
        VanillaRecipeBook::decode_binary(&bytes).expect("synthetic TRREC1 should decode")
    }

    #[test]
    fn npc_death_spawns_vanilla_loot_database_drops() {
        let mut session = flat_session(30, 20, 15, 10);
        let slime_id = NpcId::new(1).unwrap();
        let template = vanilla_template(slime_id);
        let npc = Npc::new(template, Vec2::new(200.0, 100.0));
        assert_eq!(session.npcs.spawn(npc), Some(0));

        session.apply_npc_hit(0, 10_000, Vec2::ZERO);
        assert!(!session.npcs.get(0).unwrap().active);
        let has_gel = session
            .dropped_items
            .items
            .iter()
            .any(|entry| entry.active && entry.stack.item_id == item(23));
        let has_copper = session
            .dropped_items
            .items
            .iter()
            .any(|entry| entry.active && entry.stack.item_id == item(71));
        assert!(has_gel, "blue slime should drop gel from LootDatabase");
        assert!(has_copper, "blue slime should drop copper coins");
    }

    #[test]
    fn load_vanilla_recipe_book_enables_crafting_inside_session() {
        let mut session = flat_session(20, 14, 10, 5);
        let book = synthetic_trrec1_book(8, 3, 9, 1);
        assert_eq!(book.recipes().len(), 1);

        session.load_vanilla_recipe_book(&book);
        assert_eq!(session.recipes.len(), 1);
        assert!(!session.recipes.is_empty());

        let wood = item(9);
        let torch = item(8);
        let torches_before = session.player.inventory.count_item(torch);
        assert!(
            session
                .player
                .inventory
                .pickup_item(ItemStack::new(wood, 1, 999))
                .is_none()
        );
        assert_eq!(session.craft(0), Some((torch, 3)));
        assert_eq!(
            session.player.inventory.count_item(torch),
            torches_before + 3
        );
        assert_eq!(session.player.inventory.count_item(wood), 0);
    }

    #[test]
    fn grapple_hook_launches_latches_and_pulls_in_session_step() {
        let mut session = flat_session(30, 20, 15, 10);
        for y in 8..=14 {
            assert!(session.world.set_tile(IVec2::new(14, y), tile(1)));
        }
        let start_x = session.player.body.position.x;
        assert!(session.launch_grapple(HookKind::GrapplingHook, Vec2::new(1.0, 0.0)));

        let mut latched = false;
        for _ in 0..20 {
            session.step(SessionInput::default());
            if session
                .grapple
                .as_ref()
                .is_some_and(|grapple| grapple.latched_count() > 0)
            {
                latched = true;
                break;
            }
        }
        assert!(latched, "grapple arm should latch onto the wall tile");
        let latched_x = session.player.body.position.x;
        for _ in 0..5 {
            session.step(SessionInput::default());
        }
        assert!(
            session.player.body.position.x > latched_x,
            "latched grapple should pull the player toward the wall"
        );
        assert!(session.player.body.position.x > start_x);
    }

    #[test]
    fn fishing_cast_wait_bite_reel_adds_catch_to_inventory() {
        let mut session = flat_session(20, 14, 10, 5);
        let conditions = FishingConditions {
            rod_power: 1000,
            bait_power: 10,
            pond_size: 300,
            ..FishingConditions::default()
        };
        assert!(session.cast_fishing_line(conditions));
        assert!(matches!(
            session.fishing.state(),
            BobberState::Casting { .. }
        ));

        let mut bit = false;
        for _ in 0..1000 {
            session.step(SessionInput::default());
            if matches!(session.fishing.state(), BobberState::Biting { .. }) {
                bit = true;
                break;
            }
        }
        assert!(bit, "fishing bobber should reach Biting");
        let pending = match session.fishing.state() {
            BobberState::Biting { pending_catch, .. } => pending_catch,
            _ => panic!("expected biting state"),
        };
        let caught_item = pending.item_id().expect("default water catch is an item");
        let before = session.player.inventory.count_item(caught_item);
        let outcome = session
            .reel_fishing_line()
            .expect("reel should land the pending catch");
        assert_eq!(outcome, pending);
        assert!(session.player.inventory.count_item(caught_item) > before);
    }

    #[test]
    fn mount_and_wings_equip_and_step_in_session() {
        let mut session = flat_session(40, 40, 20, 10);
        assert!(session.player.body.on_ground);

        session.equip_mount(Some(MountKind::Jump));
        assert_eq!(
            session.active_mount.as_ref().unwrap().id.kind(),
            MountKind::Jump
        );
        let start_x = session.player.body.position.x;
        for _ in 0..10 {
            session.step(SessionInput {
                move_input: MoveInput {
                    move_x: 1.0,
                    ..MoveInput::default()
                },
                ..SessionInput::default()
            });
        }
        assert!(session.player.body.position.x > start_x + 5.0);

        session.equip_mount(Some(MountKind::Flying));
        let start_y = session.player.body.position.y;
        session.step(SessionInput {
            move_input: MoveInput {
                jump: true,
                jump_pressed: true,
                ..MoveInput::default()
            },
            ..SessionInput::default()
        });
        assert!(session.player.body.position.y < start_y);
        assert!(session.active_mount.as_ref().unwrap().flying);
        session.equip_mount(None);
        assert!(session.active_mount.is_none());

        let mut session = flat_session(40, 40, 20, 10);
        session.equip_wings(Some(WingSpec::BASIC_WINGS));
        assert!(session.flight.has_flight());
        assert_eq!(
            session.flight.flight_ticks_remaining,
            WingSpec::BASIC_WINGS.flight_time_ticks
        );

        session.step(SessionInput {
            move_input: MoveInput {
                jump: true,
                jump_pressed: true,
                ..MoveInput::default()
            },
            ..SessionInput::default()
        });
        let jump_y = session.player.body.position.y;
        let mut flew = false;
        for _ in 0..10 {
            session.step(SessionInput {
                move_input: MoveInput {
                    jump: true,
                    ..MoveInput::default()
                },
                ..SessionInput::default()
            });
            flew |= session.flight.flying;
        }
        assert!(flew, "wings should sustain flight while jump is held");
        assert!(session.player.body.position.y < jump_y);
        assert!(session.flight.flight_ticks_remaining < session.flight.max_flight_ticks);

        let mut landed = false;
        for _ in 0..200 {
            session.step(SessionInput::default());
            if session.player.body.on_ground && !session.flight.flying && !session.flight.hovering {
                landed = true;
                break;
            }
        }
        assert!(landed, "player should land after releasing wings");
        assert_eq!(
            session.flight.flight_ticks_remaining,
            session.flight.max_flight_ticks
        );
        session.equip_wings(None);
        assert!(!session.flight.has_flight());
    }
}
