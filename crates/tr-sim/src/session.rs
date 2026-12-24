//! Unified 60 Hz headless game simulation session combining all tr-sim subsystems.
//!
//! A [`GameSession`] owns one mutable world, one local player, the NPC and
//! projectile pools, liquid and lighting state, world events, recipes, and
//! simple chest/sign records. Every [`GameSession::step`] call advances exactly
//! one deterministic 60 Hz tick from an explicit [`SessionInput`].

use alloc::string::String;
use alloc::vec::Vec;
use tr_core::{BuffId, DustId, IVec2, ItemId, NpcId, PrefixId, ProjId, Rect, TileId, Vec2, WallId};

use crate::achievements::{
    BannerTracker, BestiaryState, JourneyPowers, ResearchCategory, ResearchProgress, ResearchState,
};
pub use crate::bosses::BossBarSnapshot;
use crate::bosses::{
    BossEncounter, BossKind, BossPart, BossPhase, BossProjectileSpawn, BossStepContext,
    ExtraBossEncounter, ExtraBossKind, ExtraBossPhase,
};
use crate::catalog::{GameCatalog, ItemDef, ProjDef, TileDef, UseStyle};
use crate::combat::{
    BuffSet, DamageClass, DefenderStats, DifficultyMode, HitRequest, Vitals, resolve_hit,
};
use crate::events::{BossProgression, InvasionKind, WorldEventNotice, WorldEvents};
use crate::fishing::{
    AnglerQuest, AnglerQuestState, AnglerReward, BobberState, CatchOutcome, FishingConditions,
    FishingRng, FishingSession,
};
use crate::framing;
use crate::furniture::{
    self, AreaBuffScan, BedState, PersonalStorage, PylonKind, PylonNetwork, PylonTeleportContext,
    VaultBank, VaultKind, WorldHazards,
};
use crate::hardmode::{
    self, AltarSmashReport, ClentaminatorSolution, HardmodeConversionReport, HardmodeOreState,
    HardmodeRng,
};
use crate::invasions::{
    LunarEventState, MoonEventKind, MoonEventState, OldOnesArmyState, OoaPhase, PillarKind,
    StandardInvasion, StandardInvasionKind,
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
    DefaultHousingClassifier, HappinessReport, HousingError, HousingReport, ShopInventory,
    TownBiome, calculate_happiness, validate_housing,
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

/// Independent encounters retained after completion so the host can inspect results.
#[derive(Clone, Debug, Default)]
pub struct InvasionManager {
    pub standard: Option<StandardInvasion>,
    pub moon: Option<MoonEventState>,
    pub old_ones_army: Option<OldOnesArmyState>,
    pub lunar: Option<LunarEventState>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventBarSnapshot {
    pub name: &'static str,
    pub progress: f32,
    pub wave: u8,
    pub points: u32,
}

impl EventBarSnapshot {
    fn new(name: &'static str, wave: u8, points: u32, goal: u32) -> Self {
        Self {
            name,
            wave,
            points,
            progress: (points as f32 / goal.max(1) as f32).min(1.0),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FurnitureManager {
    pub bed: BedState,
    pub pylons: PylonNetwork,
    pub storage: PersonalStorage,
    pub area: AreaBuffScan,
}

#[derive(Clone, Debug, Default)]
pub struct JourneyState {
    pub powers: JourneyPowers,
    pub research: ResearchState,
}

#[derive(Clone, Debug, Default)]
pub struct ProgressionTracker {
    pub bestiary: BestiaryState,
    pub banners: BannerTracker,
    pub journey: JourneyState,
}

/// Accessory readings at the current tick. Depth increases downwards and east is positive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoReadout {
    pub time_text: String,
    pub depth_feet: i32,
    pub layer_name: &'static str,
    pub compass_feet: i32,
    pub nearby_enemies: u16,
    pub rarest_creature: Option<u16>,
    pub dps: u32,
    pub speed_mph: u32,
    pub wind_mph: i32,
    pub raining: bool,
    pub moon_phase: u8,
    pub fishing_power: u16,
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
    pub active_extra_boss: Option<ExtraBossEncounter>,
    pub invasions: InvasionManager,
    pub furniture: FurnitureManager,
    pub progression: ProgressionTracker,
    // Key homes by NPC type so they survive a respawn or pool slot reuse.
    town_homes: alloc::collections::BTreeMap<NpcId, IVec2>,
    angler_rng: FishingRng,
    pending_notices: Vec<WorldEventNotice>,
    damage_history: [u32; 60],
    death_message: Option<&'static str>,
    dropped_coins: u64,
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
    spawn_elapsed: f32,
    extra_jumps_used: u8,
    player_immune_ticks: u16,
    item_use_cooldown: u16,
    item_use_duration: u16,
    item_use_style: AnimUseStyle,
    item_aim_angle: f32,
    boss_loot_dropped: bool,
}

#[derive(Clone, Copy)]
enum CombatTarget {
    Npc(usize),
    BossPart(usize),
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
            active_extra_boss: None,
            invasions: InvasionManager::default(),
            furniture: FurnitureManager::default(),
            progression: ProgressionTracker::default(),
            town_homes: alloc::collections::BTreeMap::new(),
            angler_rng: FishingRng::new(seed ^ 0x414e_474c_4552),
            pending_notices: Vec::new(),
            damage_history: [0; 60],
            death_message: None,
            dropped_coins: 0,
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
            spawn_elapsed: 0.0,
            extra_jumps_used: 0,
            player_immune_ticks: 0,
            item_use_cooldown: 0,
            item_use_duration: 0,
            item_use_style: AnimUseStyle::None,
            item_aim_angle: 0.0,
            boss_loot_dropped: false,
        };
        session.roll_angler_quest();
        session.recompute_light();
        session
    }

    // Older callers can still trigger a sized invasion through WorldEvents.
    fn standard_invasion(&self) -> Option<StandardInvasion> {
        if let Some(event) = self.invasions.standard.as_ref().filter(|e| !e.completed) {
            return Some(event.clone());
        }
        let kind = match self.events.invasion {
            InvasionKind::None => return None,
            InvasionKind::GoblinArmy => StandardInvasionKind::GoblinArmy,
            InvasionKind::FrostLegion => StandardInvasionKind::FrostLegion,
            InvasionKind::PirateInvasion => StandardInvasionKind::PirateInvasion,
            InvasionKind::MartianMadness => StandardInvasionKind::MartianMadness,
        };
        Some(StandardInvasion {
            kind,
            progress: self.events.invasion_progress,
            total_required: self.events.invasion_size,
            kills: self.events.invasion_progress,
            completed: false,
        })
    }

    pub fn active_event_bar(&self) -> Option<EventBarSnapshot> {
        if let Some(event) = self.standard_invasion() {
            let name = match event.kind {
                StandardInvasionKind::GoblinArmy => "Goblin Army",
                StandardInvasionKind::FrostLegion => "Frost Legion",
                StandardInvasionKind::PirateInvasion => "Pirate Invasion",
                StandardInvasionKind::MartianMadness => "Martian Madness",
            };
            return Some(EventBarSnapshot::new(
                name,
                0,
                event.progress,
                event.total_required,
            ));
        }
        if let Some(moon) = self.invasions.moon.as_ref().filter(|m| m.active) {
            let name = match moon.kind {
                MoonEventKind::PumpkinMoon => "Pumpkin Moon",
                MoonEventKind::FrostMoon => "Frost Moon",
            };
            let base = moon.kind.wave_threshold(moon.wave);
            let mut bar = EventBarSnapshot::new(name, moon.wave, moon.wave_points, 1);
            bar.progress = moon.next_wave_threshold().map_or(1.0, |next| {
                (moon.wave_points.saturating_sub(base) as f32
                    / next.saturating_sub(base).max(1) as f32)
                    .min(1.0)
            });
            return Some(bar);
        }
        if let Some(army) = self
            .invasions
            .old_ones_army
            .as_ref()
            .filter(|a| a.is_active())
        {
            return Some(EventBarSnapshot::new(
                "Old One's Army",
                army.wave,
                army.wave_points,
                army.wave_points_required,
            ));
        }
        let lunar = self.invasions.lunar.as_ref()?;
        let tile = player_tile(&self.player);
        if lunar.countdown_started {
            let duration = crate::invasions::MOON_LORD_COUNTDOWN_TICKS;
            return Some(EventBarSnapshot::new(
                "Impending Doom",
                0,
                duration.saturating_sub(lunar.countdown_ticks),
                duration,
            ));
        }
        let p = lunar
            .pillars
            .iter()
            .filter(|p| !p.destroyed)
            .min_by_key(|p| tile_distance_squared(tile, p.position))?;
        let name = match p.kind {
            PillarKind::Solar => "Solar Pillar",
            PillarKind::Vortex => "Vortex Pillar",
            PillarKind::Nebula => "Nebula Pillar",
            PillarKind::Stardust => "Stardust Pillar",
        };
        Some(EventBarSnapshot::new(
            name,
            0,
            p.shield_kills,
            p.shield_kills_required,
        ))
    }

    fn event_spawn(&mut self, hardmode: bool) -> Option<NpcId> {
        if let Some(event) = self.standard_invasion() {
            return Some(event.pick_spawn(self.spawner_rng.next_u32(), hardmode));
        }
        if let Some(moon) = self.invasions.moon.as_ref().filter(|m| m.active) {
            return Some(moon.pick_spawn(self.spawner_rng.next_u32()));
        }
        if let Some(army) = self
            .invasions
            .old_ones_army
            .as_ref()
            .filter(|a| a.phase == OoaPhase::WaveActive)
        {
            return army.spawn_portal_enemy(0, self.spawner_rng.next_u32());
        }
        None
    }

    fn step_invasions(&mut self, notices: &mut Vec<WorldEventNotice>) {
        if let Some(moon) = &mut self.invasions.moon {
            moon.tick(self.events.day_time);
        }
        if let Some(army) = &mut self.invasions.old_ones_army {
            army.tick();
        }
        if let Some(lunar) = &mut self.invasions.lunar {
            lunar.tick();
            if lunar.countdown_started
                && !self
                    .events
                    .progression
                    .contains(BossProgression::FOUR_PILLARS)
            {
                notices.extend(self.events.defeat_boss(BossProgression::FOUR_PILLARS));
            }
            // Only exposed pillars enter the damageable NPC pool.
            for p in lunar.pillars.iter().filter(|p| p.is_vulnerable()) {
                let id = p.kind.npc_id();
                if !self
                    .npcs
                    .slots
                    .iter()
                    .any(|npc| npc.active && npc.npc_id == id)
                {
                    let mut npc = Npc::new(
                        vanilla_template(id),
                        Vec2::new(p.position.x as f32, p.position.y as f32) * TILE_SIZE_F32,
                    );
                    npc.no_gravity = true;
                    npc.no_tile_collide = true;
                    npc.max_life = 20_000;
                    npc.life = npc.max_life;
                    self.npcs.spawn(npc);
                }
            }
            if lunar.moon_lord_ready && self.player.alive && self.spawn_boss(BossKind::MoonLord) {
                self.invasions.lunar = None;
            }
        }
    }

    fn record_enemy_kill(&mut self, id: NpcId, position: Vec2, is_boss: bool) {
        self.progression.bestiary.register_kill(id, is_boss);
        if self.progression.banners.register_kill(id).is_some()
            && let Some(item) = banner_item(id)
        {
            self.grant_player_item(item, 1);
        }
        if self
            .standard_invasion()
            .is_some_and(|event| event.spawn_pool(true).contains(&id))
        {
            if let Some(event) = self.invasions.standard.as_mut().filter(|e| !e.completed) {
                event.register_kill(id, 1);
            } else {
                self.pending_notices
                    .extend(self.events.record_invasion_kill());
            }
        }
        if let Some(moon) = &mut self.invasions.moon
            && (moon.enemy_pool().contains(&id) || moon.miniboss_pool().contains(&id))
        {
            moon.register_kill(id, 1);
        }
        if let Some(army) = &mut self.invasions.old_ones_army
            && army.spawn_pool().contains(&id)
        {
            army.register_kill(id, 1);
        }
        if let Some(boss) = &mut self.active_boss {
            boss.register_kill();
        }
        if let Some(lunar) = &mut self.invasions.lunar {
            if PillarKind::from_npc_id(id).is_some() {
                lunar.kill_pillar_npc(id);
            } else {
                let tile = pixel_tile(position);
                if let Some(p) = lunar
                    .pillars
                    .iter()
                    .filter(|p| !p.destroyed)
                    .min_by_key(|p| tile_distance_squared(tile, p.position))
                    && tile_distance_squared(tile, p.position) <= 100 * 100
                {
                    lunar.register_shield_kill(p.kind);
                }
            }
        }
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
            self.spawn_elapsed = 0.0;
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
            invasion: self.active_event_bar().is_some(),
            water_candle: self.furniture.area.water_candle,
            peace_candle: self.furniture.area.peace_candle,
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
        let rate = self.journey_powers().spawn_rate_mult;
        if rate == 0.0 {
            return;
        }
        self.spawn_elapsed += rate;
        if self.spawn_elapsed < budget.spawn_interval_ticks {
            return;
        }
        self.spawn_elapsed = 0.0;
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
        let (id, critter) = if let Some(id) = self.event_spawn(conditions.hardmode) {
            (id, false)
        } else if let Some(candidate) = select_spawn_npc(&conditions, &mut self.spawner_rng) {
            (candidate.npc_id, candidate.is_critter)
        } else {
            return;
        };
        let mut template = vanilla_template(id);
        if critter {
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
        if let Some(kind) = ExtraBossKind::from_summon_item(item_id) {
            if !self.spawn_extra_boss(kind) {
                return ConsumableOutcome::NotReady;
            }
            self.player.inventory.consume_item(item_id, 1);
            self.begin_item_use(AnimUseStyle::HoldUp, 0.0, 17);
            return ConsumableOutcome::Used;
        }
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
        match self.check_housing_at(tile) {
            Ok(report) => report,
            Err(error) => housing_error_report(error, tile),
        }
    }

    pub fn check_housing_at(&self, tile: IVec2) -> Result<HousingReport, HousingError> {
        validate_housing(&self.world, tile, &DefaultHousingClassifier)
    }

    fn town_npcs(&self) -> impl Iterator<Item = &Npc> {
        self.npcs.slots.iter().filter(|npc| {
            npc.active
                && (npc.ai_style == NpcAiStyle::TownNpc
                    || self
                        .catalog
                        .as_ref()
                        .and_then(|catalog| catalog.npc(npc.npc_id))
                        .is_some_and(|def| def.town_npc))
        })
    }

    pub fn assign_npc_home(&mut self, npc_slot: usize, tile: IVec2) -> Result<(), &'static str> {
        let id = self
            .town_npcs()
            .find(|npc| npc.slot == npc_slot)
            .ok_or("No town NPC in that slot")?
            .npc_id;
        let home = self
            .check_housing_at(tile)
            .map_err(|_| "Invalid housing")?
            .home_tile;
        if self
            .town_homes
            .iter()
            .any(|(&other, &assigned)| other != id && assigned == home)
        {
            return Err("Housing is already occupied");
        }
        self.town_homes.insert(id, home);
        Ok(())
    }

    pub fn list_town_npc_homes(&self) -> Vec<(usize, u16, Option<IVec2>)> {
        self.town_npcs()
            .map(|npc| {
                (
                    npc.slot,
                    npc.npc_id.get(),
                    self.town_homes.get(&npc.npc_id).copied(),
                )
            })
            .collect()
    }

    fn town_location(&self, npc: &Npc) -> IVec2 {
        self.town_homes
            .get(&npc.npc_id)
            .copied()
            .unwrap_or_else(|| pixel_tile(npc.center()))
    }

    fn town_biome(&self, tile: IVec2) -> TownBiome {
        let counts = scan_biomes(&self.world, tile);
        for (flag, biome) in [
            (BiomeFlags::MUSHROOM, TownBiome::Mushroom),
            (BiomeFlags::HALLOW, TownBiome::Hallow),
            (BiomeFlags::JUNGLE, TownBiome::Jungle),
            (BiomeFlags::SNOW, TownBiome::Snow),
            (BiomeFlags::DESERT, TownBiome::Desert),
            (BiomeFlags::OCEAN, TownBiome::Ocean),
        ] {
            if counts.has(flag) {
                return biome;
            }
        }
        if tile.y > self.surface_y {
            TownBiome::Underground
        } else {
            TownBiome::Forest
        }
    }

    pub fn npc_happiness_report(&self, npc_slot: usize) -> Option<HappinessReport> {
        let npc = self.town_npcs().find(|npc| npc.slot == npc_slot)?;
        let tile = self.town_location(npc);
        let neighbors: Vec<_> = self
            .town_npcs()
            .filter(|other| {
                other.slot != npc_slot
                    && tile_distance_squared(tile, self.town_location(other)) <= 25 * 25
            })
            .map(|other| other.npc_id)
            .collect();
        Some(calculate_happiness(
            npc.npc_id,
            self.town_biome(tile),
            &neighbors,
        ))
    }

    pub fn guide_recipes_for_item(&self, item_id: u16) -> Vec<usize> {
        ItemId::new(item_id)
            .map(|item| self.guide_recipes_for_material(item))
            .unwrap_or_default()
    }

    fn world_hazards(&self) -> WorldHazards {
        let mut hazards = WorldHazards::from_events(
            &self.events,
            self.boss_active() || self.npcs.slots.iter().any(|n| n.active && n.boss),
        );
        hazards.invasion_active |= self.active_event_bar().is_some();
        hazards
    }

    pub fn toggle_door(
        &mut self,
        tile: IVec2,
    ) -> Result<furniture::DoorToggle, furniture::FurnitureError> {
        furniture::toggle_door(&mut self.world, tile)
    }

    pub fn interact_bed(
        &mut self,
        tile: IVec2,
    ) -> Result<furniture::BedInteraction, furniture::FurnitureError> {
        let mut result = furniture::interact_bed(
            &self.world,
            player_tile(&self.player),
            tile,
            &mut self.furniture.bed,
        )?;
        self.player.spawn = result.spawn_point;
        if !self.player.alive || self.world_hazards().blocks_sleep() {
            self.furniture.bed.sleeping = false;
            result.sleeping = false;
        }
        Ok(result)
    }

    pub fn interact_buff_station(&mut self, tile: IVec2) -> Result<BuffId, &'static str> {
        if !self.player.alive {
            return Err("Player is dead");
        }
        let id = self
            .world
            .get(tile)
            .and_then(|cell| cell.active)
            .ok_or("No station here")?;
        let buff = furniture::station_buff(id).ok_or("Not a buff station")?;
        let ticks = match furniture::station_buff_duration(id) {
            Some(furniture::BuffDuration::Ticks(ticks)) => ticks,
            _ => u32::MAX,
        };
        self.player
            .buffs
            .add(buff, ticks)
            .then_some(buff)
            .ok_or("All buff slots are full")
    }

    fn refresh_area_buffs(&mut self) {
        let pos = player_tile(&self.player);
        let mut area = furniture::scan_area_buffs(&self.world, pos);
        // Tile 42 also includes ordinary lanterns. Styles 7 and 10 occupy
        // two 18-pixel rows each, with the off state in the next column.
        for y in pos.y.saturating_sub(furniture::AREA_BUFF_RADIUS_Y)
            ..=pos.y.saturating_add(furniture::AREA_BUFF_RADIUS_Y)
        {
            for x in pos.x.saturating_sub(furniture::AREA_BUFF_RADIUS_X)
                ..=pos.x.saturating_add(furniture::AREA_BUFF_RADIUS_X)
            {
                let Some(cell) = self.world.get(IVec2::new(x, y)) else {
                    continue;
                };
                if cell.active.map(TileId::get) != Some(furniture::HEART_LANTERN_TILE)
                    || cell.frame_x != 0
                    || cell.actuated
                {
                    continue;
                }
                let raw = match cell.frame_y / 36 {
                    7 => furniture::BUFF_STAR_IN_BOTTLE,
                    10 => furniture::BUFF_HEART_LAMP,
                    _ => continue,
                };
                if let Ok(buff) = BuffId::new(raw)
                    && !area.has_buff(buff)
                {
                    area.buffs.push(buff);
                }
            }
        }
        for &buff in &area.buffs {
            self.player.buffs.add(buff, 16);
        }
        self.furniture.area = area;
    }

    pub fn personal_vault(&self, kind: VaultKind) -> &VaultBank {
        self.furniture.storage.bank(kind)
    }
    pub fn personal_vault_mut(&mut self, kind: VaultKind) -> &mut VaultBank {
        self.furniture.storage.bank_mut(kind)
    }

    pub fn register_pylon(
        &mut self,
        kind: PylonKind,
        tile: IVec2,
    ) -> Result<(), furniture::FurnitureError> {
        self.furniture.pylons.register(&self.world, kind, tile)
    }

    fn pylon_biome(&self, tile: IVec2) -> PylonKind {
        match self.town_biome(tile) {
            TownBiome::Forest => PylonKind::Forest,
            TownBiome::Jungle => PylonKind::Jungle,
            TownBiome::Snow => PylonKind::Snow,
            TownBiome::Desert => PylonKind::Desert,
            TownBiome::Mushroom => PylonKind::Mushroom,
            TownBiome::Ocean => PylonKind::Ocean,
            TownBiome::Hallow => PylonKind::Hallow,
            TownBiome::Underground => PylonKind::Cavern,
        }
    }

    pub fn teleport_between_pylons(&mut self, from: IVec2, to: IVec2) -> Result<(), &'static str> {
        if !self.player.alive {
            return Err("Player is dead");
        }
        let network = &self.furniture.pylons;
        let find = |tile| {
            network
                .records()
                .iter()
                .find(|record| record.tile == tile && self.world.in_bounds(tile))
                .map(|record| record.kind)
                .ok_or("Missing pylon")
        };
        let source = find(from)?;
        let destination = find(to)?;
        let towns: Vec<_> = self.town_npcs().map(|n| pixel_tile(n.center())).collect();
        let ctx = PylonTeleportContext::new(
            player_tile(&self.player),
            self.pylon_biome(from),
            self.pylon_biome(to),
            &towns,
            self.world_hazards(),
        );
        let target =
            furniture::try_teleport_pylon(network, source, destination, &ctx).map_err(|error| {
                match error {
                    furniture::FurnitureError::BossActive => "Boss is active",
                    furniture::FurnitureError::InvasionActive => "Invasion is active",
                    furniture::FurnitureError::InsufficientTownNpcs(_) => {
                        "Not enough nearby town NPCs"
                    }
                    furniture::FurnitureError::PlayerTooFarFromPylon => {
                        "Source pylon is out of reach"
                    }
                    furniture::FurnitureError::SamePylon => "Choose a different pylon",
                    _ => "Pylon biome mismatch",
                }
            })?;
        self.player.body = initial_body(&self.world, target);
        self.grapple = None;
        self.fishing.reset();
        self.furniture.bed.sleeping = false;
        self.refresh_biome();
        self.refresh_area_buffs();
        self.recompute_light();
        Ok(())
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

    fn boss_active(&self) -> bool {
        self.active_boss
            .as_ref()
            .is_some_and(|b| b.phase.is_alive())
            || self
                .active_extra_boss
                .as_ref()
                .is_some_and(|b| !b.phase.is_terminal())
    }

    pub fn active_boss_bars(&self) -> Vec<BossBarSnapshot> {
        self.active_boss
            .iter()
            .filter_map(BossEncounter::bar_snapshot)
            .chain(
                self.active_extra_boss
                    .iter()
                    .filter_map(ExtraBossEncounter::bar_snapshot),
            )
            .collect()
    }

    fn effective_difficulty(&self) -> DifficultyMode {
        if self.difficulty == DifficultyMode::Journey {
            match self.journey_powers().difficulty_slider {
                v if v >= 3.0 => DifficultyMode::Master,
                v if v >= 2.0 => DifficultyMode::Expert,
                _ => DifficultyMode::Journey,
            }
        } else {
            self.difficulty
        }
    }

    fn boss_life_scale(&self) -> f32 {
        match self.effective_difficulty() {
            DifficultyMode::Classic => 1.0,
            DifficultyMode::Expert => 1.5,
            DifficultyMode::Master => 1.9125,
            DifficultyMode::Journey => self.journey_powers().difficulty_slider,
        }
    }

    fn boss_context(&self) -> BossStepContext {
        let in_home_biome = match self.active_boss.as_ref().map(|b| b.kind) {
            Some(BossKind::QueenBee | BossKind::Plantera) => {
                self.current_biome.has(BiomeFlags::JUNGLE)
            }
            Some(BossKind::WallOfFlesh) => player_tile(&self.player).y >= self.underworld_y,
            _ if self
                .active_extra_boss
                .as_ref()
                .is_some_and(|b| b.kind == ExtraBossKind::DukeFishron) =>
            {
                self.current_biome.has(BiomeFlags::OCEAN)
            }
            _ => true,
        };
        BossStepContext {
            target_pos: player_center(&self.player),
            target_alive: self.player.alive,
            is_day: self.events.day_time,
            in_home_biome,
            difficulty: self.effective_difficulty(),
        }
    }

    fn can_spawn_boss(&self) -> bool {
        // Keep a defeated encounter until the tick has awarded its loot.
        !self.boss_active()
            && (self.boss_loot_dropped
                || !(self
                    .active_boss
                    .as_ref()
                    .is_some_and(|b| b.phase == BossPhase::Defeated)
                    || self
                        .active_extra_boss
                        .as_ref()
                        .is_some_and(|b| b.phase == ExtraBossPhase::Defeated)))
    }

    /// Spawn a boss encounter anchored at the local player.
    pub fn spawn_boss(&mut self, boss: BossId) -> bool {
        if !self.can_spawn_boss() {
            return false;
        }
        self.active_extra_boss = None;
        self.active_boss = Some(BossEncounter::spawn(
            boss,
            player_center(&self.player),
            self.boss_life_scale(),
        ));
        self.boss_loot_dropped = false;
        true
    }

    pub fn spawn_extra_boss(&mut self, kind: ExtraBossKind) -> bool {
        if !self.can_spawn_boss() {
            return false;
        }
        self.active_boss = None;
        self.active_extra_boss = Some(ExtraBossEncounter::spawn(
            kind,
            player_center(&self.player),
            self.boss_life_scale(),
        ));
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

    fn journey_powers(&self) -> JourneyPowers {
        if self.difficulty != DifficultyMode::Journey {
            return JourneyPowers::default();
        }
        let mut powers = self.progression.journey.powers;
        powers.clamp();
        powers
    }

    /// Set elapsed ticks within the selected day or night.
    pub fn journey_set_time(&mut self, day: bool, ticks: f64) -> Result<(), &'static str> {
        if self.difficulty != DifficultyMode::Journey {
            return Err("Journey mode required");
        }
        let duration = if day {
            crate::events::DAY_LENGTH
        } else {
            crate::events::NIGHT_LENGTH
        };
        if !(0.0..duration).contains(&ticks) {
            return Err("Invalid time");
        }
        self.events.day_time = day;
        self.events.time = ticks;
        self.events.blood_moon &= !day;
        self.events.solar_eclipse &= day;
        Ok(())
    }

    pub fn journey_set_weather(
        &mut self,
        rain_ticks: u32,
        intensity: f32,
        wind: f32,
    ) -> Result<(), &'static str> {
        if self.difficulty != DifficultyMode::Journey {
            return Err("Journey mode required");
        }
        if !intensity.is_finite() || !wind.is_finite() {
            return Err("Invalid weather");
        }
        let weather = &mut self.events.weather;
        weather.set_rain(rain_ticks, if rain_ticks == 0 { 0.0 } else { intensity });
        weather.set_wind(wind.clamp(-1.0, 1.0));
        weather.wind_speed_current = weather.wind_speed_target;
        Ok(())
    }

    fn research_category(&self, stack: ItemStack) -> ResearchCategory {
        use ResearchCategory as R;
        let id = stack.item_id;
        if self.loot_db.boss_by_bag(id).is_some() {
            return R::BossBag;
        }
        if stack.is_coin() {
            return R::Coin;
        }
        if stack.is_ammo() {
            return R::Ammo;
        }
        match id.get() {
            19..=22 | 57 | 117 | 175 | 381..=382 | 391 | 704..=707 => return R::Bar,
            28 | 110 | 188..=190 | 499 | 500 => return R::Potion,
            _ => {}
        }
        if let Some(def) = self.item_def(id) {
            if def.accessory {
                return R::Accessory;
            }
            if def.defense > 0 {
                return R::Armor;
            }
            if def.ammo != 0 {
                return R::Ammo;
            }
            if def.pick != 0 || def.axe != 0 || def.hammer != 0 {
                return R::Tool;
            }
            if def.damage > 0 && !def.consumable {
                return R::Weapon;
            }
            if def.heal_life > 0 || def.heal_mana > 0 {
                return R::Potion;
            }
            if def.buff_type.is_some() && def.consumable {
                return R::BuffPotion;
            }
            if def.create_wall.is_some() {
                return R::Wall;
            }
            if def.create_tile.is_some() {
                return R::Block;
            }
        }
        if stack.max_stack == 1 {
            R::Weapon
        } else {
            R::Other
        }
    }

    /// Sacrifice only the missing amount, from exactly the selected slot.
    pub fn journey_research_item(&mut self, slot: usize) -> Result<ResearchProgress, &'static str> {
        if self.difficulty != DifficultyMode::Journey {
            return Err("Journey mode required");
        }
        let mut stack = self
            .player
            .inventory
            .slots
            .get(slot)
            .copied()
            .flatten()
            .filter(|s| !s.is_empty())
            .ok_or("Empty inventory slot")?;
        let id = stack.item_id;
        let required = self.research_category(stack).requirement();
        let research = &mut self.progression.journey.research;
        if research.is_unlocked(id) {
            return Err("Already researched");
        }
        let amount = stack
            .stack
            .min(required.saturating_sub(research.sacrificed(id)));
        let progress = research.sacrifice(id, amount, required);
        stack.stack -= amount;
        self.player.inventory.slots[slot] = (!stack.is_empty()).then_some(stack);
        Ok(progress)
    }

    pub fn journey_duplicate_item(&mut self, item_id: u16, stack: u16) -> Result<(), &'static str> {
        if self.difficulty != DifficultyMode::Journey {
            return Err("Journey mode required");
        }
        let id = ItemId::new(item_id).map_err(|_| "Invalid item")?;
        if !self.progression.journey.research.can_duplicate(id) {
            return Err("Research incomplete");
        }
        let max = self.max_stack_for(id);
        if stack == 0 || stack > max {
            return Err("Invalid stack size");
        }
        let mut inventory = self.player.inventory.clone();
        if inventory
            .pickup_item(ItemStack::new(id, stack, max))
            .is_some()
        {
            return Err("Inventory full");
        }
        self.player.inventory = inventory;
        Ok(())
    }

    fn roll_angler_quest(&mut self) {
        let day = self
            .events
            .day_count
            .saturating_add(1)
            .min(u64::from(u32::MAX)) as u32;
        let quest = self
            .angler_quests
            .roll_daily_quest(day, &mut self.angler_rng);
        if quest.hardmode && !self.events.progression.is_hardmode() {
            let pool = &crate::fishing::ANGLER_QUESTS;
            let offset = self.angler_rng.choose_index(pool.len());
            self.angler_quests.current_quest = pool
                .iter()
                .cycle()
                .skip(offset)
                .take(pool.len())
                .find(|q| !q.hardmode)
                .copied();
        }
        self.fishing.set_active_quest(self.angler_quests.current());
    }

    pub fn angler_quest_info(&self) -> Option<AnglerQuest> {
        self.angler_quests.current()
    }

    pub fn turn_in_angler_quest(&mut self) -> Result<AnglerReward, &'static str> {
        if !self.player.alive {
            return Err("Player is dead");
        }
        let fish = self.angler_quest_info().ok_or("No active quest")?.fish_item;
        if self.angler_quests.completed_today {
            return Err("Quest already completed today");
        }
        if self.player.inventory.count_item(fish) == 0 {
            return Err("Quest fish required");
        }
        let reward = self
            .angler_quests
            .turn_in(fish, &mut self.angler_rng)
            .map_err(|_| "Invalid quest")?;
        self.player.inventory.consume_item(fish, 1);
        self.fishing.set_active_quest(None);
        self.grant_player_item(reward.repeatable.item, reward.repeatable.quantity);
        if let Some(milestone) = reward.milestone {
            self.grant_player_item(milestone.item, 1);
        }
        Ok(reward)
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
        self.fishing
            .set_active_quest(if self.angler_quests.completed_today {
                None
            } else {
                self.angler_quests.current()
            });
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
            CatchOutcome::BossSummon(crate::fishing::DUKE_FISHRON) => {
                self.spawn_extra_boss(ExtraBossKind::DukeFishron);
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
        self.damage_history[(tick % 60) as usize] = 0;
        let powers = self.journey_powers();
        let hazards = self.world_hazards();
        if hazards.blocks_sleep() || input.move_input.move_x != 0.0 || input.move_input.jump_pressed
        {
            self.furniture.bed.sleeping = false;
        }
        let rate = if powers.time_frozen {
            0.0
        } else {
            f64::from(powers.time_speed_mult)
                * furniture::sleep_time_multiplier(&self.furniture.bed, &hazards)
        };
        let day = self.events.day_count;
        let mut event_notices = self.events.tick(
            rate,
            self.rng_seed.wrapping_add(tick.wrapping_mul(0x9E37_79B9)),
        );

        if day != self.events.day_count {
            self.roll_angler_quest();
        }
        self.step_invasions(&mut event_notices);

        // 2. Player physics, companions, fishing, and world edits.
        self.recompute_equipment();
        let was_alive = self.player.alive;
        self.step_player(input.move_input);
        if self.player.alive && (!was_alive || tick % 15 == 1) {
            self.refresh_area_buffs();
        }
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
            && !powers.infection_spread_disabled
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
        self.step_boss();
        self.step_npcs_and_projectiles();
        event_notices.extend(self.finish_boss());
        event_notices.append(&mut self.pending_notices);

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
        if self.journey_powers().godmode && self.player.alive {
            self.player.vitals.life = self.player.vitals.life.max(before.life).max(1);
        }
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
        if self.player.vitals.life <= 0 && self.player.alive {
            self.death_message = Some("You were slain.");
            self.furniture.bed.sleeping = false;
            self.dropped_coins = self.drop_death_coins();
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

    pub fn info_readout(&self) -> InfoReadout {
        let tile = player_tile(&self.player);
        let minutes =
            (if self.events.day_time { 270 } else { 1170 } + self.events.time as u32 / 60) % 1440;
        let hour = minutes / 60;
        let time_text = alloc::format!(
            "{}:{:02} {}",
            (hour + 11) % 12 + 1,
            minutes % 60,
            if hour < 12 { "AM" } else { "PM" }
        );
        let layer_name = if tile.y >= self.underworld_y {
            "Underworld"
        } else if tile.y >= self.rock_y {
            "Caverns"
        } else if tile.y > self.surface_y {
            "Underground"
        } else if tile.y < self.surface_y / 3 {
            "Space"
        } else {
            "Surface"
        };
        let mut nearby_enemies = 0;
        let mut rarest = None;
        for npc in self.npcs.slots.iter().filter(|npc| npc.active) {
            let pos = pixel_tile(npc.center());
            if pos.x.abs_diff(tile.x) > BIOME_WINDOW_HALF_WIDTH as u32
                || pos.y.abs_diff(tile.y) > BIOME_WINDOW_HALF_HEIGHT as u32
            {
                continue;
            }
            if !npc.friendly {
                nearby_enemies += 1;
            }
            // Highest detector priority wins. Equal ranks keep NPC slot order.
            let id = npc.npc_id.get();
            let rank = match id {
                195 | 196 | 475 | 473 | 474 | 667 => 3,
                45 | 85 | 172 | 198 | 399 | 629 => 2,
                105 | 106 | 123 | 354 | 374 | 376 | 442..=448 | 579 | 589 | 661 => 1,
                _ => 0,
            };
            if rank > rarest.map_or(0, |(r, _)| r) {
                rarest = Some((rank, id));
            }
        }
        let speed = crate::bosses::sqrt_f32(self.player.body.velocity.length_squared());
        let weather = self.events.weather;
        InfoReadout {
            time_text,
            depth_feet: (tile.y - self.surface_y) * 2,
            layer_name,
            compass_feet: (tile.x - self.world.width() as i32 / 2) * 2,
            nearby_enemies,
            rarest_creature: rarest.map(|(_, id)| id),
            dps: self
                .damage_history
                .iter()
                .copied()
                .fold(0, u32::saturating_add),
            speed_mph: (speed * (60.0 * 3600.0 / (8.0 * 5280.0)) + 0.5) as u32,
            wind_mph: (weather.wind_speed_current * 50.0) as i32,
            raining: weather.is_raining(),
            moon_phase: self.events.moon_phase.index(),
            fishing_power: (self.fishing.fishing_power() + 0.5) as u16,
        }
    }

    pub fn is_player_dead(&self) -> bool {
        !self.player.alive
    }
    pub fn respawn_ticks_remaining(&self) -> u32 {
        u32::from(self.player.respawn_timer)
    }
    pub fn last_death_message(&self) -> Option<&str> {
        self.death_message
    }
    pub fn dropped_coins_copper(&self) -> u64 {
        self.dropped_coins
    }

    fn drop_death_coins(&mut self) -> u64 {
        let balance = self.player_copper_balance();
        let amount = match self.effective_difficulty() {
            DifficultyMode::Master => balance,
            DifficultyMode::Expert => balance * 3 / 4,
            _ => balance / 2,
        };
        let drops = loot::split_coins(amount);
        if self.dropped_items.active_count() + drops.len() > MAX_WORLD_ITEMS
            || !self.spend_player_copper(amount)
        {
            return 0;
        }
        for stack in drops {
            self.dropped_items
                .spawn(player_center(&self.player), Vec2::new(0.0, -2.0), stack);
        }
        amount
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
        if ExtraBossKind::from_summon_item(item_id).is_some() {
            return self.use_consumable(item_id).is_success();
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
                projectile.ai_style = ProjAiStyle::from_u16(proj.ai_style);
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

    fn boss_parts(&self) -> &[BossPart] {
        if let Some(boss) = &self.active_boss {
            &boss.parts
        } else if let Some(boss) = &self.active_extra_boss {
            &boss.parts
        } else {
            &[]
        }
    }

    /// NPC slots win ties, followed by stable encounter part indices.
    fn combat_targets(&self) -> impl Iterator<Item = (CombatTarget, Vec2)> {
        let npcs = self
            .npcs
            .slots
            .iter()
            .enumerate()
            .filter(|(_, n)| n.active && !n.friendly)
            .map(|(i, n)| (CombatTarget::Npc(i), n.center()));
        let parts = self
            .boss_parts()
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_alive() && p.vulnerable)
            .map(|(i, p)| (CombatTarget::BossPart(i), p.center()));
        npcs.chain(parts)
    }

    fn hit_boss_part(&mut self, index: usize, damage: i32, crit: bool) -> bool {
        let ctx = self.boss_context();
        let (dealt, part) = if let Some(boss) = &mut self.active_boss {
            (boss.damage_part(index, damage), boss.parts.get(index))
        } else if let Some(boss) = &mut self.active_extra_boss {
            (
                boss.damage_part_with_context(index, damage, ctx),
                boss.parts.get(index),
            )
        } else {
            return false;
        };
        let Some(part) = part.filter(|_| dealt > 0) else {
            return false;
        };
        let center = part.center();
        if !part.is_alive() {
            self.gore
                .spawn_gore(part.part_id, center, Vec2::new(0.0, -3.0), 1.0, 180, false);
        }
        self.dust
            .spawn_blood_splatter(center, Vec2::ZERO, 5, &mut self.particle_rng);
        self.enemy_damage_text(center, dealt, crit);
        true
    }

    fn enemy_damage_text(&mut self, center: Vec2, damage: i32, crit: bool) {
        let kind = if crit {
            CombatTextKind::CritEnemy
        } else {
            CombatTextKind::DamageEnemy
        };
        self.combat_text.spawn(kind, damage, center);
        let bin = &mut self.damage_history[(self.tick % 60) as usize];
        *bin = bin.saturating_add(damage.max(0) as u32);
    }

    fn melee_strike(&mut self, def: &ItemDef) -> bool {
        let center = player_center(&self.player);
        const REACH_SQ: f32 = 64.0 * 64.0;
        let nearest = self
            .combat_targets()
            .map(|(target, pos)| (target, pos, (pos - center).length_squared()))
            .filter(|(_, _, dist)| *dist <= REACH_SQ)
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let Some((target, pos, _)) = nearest else {
            return false;
        };
        let direction = if pos.x < center.x { -1 } else { 1 };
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
        let npc_slot = match target {
            CombatTarget::Npc(slot) => slot,
            CombatTarget::BossPart(index) => {
                let crit = request.crit_roll < request.crit_chance_pct;
                return self.hit_boss_part(
                    index,
                    if crit {
                        def.damage.saturating_mul(2)
                    } else {
                        def.damage
                    },
                    crit,
                );
            }
        };
        let defender = DefenderStats {
            defense: self.npcs.slots[npc_slot].defense,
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
        if let Some(def) = self.proj_def(proj_id) {
            projectile.ai_style = ProjAiStyle::from_u16(def.ai_style);
        }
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
        let mut targets = Vec::with_capacity(self.npcs.active_count());
        owner_positions.push(center);
        for (target, pos) in self.combat_targets() {
            owner_positions.push(pos);
            targets.push(target);
        }

        let hit_events = self.projectiles.step_all(&self.world, &owner_positions);
        for event in hit_events {
            self.resolve_projectile_event(event, &targets);
        }
    }

    fn hit_player(&mut self, damage: i32) {
        if !self.player.alive || damage <= 0 || self.journey_powers().godmode {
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
            defense: self.equip_stats.defense + self.furniture.area.defense_bonus,
            damage_reduction: self.equip_stats.damage_reduction_percent as f32 / 100.0,
            knockback_resist: 0.0,
            is_player: true,
            difficulty: self.effective_difficulty(),
            immune_ticks: self.player_immune_ticks,
        };
        if let Some(hit) = resolve_hit(request, defender) {
            let before = self.player.vitals;
            self.player.vitals.life = (before.life - hit.final_damage).max(0);
            self.player_immune_ticks = hit.granted_immune_ticks;
            self.record_vitals_change(before);
        }
    }

    fn resolve_projectile_event(&mut self, event: ProjectileHitEvent, targets: &[CombatTarget]) {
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
        if !projectile.friendly {
            return;
        }
        let npc_slot = match targets.get(entity - 1).copied() {
            Some(CombatTarget::Npc(slot)) => slot,
            Some(CombatTarget::BossPart(index)) => {
                self.hit_boss_part(index, projectile.damage, false);
                return;
            }
            None => return,
        };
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
            damage_class: match projectile.ai_style {
                ProjAiStyle::MagicBolt => DamageClass::Magic,
                ProjAiStyle::Minion => DamageClass::Summon,
                _ => DamageClass::Ranged,
            },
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
        let boss = npc.boss;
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
            if !friendly {
                self.record_enemy_kill(
                    npc_id,
                    center,
                    boss || self.loot_db.boss_by_npc(npc_id).is_some(),
                );
            }
            self.spawn_npc_drops(npc_id, center, friendly);
        }
        self.enemy_damage_text(center, damage, crit);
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
            difficulty: self.effective_difficulty(),
            hardmode: progression.is_hardmode(),
            player_luck: PlayerLuck::new()
                .with_garden_gnome(self.furniture.area.garden_gnome)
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

    fn drop_boss_loot(&mut self, npc_id: NpcId, position: Vec2, terraprisma: bool) {
        self.progression.bestiary.register_kill(npc_id, true);
        let ctx = self.drop_context();
        let mut drops = self.loot_db.roll_boss(npc_id, &ctx, &mut self.loot_rng);
        if npc_id == loot::NPC_EMPRESS_OF_LIGHT {
            drops.retain(|stack| stack.item_id != loot::ITEM_TERRAPRISMA);
            if terraprisma {
                drops.push(ItemStack::new(loot::ITEM_TERRAPRISMA, 1, 1));
            }
        }
        for stack in drops {
            self.spawn_dropped_stack(position, Vec2::new(0.0, -2.0), stack);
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

    fn step_boss(&mut self) {
        let ctx = self.boss_context();
        let shots = if let Some(boss) = &mut self.active_boss {
            boss.step_with_context(ctx)
        } else if let Some(boss) = &mut self.active_extra_boss {
            boss.step_with_context(ctx)
        } else {
            return;
        };
        for shot in shots {
            self.spawn_boss_projectile(shot);
        }
    }

    fn finish_boss(&mut self) -> Vec<WorldEventNotice> {
        if self.boss_loot_dropped {
            return Vec::new();
        }
        let (milestone, npc, position, terraprisma) = if let Some(boss) = self
            .active_boss
            .as_ref()
            .filter(|b| b.phase == BossPhase::Defeated)
        {
            (
                boss_milestone(boss.kind),
                boss_loot_npc_id(boss.kind),
                boss.parts[0].center(),
                false,
            )
        } else if let Some(boss) = self
            .active_extra_boss
            .as_ref()
            .filter(|b| b.phase == ExtraBossPhase::Defeated)
        {
            let milestone = match boss.kind {
                ExtraBossKind::QueenSlime => BossProgression::QUEEN_SLIME,
                ExtraBossKind::EmpressOfLight => BossProgression::EMPRESS_OF_LIGHT,
                ExtraBossKind::DukeFishron => BossProgression::DUKE_FISHRON,
                ExtraBossKind::Deerclops => BossProgression::DEERCLOPS,
            };
            (
                milestone,
                Some(boss.kind.npc_id()),
                boss.parts[0].center(),
                boss.drops_terraprisma(),
            )
        } else {
            return Vec::new();
        };
        self.boss_loot_dropped = true;
        if let Some(id) = npc {
            self.drop_boss_loot(id, position, terraprisma);
        }
        let notices = self.events.defeat_boss(milestone);
        if milestone == BossProgression::LUNATIC_CULTIST {
            let expert = matches!(
                self.effective_difficulty(),
                DifficultyMode::Expert | DifficultyMode::Master
            );
            self.invasions.lunar = Some(LunarEventState::new(
                expert,
                self.world.width() as i32,
                self.world.height() as i32,
            ));
        }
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
        let mut projectile = shot.into_projectile();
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

fn boss_milestone(kind: BossKind) -> BossProgression {
    match kind {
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
    }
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

/// Public NPCID to ItemID banner crosswalk. Variants share the family's
/// banner item. Zero denotes an NPC without a known banner, including bosses.
/// Numeric identifiers from the public tModLoader NPCID and ItemID tables.
fn banner_item(id: NpcId) -> Option<ItemId> {
    #[rustfmt::skip]
    const ITEMS:&[u16]=&[
           0, 1683, 1639, 1701,    0,    0, 1641, 2913, 2913, 2913, // 0..9
           0,    0,    0,    0,    0,    0, 2955,    0,    0,    0, // 10..19
           0, 1681,    0, 1669, 1664,    0, 1654, 1652, 1656, 1653, // 20..29
           0, 3451, 1682,    0, 2911,    0,    0,    0,    0, 1627, // 30..39
        1627, 1627, 1661, 1668, 2987, 2986, 1628, 1632, 1658, 1621, // 40..49
           0, 2939, 2915, 2985,    0, 1657, 2977, 1633, 1675, 2944, // 50..59
        1659, 1693, 1638, 1665, 3447, 1680, 1638, 1634,    0, 1618, // 60..69
           0, 2916,    0, 1655, 1622, 1677,    0, 1620, 1671, 3449, // 70..79
        3450, 2908, 1699, 1637, 1642, 1630, 1691, 1700, 1700, 1700, // 80..89
        1700, 1700, 1700, 2923, 2909,    0,    0,    0,    0,    0, // 90..99
           0, 2905, 1615, 3448, 1695,    0,    0,    0,    0, 1631, // 100..109
        2973, 2927,    0,    0,    0,    0,    0,    0,    0,    0, // 110..119
        1629, 2976, 1651,    0,    0,    0,    0,    0,    0,    0, // 120..129
           0,    0, 1701, 4977,    0,    0,    0, 2937, 2938,    0, // 130..139
        2962, 1689,    0, 2979, 2954, 2978,    0, 2935, 2959, 2959, // 140..149
        2933, 2943, 2925, 1688, 3452, 1696, 3446, 1619, 1692, 1692, // 150..159
           0, 1643, 1648, 1623, 1685, 1685, 1687, 2988, 2907, 1662, // 160..169
        1674, 1674, 2969, 1635, 1660, 2897, 4976, 1640,    0, 1636, // 170..179
        1674, 1644, 1645, 2910, 2980, 1684, 1701, 1701, 1701, 1701, // 180..189
        1639, 1639, 1639, 1639, 1639, 1694, 1694, 2898, 1667, 1667, // 190..199
        1701, 1681, 1681, 1681, 2981, 1670, 1663,    0,    0,    0, // 200..209
           0,    0,    0, 3443, 3442, 3444, 3441, 2906, 2912, 2942, // 210..219
        3594, 2983,    0, 1678, 1646, 1690, 1647,    0,    0, 1676, // 220..229
           0, 1661, 1661, 1661, 1661, 1661, 1666, 1666, 1623, 1626, // 230..239
        1626, 1624, 1625, 2934, 2966,    0,    0,    0,    0,    0, // 240..249
        1616, 2920, 1673, 1679, 1686, 1686, 1650, 1617, 1672, 1649, // 250..259
           0,    0,    0,    0,    0,    0,    0,    0, 2936, 2970, // 260..269
        2970, 2970, 2970, 2900, 2900, 2900, 2900, 2930, 2930, 2930, // 270..279
        2930, 2965, 2965, 2956, 2956, 2914, 2914, 2904, 2917, 2924, // 280..289
        2958, 2975, 2984, 2974, 3451, 3451, 3451,    0,    0,    0, // 290..299
           0, 2967,    0,    0, 2932, 2971, 2971, 2971, 2971, 2971, // 300..309
        2971, 2971, 2971, 2971, 2971, 2929, 2922, 1639, 1639, 1701, // 310..319
        1701, 1701, 1681, 1681, 1681,    0, 2982,    0,    0, 2931, // 320..329
        2961, 1701, 1701,    0,    0,    0,    0,    0, 2994, 2994, // 330..339
        2994, 2963, 2926, 2993,    0,    0,    0, 2919, 2957, 2957, // 340..349
        2918, 2941, 2921,    0,    0,    0,    0, 1698,    0,    0, // 350..359
           0,    0,    0,    0,    0,    0,    0,    0,    0,    0, // 360..369
           0,    0,    0,    0,    0,    0,    0,    0,    0, 2901, // 370..379
        2989, 2945, 2951, 2950,    0, 2949, 2947, 2953, 2946, 2948, // 380..389
        2952, 2972,    0,    0,    0,    0,    0,    0,    0,    0, // 390..399
           0,    0, 3421, 3421, 3421, 3425, 3424, 3422, 3422, 3423, // 400..409
        3423, 3420, 3428, 3428, 3428, 3430, 3429, 3427, 3426, 3431, // 410..419
        3434, 3433,    0, 3435, 3432, 3440, 3437, 3438, 3436, 3439, // 420..429
        1701, 1643, 1701, 1701, 1701, 1701, 1701,    0,    0,    0, // 430..439
           0,    0,    0,    0,    0,    0,    0,    0,    0, 1681, // 440..449
        1681, 1681, 1681,    0,    0,    0,    0,    0,    0,    0, // 450..459
        3400, 3395, 3394, 3403, 4970, 4971, 3401, 3402, 3396, 3399, // 460..469
        4972, 3390,    0, 4973, 4974, 4975,    0, 3397,    0,    0, // 470..479
        3405, 3406, 3408, 3407,    0,    0,    0,    0,    0, 3409, // 480..489
        3410,    0,    0,    0, 3393, 3393, 3392, 3392, 3391, 3391, // 490..499
        3391, 3391, 3391, 3391, 3391, 3391, 3391,    0,    0,    0, // 500..509
        3412, 3412, 3412, 3411, 3411, 3411,    0,    0,    0,    0, // 510..519
        3445,    0,    0,    0, 3415, 3415, 3415, 3415, 3416, 3416, // 520..529
        3419, 3419, 3418, 3417,    0,    0, 4541, 3593,    0,    0, // 530..539
           0, 3780, 3789, 3790, 3791, 3792, 3793,    0,    0,    0, // 540..549
           0,    0, 3838, 3838, 3838, 3837, 3837, 3837, 3844, 3844, // 550..559
        3844, 3845, 3845, 3845,    0,    0, 3839, 3839, 3843, 3843, // 560..569
        3840, 3840, 3842, 3842, 3841, 3841,    0,    0, 3846,    0, // 570..579
        3414, 3413, 4969,    0,    0,    0, 4542, 4543,    0,    0, // 580..589
        1701, 1701,    0,    0,    0,    0,    0,    0,    0,    0, // 590..599
           0,    0,    0,    0,    0,    0,    0,    0,    0,    0, // 600..609
           0,    0,    0,    0,    0,    0,    0,    0, 4602, 4544, // 610..619
        4546, 4545, 4545, 4545, 4688,    0,    0,    0, 4687, 1630, // 620..629
        4966, 4965, 1701,    0, 4968, 4967,    0,    0,    0,    0, // 630..639
           0,    0,    0,    0,    0,    0,    0,    0,    0,    0, // 640..649
           0,    0,    0,    0,    0,    0,    0,    0,    0,    0, // 650..659
           0,    0,    0,    0,    0,    0,    0,    0,    0,    0, // 660..669
           0,    0,    0,    0,    0,    0, 5352,    0,    0,    0, // 670..679
           0,    0,    0,    0,    0,    0,    0,    0,    0,    0, // 680..689
    ];
    let raw = *ITEMS.get(id.index())?;
    (raw != 0).then(|| item_id(raw))
}

fn tile_distance_squared(a: IVec2, b: IVec2) -> u64 {
    let x = u64::from(a.x.abs_diff(b.x));
    let y = u64::from(a.y.abs_diff(b.y));
    (x * x).saturating_add(y * y)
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
