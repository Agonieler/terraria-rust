//! Vanilla invasions, Pumpkin/Frost Moons, Old One's Army, and Celestial Pillars.
//!
//! All state transitions are deterministic and driven by explicit tick inputs
//! and kill registration. Terraria v1.4.6.2 NPC IDs and wave point thresholds
//! are encoded directly in this module.

use alloc::vec::Vec;
use tr_core::{IVec2, NpcId};

const fn npc_id(raw: u16) -> NpcId {
    match NpcId::new(raw) {
        Ok(id) => id,
        Err(_) => panic!("invalid vanilla NPC id"),
    }
}

/// Goblin Army Peon.
pub const NPC_GOBLIN_PEON: NpcId = npc_id(26);
/// Goblin Army Thief.
pub const NPC_GOBLIN_THIEF: NpcId = npc_id(27);
/// Goblin Army Warrior.
pub const NPC_GOBLIN_WARRIOR: NpcId = npc_id(28);
/// Goblin Army Sorcerer.
pub const NPC_GOBLIN_SORCERER: NpcId = npc_id(29);
/// Goblin Army Archer.
pub const NPC_GOBLIN_ARCHER: NpcId = npc_id(111);
/// Goblin Army Warlock (Hardmode).
pub const NPC_GOBLIN_WARLOCK: NpcId = npc_id(471);

/// Frost Legion Mister Stabby.
pub const NPC_MISTER_STABBY: NpcId = npc_id(143);
/// Frost Legion Snowman Gangsta.
pub const NPC_SNOWMAN_GANGSTA: NpcId = npc_id(144);
/// Frost Legion Snow Balla.
pub const NPC_SNOW_BALLA: NpcId = npc_id(145);

/// Pirate Invasion Deckhand.
pub const NPC_PIRATE_DECKHAND: NpcId = npc_id(212);
/// Pirate Invasion Corsair.
pub const NPC_PIRATE_CORSAIR: NpcId = npc_id(213);
/// Pirate Invasion Deadeye.
pub const NPC_PIRATE_DEADEYE: NpcId = npc_id(214);
/// Pirate Invasion Crossbower.
pub const NPC_PIRATE_CROSSBOWER: NpcId = npc_id(215);
/// Pirate Invasion Captain.
pub const NPC_PIRATE_CAPTAIN: NpcId = npc_id(216);
/// Pirate Invasion Flying Dutchman.
pub const NPC_FLYING_DUTCHMAN: NpcId = npc_id(491);

/// Martian Madness Grunt.
pub const NPC_MARTIAN_GRUNT: NpcId = npc_id(381);
/// Martian Madness Engineer.
pub const NPC_MARTIAN_ENGINEER: NpcId = npc_id(382);
/// Martian Madness Officer.
pub const NPC_MARTIAN_OFFICER: NpcId = npc_id(383);
/// Martian Madness Gigazapper.
pub const NPC_MARTIAN_GIGAZAPPER: NpcId = npc_id(385);
/// Martian Madness Ray Gunner.
pub const NPC_MARTIAN_RAY_GUNNER: NpcId = npc_id(386);
/// Martian Madness Martian Saucer.
pub const NPC_MARTIAN_SAUCER: NpcId = npc_id(392);

/// Pumpkin Moon Scarecrow.
pub const NPC_SCARECROW: NpcId = npc_id(305);
/// Pumpkin Moon Splinterling.
pub const NPC_SPLINTERLING: NpcId = npc_id(326);
/// Pumpkin Moon Hellhound.
pub const NPC_HELLHOUND: NpcId = npc_id(329);
/// Pumpkin Moon Poltergeist.
pub const NPC_POLTERGEIST: NpcId = npc_id(330);
/// Pumpkin Moon Headless Horseman.
pub const NPC_HEADLESS_HORSEMAN: NpcId = npc_id(315);
/// Pumpkin Moon Mourning Wood.
pub const NPC_MOURNING_WOOD: NpcId = npc_id(325);
/// Pumpkin Moon Pumpking.
pub const NPC_PUMPKING: NpcId = npc_id(327);

/// Frost Moon Present Mimic.
pub const NPC_PRESENT_MIMIC: NpcId = npc_id(341);
/// Frost Moon Flocko.
pub const NPC_FLOCKO: NpcId = npc_id(352);
/// Frost Moon Gingerbread Man.
pub const NPC_GINGERBREAD_MAN: NpcId = npc_id(342);
/// Frost Moon Zombie Elf.
pub const NPC_ZOMBIE_ELF: NpcId = npc_id(338);
/// Frost Moon Elf Archer.
pub const NPC_ELF_ARCHER: NpcId = npc_id(347);
/// Frost Moon Nutcracker.
pub const NPC_NUTCRACKER: NpcId = npc_id(348);
/// Frost Moon Yeti.
pub const NPC_YETI: NpcId = npc_id(343);
/// Frost Moon Everscream.
pub const NPC_EVERSCREAM: NpcId = npc_id(344);
/// Frost Moon Santa-NK1.
pub const NPC_SANTA_NK1: NpcId = npc_id(346);
/// Frost Moon Ice Queen.
pub const NPC_ICE_QUEEN: NpcId = npc_id(345);

/// Old One's Army Etherian Goblin.
pub const NPC_ETHERIAN_GOBLIN: NpcId = npc_id(552);
/// Old One's Army Etherian Javelin Thrower.
pub const NPC_ETHERIAN_JAVELIN: NpcId = npc_id(561);
/// Old One's Army Dark Mage.
pub const NPC_DARK_MAGE: NpcId = npc_id(564);
/// Old One's Army Ogre.
pub const NPC_OGRE: NpcId = npc_id(576);
/// Old One's Army Betsy.
pub const NPC_BETSY: NpcId = npc_id(551);

/// Celestial Pillar: Solar.
pub const NPC_SOLAR_PILLAR: NpcId = npc_id(517);
/// Celestial Pillar: Vortex.
pub const NPC_VORTEX_PILLAR: NpcId = npc_id(422);
/// Celestial Pillar: Nebula.
pub const NPC_NEBULA_PILLAR: NpcId = npc_id(507);
/// Celestial Pillar: Stardust.
pub const NPC_STARDUST_PILLAR: NpcId = npc_id(493);

// ---------------------------------------------------------------------------
// Standard progress invasions
// ---------------------------------------------------------------------------

const GOBLIN_CLASSIC: [NpcId; 5] = [
    NPC_GOBLIN_PEON,
    NPC_GOBLIN_THIEF,
    NPC_GOBLIN_WARRIOR,
    NPC_GOBLIN_SORCERER,
    NPC_GOBLIN_ARCHER,
];
const GOBLIN_HARDMODE: [NpcId; 6] = [
    NPC_GOBLIN_PEON,
    NPC_GOBLIN_THIEF,
    NPC_GOBLIN_WARRIOR,
    NPC_GOBLIN_SORCERER,
    NPC_GOBLIN_ARCHER,
    NPC_GOBLIN_WARLOCK,
];
const FROST_LEGION_POOL: [NpcId; 3] = [NPC_MISTER_STABBY, NPC_SNOWMAN_GANGSTA, NPC_SNOW_BALLA];
const PIRATE_INVASION_POOL: [NpcId; 6] = [
    NPC_PIRATE_DECKHAND,
    NPC_PIRATE_CORSAIR,
    NPC_PIRATE_DEADEYE,
    NPC_PIRATE_CROSSBOWER,
    NPC_PIRATE_CAPTAIN,
    NPC_FLYING_DUTCHMAN,
];
const MARTIAN_MADNESS_POOL: [NpcId; 6] = [
    NPC_MARTIAN_GRUNT,
    NPC_MARTIAN_ENGINEER,
    NPC_MARTIAN_OFFICER,
    NPC_MARTIAN_GIGAZAPPER,
    NPC_MARTIAN_RAY_GUNNER,
    NPC_MARTIAN_SAUCER,
];

/// The four vanilla progress-based invasions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StandardInvasionKind {
    /// Goblin Army.
    GoblinArmy,
    /// Frost Legion.
    FrostLegion,
    /// Pirate Invasion.
    PirateInvasion,
    /// Martian Madness.
    MartianMadness,
}

impl StandardInvasionKind {
    /// Every standard invasion in progression order.
    pub const ALL: [Self; 4] = [
        Self::GoblinArmy,
        Self::FrostLegion,
        Self::PirateInvasion,
        Self::MartianMadness,
    ];

    /// Base invasion size before adding per-player scaling.
    pub const fn base_size(self) -> u32 {
        match self {
            Self::GoblinArmy | Self::FrostLegion | Self::PirateInvasion => 80,
            Self::MartianMadness => 160,
        }
    }

    /// Extra required progress per participating player.
    pub const fn per_player(self) -> u32 {
        40
    }

    /// Required progress for a participant count (minimum one player).
    pub const fn total_required(self, players: u32) -> u32 {
        let participants = if players == 0 { 1 } else { players };
        self.base_size() + self.per_player() * participants
    }

    /// Spawn pool for the invasion; Hardmode adds the Goblin Warlock.
    pub const fn spawn_pool(self, hardmode: bool) -> &'static [NpcId] {
        match self {
            Self::GoblinArmy => {
                if hardmode {
                    &GOBLIN_HARDMODE
                } else {
                    &GOBLIN_CLASSIC
                }
            }
            Self::FrostLegion => &FROST_LEGION_POOL,
            Self::PirateInvasion => &PIRATE_INVASION_POOL,
            Self::MartianMadness => &MARTIAN_MADNESS_POOL,
        }
    }

    /// Deterministic spawn pick from a caller-provided roll.
    pub const fn pick_spawn(self, roll: u32, hardmode: bool) -> NpcId {
        let pool = self.spawn_pool(hardmode);
        let index = (roll as usize) % pool.len();
        pool[index]
    }
}

/// Progress milestone for a standard invasion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StandardInvasionMilestone {
    /// Less than halfway done.
    InProgress,
    /// At least half of the required progress has been reached.
    Halfway,
    /// Required progress reached; the invasion is complete.
    Completed,
}

/// Live state for a Goblin Army, Frost Legion, Pirate Invasion, or Martian Madness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandardInvasion {
    /// Which invasion is active.
    pub kind: StandardInvasionKind,
    /// Accumulated defeat points.
    pub progress: u32,
    /// Progress required to complete the invasion.
    pub total_required: u32,
    /// Whether the completion milestone has been reached.
    pub completed: bool,
    /// Number of registered kill events that awarded points.
    pub kills: u32,
}

impl StandardInvasion {
    /// Begin an invasion scaled to the participant count.
    pub fn new(kind: StandardInvasionKind, players: u32) -> Self {
        Self {
            kind,
            progress: 0,
            total_required: kind.total_required(players),
            completed: false,
            kills: 0,
        }
    }

    /// Progress as a percentage in `0.0..=100.0`.
    pub fn progress_percent(&self) -> f32 {
        if self.total_required == 0 {
            return 100.0;
        }
        (self.progress as f32 / self.total_required as f32) * 100.0
    }

    /// Progress as a normalized fraction in `0.0..=1.0`.
    pub fn progress_fraction(&self) -> f32 {
        if self.total_required == 0 {
            return 1.0;
        }
        self.progress as f32 / self.total_required as f32
    }

    /// Register a kill worth `points` progress.
    ///
    /// Returns `true` only on the call that reaches the completion milestone.
    pub fn register_kill(&mut self, npc_id: NpcId, points: u32) -> bool {
        let _ = npc_id;
        if self.completed || points == 0 {
            return false;
        }
        self.kills = self.kills.saturating_add(1);
        self.progress = self
            .progress
            .saturating_add(points)
            .min(self.total_required);
        if self.progress >= self.total_required {
            self.completed = true;
            return true;
        }
        false
    }

    /// Current milestone category.
    pub fn milestone(&self) -> StandardInvasionMilestone {
        if self.completed {
            StandardInvasionMilestone::Completed
        } else if self.progress.saturating_mul(2) >= self.total_required {
            StandardInvasionMilestone::Halfway
        } else {
            StandardInvasionMilestone::InProgress
        }
    }

    /// Spawn pool for the current invasion.
    pub fn spawn_pool(&self, hardmode: bool) -> &'static [NpcId] {
        self.kind.spawn_pool(hardmode)
    }

    /// Deterministic spawn pick from a caller-provided roll.
    pub fn pick_spawn(&self, roll: u32, hardmode: bool) -> NpcId {
        self.kind.pick_spawn(roll, hardmode)
    }
}

// ---------------------------------------------------------------------------
// Timed wave moons (Pumpkin Moon / Frost Moon)
// ---------------------------------------------------------------------------

const PUMPKIN_MOON_THRESHOLDS: [u32; 15] = [
    0, 40, 80, 120, 180, 240, 300, 400, 500, 600, 800, 1000, 1200, 1500, 2500,
];
const FROST_MOON_THRESHOLDS: [u32; 20] = [
    0, 40, 80, 120, 160, 200, 240, 280, 320, 360, 400, 480, 560, 640, 720, 800, 900, 1000, 1200,
    1500,
];

const PUMPKIN_BASE_POOL: [NpcId; 4] = [
    NPC_SCARECROW,
    NPC_SPLINTERLING,
    NPC_HELLHOUND,
    NPC_POLTERGEIST,
];
const PUMPKIN_MINIBOSS_HORSEMAN: [NpcId; 1] = [NPC_HEADLESS_HORSEMAN];
const PUMPKIN_MINIBOSS_MOURNING_WOOD: [NpcId; 2] = [NPC_HEADLESS_HORSEMAN, NPC_MOURNING_WOOD];
const PUMPKIN_MINIBOSS_PUMPKING: [NpcId; 3] =
    [NPC_HEADLESS_HORSEMAN, NPC_MOURNING_WOOD, NPC_PUMPKING];

const FROST_BASE_POOL: [NpcId; 7] = [
    NPC_PRESENT_MIMIC,
    NPC_FLOCKO,
    NPC_GINGERBREAD_MAN,
    NPC_ZOMBIE_ELF,
    NPC_ELF_ARCHER,
    NPC_NUTCRACKER,
    NPC_YETI,
];
const FROST_MINIBOSS_EVERSCREAM: [NpcId; 1] = [NPC_EVERSCREAM];
const FROST_MINIBOSS_SANTA: [NpcId; 2] = [NPC_EVERSCREAM, NPC_SANTA_NK1];
const FROST_MINIBOSS_ICE_QUEEN: [NpcId; 3] = [NPC_EVERSCREAM, NPC_SANTA_NK1, NPC_ICE_QUEEN];

/// The two timed wave moons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MoonEventKind {
    /// Pumpkin Moon, 15 waves.
    PumpkinMoon,
    /// Frost Moon, 20 waves.
    FrostMoon,
}

impl MoonEventKind {
    /// Both moon events.
    pub const ALL: [Self; 2] = [Self::PumpkinMoon, Self::FrostMoon];

    /// Final wave number.
    pub const fn max_waves(self) -> u8 {
        match self {
            Self::PumpkinMoon => 15,
            Self::FrostMoon => 20,
        }
    }

    /// Cumulative wave-point requirement for reaching `wave`.
    ///
    /// Wave 1 starts at zero points. Out-of-range waves return `u32::MAX`.
    pub const fn wave_threshold(self, wave: u8) -> u32 {
        if wave == 0 {
            return u32::MAX;
        }
        let index = (wave - 1) as usize;
        let thresholds: &[u32] = match self {
            Self::PumpkinMoon => &PUMPKIN_MOON_THRESHOLDS,
            Self::FrostMoon => &FROST_MOON_THRESHOLDS,
        };
        if index < thresholds.len() {
            thresholds[index]
        } else {
            u32::MAX
        }
    }

    /// Base non-miniboss enemy pool.
    pub const fn base_pool(self) -> &'static [NpcId] {
        match self {
            Self::PumpkinMoon => &PUMPKIN_BASE_POOL,
            Self::FrostMoon => &FROST_BASE_POOL,
        }
    }

    /// Minibosses available at `wave`.
    pub const fn miniboss_pool(self, wave: u8) -> &'static [NpcId] {
        match self {
            Self::PumpkinMoon => {
                if wave >= 11 {
                    &PUMPKIN_MINIBOSS_PUMPKING
                } else if wave >= 7 {
                    &PUMPKIN_MINIBOSS_MOURNING_WOOD
                } else if wave >= 4 {
                    &PUMPKIN_MINIBOSS_HORSEMAN
                } else {
                    &[]
                }
            }
            Self::FrostMoon => {
                if wave >= 15 {
                    &FROST_MINIBOSS_ICE_QUEEN
                } else if wave >= 11 {
                    &FROST_MINIBOSS_SANTA
                } else if wave >= 7 {
                    &FROST_MINIBOSS_EVERSCREAM
                } else {
                    &[]
                }
            }
        }
    }
}

/// Midnight-to-dawn wave event state for Pumpkin Moon and Frost Moon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoonEventState {
    /// Which moon event is running.
    pub kind: MoonEventKind,
    /// Current wave, starting at 1.
    pub wave: u8,
    /// Cumulative points earned during the event.
    pub wave_points: u32,
    /// Highest wave reached during this event.
    pub highest_wave: u8,
    /// Whether the event is still active.
    pub active: bool,
    /// Whether the event was terminated by dawn.
    pub ended_by_dawn: bool,
    /// Number of registered kill events.
    pub kills: u32,
}

impl MoonEventState {
    /// Start a moon event at wave 1.
    pub fn new(kind: MoonEventKind) -> Self {
        Self {
            kind,
            wave: 1,
            wave_points: 0,
            highest_wave: 1,
            active: true,
            ended_by_dawn: false,
            kills: 0,
        }
    }

    /// Maximum wave for this moon.
    pub const fn max_waves(&self) -> u8 {
        self.kind.max_waves()
    }

    /// Cumulative points required for the next wave, if not already final.
    pub fn next_wave_threshold(&self) -> Option<u32> {
        if self.wave >= self.kind.max_waves() {
            None
        } else {
            Some(self.kind.wave_threshold(self.wave + 1))
        }
    }

    /// Whether the final wave has been reached.
    pub fn is_final_wave(&self) -> bool {
        self.wave >= self.kind.max_waves()
    }

    /// Register a moon-enemy kill worth `points`.
    ///
    /// Returns `true` if the wave number advanced.
    pub fn register_kill(&mut self, npc_id: NpcId, points: u32) -> bool {
        let _ = npc_id;
        if !self.active || points == 0 {
            return false;
        }
        self.kills = self.kills.saturating_add(1);
        self.wave_points = self.wave_points.saturating_add(points);
        let mut advanced = false;
        while self.wave < self.kind.max_waves() {
            let next = self.kind.wave_threshold(self.wave + 1);
            if self.wave_points >= next {
                self.wave += 1;
                if self.wave > self.highest_wave {
                    self.highest_wave = self.wave;
                }
                advanced = true;
            } else {
                break;
            }
        }
        advanced
    }

    /// Advance the event by a day/night tick.
    ///
    /// Returns `true` when this tick ends the event because dawn arrived.
    pub fn tick(&mut self, is_day: bool) -> bool {
        if self.active && is_day {
            self.active = false;
            self.ended_by_dawn = true;
            return true;
        }
        false
    }

    /// Alias for [`MoonEventState::tick`].
    pub fn on_tick(&mut self, is_day: bool) -> bool {
        self.tick(is_day)
    }

    /// Base enemy pool for the current moon.
    pub fn enemy_pool(&self) -> &'static [NpcId] {
        self.kind.base_pool()
    }

    /// Wave-scaled miniboss pool.
    pub fn miniboss_pool(&self) -> &'static [NpcId] {
        self.kind.miniboss_pool(self.wave)
    }

    /// Combined enemy and miniboss pool for the current wave.
    pub fn spawn_pool(&self) -> Vec<NpcId> {
        let mut pool = Vec::with_capacity(self.enemy_pool().len() + self.miniboss_pool().len());
        pool.extend_from_slice(self.enemy_pool());
        pool.extend_from_slice(self.miniboss_pool());
        pool
    }

    /// Deterministically pick a wave-scaled spawn from `roll`.
    ///
    /// Minibosses appear once unlocked and get one weighted slot in eight.
    pub fn pick_spawn(&self, roll: u32) -> NpcId {
        let minibosses = self.miniboss_pool();
        let base = self.enemy_pool();
        if !minibosses.is_empty() && (roll & 7) == 0 {
            let index = (roll as usize / 8) % minibosses.len();
            minibosses[index]
        } else {
            let index = (roll as usize) % base.len();
            base[index]
        }
    }
}

// ---------------------------------------------------------------------------
// Old One's Army
// ---------------------------------------------------------------------------

/// Minimum inter-wave delay in ticks.
pub const OOA_INTER_WAVE_TICKS: u32 = 300;

/// Old One's Army tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OoaTier {
    /// Tier 1, 5 waves, Dark Mage finale.
    Tier1,
    /// Tier 2, 7 waves, Ogre finale.
    Tier2,
    /// Tier 3, 7 waves, Betsy finale.
    Tier3,
}

impl OoaTier {
    /// All three tiers.
    pub const ALL: [Self; 3] = [Self::Tier1, Self::Tier2, Self::Tier3];

    /// Number of waves in this tier.
    pub const fn max_waves(self) -> u8 {
        match self {
            Self::Tier1 => 5,
            Self::Tier2 | Self::Tier3 => 7,
        }
    }

    /// Eternia Crystal maximum health.
    pub const fn crystal_max_hp(self) -> u32 {
        match self {
            Self::Tier1 => 1_000,
            Self::Tier2 => 3_000,
            Self::Tier3 => 5_000,
        }
    }

    /// Final-wave boss NPC.
    pub const fn boss_npc(self) -> NpcId {
        match self {
            Self::Tier1 => NPC_DARK_MAGE,
            Self::Tier2 => NPC_OGRE,
            Self::Tier3 => NPC_BETSY,
        }
    }

    /// Points needed to clear `wave`.
    pub const fn wave_points_required(self, wave: u8) -> u32 {
        const BASE: u32 = 60;
        BASE.saturating_mul(wave as u32)
    }
}

const OOA_BASE_POOL: [NpcId; 2] = [NPC_ETHERIAN_GOBLIN, NPC_ETHERIAN_JAVELIN];
const OOA_TIER1_FINAL_POOL: [NpcId; 3] = [NPC_ETHERIAN_GOBLIN, NPC_ETHERIAN_JAVELIN, NPC_DARK_MAGE];
const OOA_TIER2_FINAL_POOL: [NpcId; 3] = [NPC_ETHERIAN_GOBLIN, NPC_ETHERIAN_JAVELIN, NPC_OGRE];
const OOA_TIER3_FINAL_POOL: [NpcId; 4] = [
    NPC_ETHERIAN_GOBLIN,
    NPC_ETHERIAN_JAVELIN,
    NPC_OGRE,
    NPC_BETSY,
];

/// Phase of an Old One's Army encounter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OoaPhase {
    /// Enemies are spawning from portals.
    WaveActive,
    /// Wave cleared; waiting for the next wave countdown.
    InterWave {
        /// Remaining ticks before the next wave begins.
        ticks_remaining: u32,
    },
    /// Final wave or finale boss defeated.
    Victory,
    /// Eternia Crystal reached zero health.
    Defeat,
}

impl OoaPhase {
    /// Whether the encounter is still running.
    pub const fn is_active(self) -> bool {
        matches!(self, Self::WaveActive | Self::InterWave { .. })
    }

    /// Whether the encounter was won.
    pub const fn is_victory(self) -> bool {
        matches!(self, Self::Victory)
    }

    /// Whether the encounter was lost.
    pub const fn is_defeat(self) -> bool {
        matches!(self, Self::Defeat)
    }
}

/// A single portal enemy spawn result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OoaPortalSpawn {
    /// Index of the portal that produced the enemy.
    pub portal_index: usize,
    /// NPC ID to spawn.
    pub npc_id: NpcId,
    /// Portal location in world coordinates.
    pub position: IVec2,
}

/// Live state for an Old One's Army encounter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OldOnesArmyState {
    /// Encounter tier.
    pub tier: OoaTier,
    /// Remaining Eternia Crystal health.
    pub crystal_hp: u32,
    /// Maximum Eternia Crystal health for the tier.
    pub crystal_max_hp: u32,
    /// Current wave, starting at 1.
    pub wave: u8,
    /// Points earned during the current wave.
    pub wave_points: u32,
    /// Points required to clear the current wave.
    pub wave_points_required: u32,
    /// Current encounter phase.
    pub phase: OoaPhase,
    /// Eternia Crystal world position.
    pub crystal_position: IVec2,
    /// Portal world positions.
    pub portals: Vec<IVec2>,
    /// Whether the final-wave boss was killed.
    pub boss_defeated: bool,
    /// Total registered kill events while active.
    pub kills: u32,
}

impl OldOnesArmyState {
    /// Start a tier with a default three-portal layout around the crystal.
    pub fn new(tier: OoaTier) -> Self {
        let default_portals = [IVec2::new(-60, 0), IVec2::new(60, 0), IVec2::new(0, -40)];
        Self::with_layout(tier, IVec2::new(0, 0), &default_portals)
    }

    /// Start a tier at explicit crystal and portal positions.
    pub fn with_layout(tier: OoaTier, crystal_position: IVec2, portals: &[IVec2]) -> Self {
        let crystal_max_hp = tier.crystal_max_hp();
        Self {
            tier,
            crystal_hp: crystal_max_hp,
            crystal_max_hp,
            wave: 1,
            wave_points: 0,
            wave_points_required: tier.wave_points_required(1),
            phase: OoaPhase::WaveActive,
            crystal_position,
            portals: Vec::from(portals),
            boss_defeated: false,
            kills: 0,
        }
    }

    /// Whether the encounter is still active.
    pub fn is_active(&self) -> bool {
        self.phase.is_active()
    }

    /// Whether the encounter was won.
    pub fn is_victory(&self) -> bool {
        self.phase.is_victory()
    }

    /// Whether the encounter was lost.
    pub fn is_defeat(&self) -> bool {
        self.phase.is_defeat()
    }

    /// Remaining ticks in the inter-wave countdown, if any.
    pub fn ticks_until_next_wave(&self) -> Option<u32> {
        match self.phase {
            OoaPhase::InterWave { ticks_remaining } => Some(ticks_remaining),
            _ => None,
        }
    }

    /// Spawn pool for the current wave.
    pub fn spawn_pool(&self) -> &'static [NpcId] {
        if self.wave >= self.tier.max_waves() {
            match self.tier {
                OoaTier::Tier1 => &OOA_TIER1_FINAL_POOL,
                OoaTier::Tier2 => &OOA_TIER2_FINAL_POOL,
                OoaTier::Tier3 => &OOA_TIER3_FINAL_POOL,
            }
        } else {
            &OOA_BASE_POOL
        }
    }

    /// Spawn a portal enemy from a deterministic roll.
    pub fn portal_spawn(&self, portal_index: usize, roll: u32) -> Option<OoaPortalSpawn> {
        if self.phase != OoaPhase::WaveActive {
            return None;
        }
        let position = *self.portals.get(portal_index)?;
        let pool = self.spawn_pool();
        let index = (roll as usize) % pool.len();
        Some(OoaPortalSpawn {
            portal_index,
            npc_id: pool[index],
            position,
        })
    }

    /// Spawn only the NPC ID from a portal.
    pub fn spawn_portal_enemy(&self, portal_index: usize, roll: u32) -> Option<NpcId> {
        self.portal_spawn(portal_index, roll)
            .map(|spawn| spawn.npc_id)
    }

    /// Register a kill worth `points` during the active wave.
    pub fn register_kill(&mut self, npc_id: NpcId, points: u32) -> OoaPhase {
        if self.phase != OoaPhase::WaveActive {
            return self.phase;
        }
        self.kills = self.kills.saturating_add(1);
        self.wave_points = self.wave_points.saturating_add(points);
        let is_final = self.wave >= self.tier.max_waves();
        if is_final && npc_id == self.tier.boss_npc() {
            self.boss_defeated = true;
            self.phase = OoaPhase::Victory;
            return self.phase;
        }
        if self.wave_points >= self.wave_points_required {
            if is_final {
                self.phase = OoaPhase::Victory;
            } else {
                self.phase = OoaPhase::InterWave {
                    ticks_remaining: OOA_INTER_WAVE_TICKS,
                };
            }
        }
        self.phase
    }

    /// Advance the inter-wave countdown by one tick.
    pub fn tick(&mut self) -> OoaPhase {
        if let OoaPhase::InterWave { ticks_remaining } = self.phase {
            if ticks_remaining > 1 {
                self.phase = OoaPhase::InterWave {
                    ticks_remaining: ticks_remaining - 1,
                };
            } else {
                self.wave += 1;
                self.wave_points = 0;
                self.wave_points_required = self.tier.wave_points_required(self.wave);
                self.boss_defeated = false;
                self.phase = OoaPhase::WaveActive;
            }
        }
        self.phase
    }

    /// Apply damage to the Eternia Crystal.
    ///
    /// Reaching zero health immediately transitions to [`OoaPhase::Defeat`].
    pub fn damage_crystal(&mut self, damage: u32) -> OoaPhase {
        if self.is_active() {
            self.crystal_hp = self.crystal_hp.saturating_sub(damage);
            if self.crystal_hp == 0 {
                self.phase = OoaPhase::Defeat;
            }
        }
        self.phase
    }

    /// Crystal health as a percentage in `0.0..=100.0`.
    pub fn crystal_percent(&self) -> f32 {
        if self.crystal_max_hp == 0 {
            return 0.0;
        }
        (self.crystal_hp as f32 / self.crystal_max_hp as f32) * 100.0
    }
}

// ---------------------------------------------------------------------------
// Lunar Events / Celestial Pillars
// ---------------------------------------------------------------------------

/// Ticks between destroying the last Celestial Pillar and Moon Lord arrival.
pub const MOON_LORD_COUNTDOWN_TICKS: u32 = 3_600;
/// Vanilla warning shown when the last pillar falls.
pub const IMPENDING_DOOM_MESSAGE: &str = "Impending doom approaches...";
/// Vanilla notice when the countdown finishes.
pub const MOON_LORD_AWAKENED_MESSAGE: &str = "Moon Lord has awoken!";

/// One of the four Celestial Pillars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PillarKind {
    /// Solar Pillar.
    Solar,
    /// Vortex Pillar.
    Vortex,
    /// Nebula Pillar.
    Nebula,
    /// Stardust Pillar.
    Stardust,
}

impl PillarKind {
    /// All four pillars in canonical quarter order.
    pub const ALL: [Self; 4] = [Self::Solar, Self::Vortex, Self::Nebula, Self::Stardust];

    /// Dense index in [`PillarKind::ALL`].
    pub const fn index(self) -> usize {
        match self {
            Self::Solar => 0,
            Self::Vortex => 1,
            Self::Nebula => 2,
            Self::Stardust => 3,
        }
    }

    /// Pillar NPC ID.
    pub const fn npc_id(self) -> NpcId {
        match self {
            Self::Solar => NPC_SOLAR_PILLAR,
            Self::Vortex => NPC_VORTEX_PILLAR,
            Self::Nebula => NPC_NEBULA_PILLAR,
            Self::Stardust => NPC_STARDUST_PILLAR,
        }
    }

    /// Recover a pillar kind from its NPC ID.
    pub fn from_npc_id(npc_id: NpcId) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.npc_id() == npc_id)
    }
}

/// Shield kills needed to break a pillar shield (Classic vs Expert+).
pub const fn shield_kills_required(expert: bool) -> u32 {
    if expert { 150 } else { 100 }
}

/// State of an individual Celestial Pillar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PillarState {
    /// Which pillar this is.
    pub kind: PillarKind,
    /// World position.
    pub position: IVec2,
    /// Enemy kills credited against the pillar shield.
    pub shield_kills: u32,
    /// Kills needed to break the shield.
    pub shield_kills_required: u32,
    /// Whether the shield has been broken.
    pub shield_broken: bool,
    /// Whether the pillar itself has been destroyed.
    pub destroyed: bool,
}

impl PillarState {
    /// Create a shielded pillar at `position`.
    pub fn new(kind: PillarKind, position: IVec2, expert: bool) -> Self {
        Self {
            kind,
            position,
            shield_kills: 0,
            shield_kills_required: shield_kills_required(expert),
            shield_broken: false,
            destroyed: false,
        }
    }

    /// Shield kills still needed to break the shield.
    pub fn shield_remaining(&self) -> u32 {
        self.shield_kills_required.saturating_sub(self.shield_kills)
    }

    /// Whether the shield is still absorbing damage.
    pub fn is_shielded(&self) -> bool {
        !self.shield_broken && !self.destroyed
    }

    /// Whether the pillar can be destroyed.
    pub fn is_vulnerable(&self) -> bool {
        self.shield_broken && !self.destroyed
    }
}

/// Outcome of hitting a pillar shield.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LunarOutcome {
    /// No change (already broken, destroyed, or countdown overriding).
    Ignored,
    /// Shield absorbed the kill; remaining kills reported.
    ShieldHit {
        /// Kills still needed to break the shield.
        remaining: u32,
    },
    /// This hit broke the shield; the pillar is now vulnerable.
    ShieldBroken(PillarKind),
    /// A vulnerable pillar was destroyed.
    PillarDestroyed(PillarKind),
    /// The final pillar fell, starting the Moon Lord countdown.
    CountdownStarted {
        /// Ticks until Moon Lord arrives.
        ticks: u32,
    },
    /// The countdown finished.
    MoonLordReady,
}

/// Live state for the Lunar Events and four Celestial Pillars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LunarEventState {
    /// Whether Expert/Master shield requirements apply (150 instead of 100).
    pub expert: bool,
    /// The four pillar states in [`PillarKind::ALL`] order.
    pub pillars: [PillarState; 4],
    /// Remaining ticks on the Moon Lord countdown.
    pub countdown_ticks: u32,
    /// Whether destroying all four pillars started the countdown.
    pub countdown_started: bool,
    /// Whether the countdown elapsed and Moon Lord is ready to spawn.
    pub moon_lord_ready: bool,
    /// Pending vanilla status notices for the host to display.
    pub notices: Vec<&'static str>,
}

impl LunarEventState {
    /// Start Lunar Events with pillars across the four world quarters.
    pub fn new(expert: bool, world_width: i32, world_height: i32) -> Self {
        let width = world_width.max(4);
        let height = world_height.max(4);
        let quarter_x = width / 4;
        let three_quarter_x = quarter_x * 3;
        let quarter_y = height / 4;
        let three_quarter_y = quarter_y * 3;
        Self {
            expert,
            pillars: [
                PillarState::new(PillarKind::Solar, IVec2::new(quarter_x, quarter_y), expert),
                PillarState::new(
                    PillarKind::Vortex,
                    IVec2::new(three_quarter_x, quarter_y),
                    expert,
                ),
                PillarState::new(
                    PillarKind::Nebula,
                    IVec2::new(quarter_x, three_quarter_y),
                    expert,
                ),
                PillarState::new(
                    PillarKind::Stardust,
                    IVec2::new(three_quarter_x, three_quarter_y),
                    expert,
                ),
            ],
            countdown_ticks: 0,
            countdown_started: false,
            moon_lord_ready: false,
            notices: Vec::new(),
        }
    }

    /// Start Lunar Events using a standard 8400x2400 world.
    pub fn with_default_world(expert: bool) -> Self {
        Self::new(expert, 8_400, 2_400)
    }

    /// Immutable access to a pillar by kind.
    pub fn pillar(&self, kind: PillarKind) -> &PillarState {
        &self.pillars[kind.index()]
    }

    /// Mutable access to a pillar by kind.
    pub fn pillar_mut(&mut self, kind: PillarKind) -> &mut PillarState {
        &mut self.pillars[kind.index()]
    }

    /// Number of pillars still standing (shielded or vulnerable).
    pub fn remaining_pillars(&self) -> usize {
        self.pillars
            .iter()
            .filter(|pillar| !pillar.destroyed)
            .count()
    }

    /// Register one enemy kill against a pillar shield.
    ///
    /// Returns `true` when this kill breaks the shield.
    pub fn register_shield_kill(&mut self, kind: PillarKind) -> bool {
        matches!(
            self.hit_shield(kind, 1),
            LunarOutcome::ShieldBroken(_) | LunarOutcome::CountdownStarted { .. }
        )
    }

    /// Register multiple shield kills at once.
    pub fn hit_shield(&mut self, kind: PillarKind, kills: u32) -> LunarOutcome {
        let pillar = &mut self.pillars[kind.index()];
        if pillar.destroyed || pillar.shield_broken {
            return LunarOutcome::Ignored;
        }
        let total = pillar.shield_kills.saturating_add(kills);
        if total >= pillar.shield_kills_required {
            pillar.shield_kills = pillar.shield_kills_required;
            pillar.shield_broken = true;
            LunarOutcome::ShieldBroken(kind)
        } else {
            pillar.shield_kills = total;
            LunarOutcome::ShieldHit {
                remaining: pillar.shield_kills_required - total,
            }
        }
    }

    /// Destroy a vulnerable pillar. Returns `true` when the pillar actually falls.
    pub fn destroy_pillar(&mut self, kind: PillarKind) -> bool {
        let pillar = &mut self.pillars[kind.index()];
        if pillar.destroyed || !pillar.shield_broken {
            return false;
        }
        pillar.destroyed = true;
        self.maybe_start_countdown();
        true
    }

    /// Destroy a pillar by its NPC ID, if its shield is already broken.
    pub fn kill_pillar_npc(&mut self, npc_id: NpcId) -> bool {
        match PillarKind::from_npc_id(npc_id) {
            Some(kind) => self.destroy_pillar(kind),
            None => false,
        }
    }

    fn maybe_start_countdown(&mut self) {
        if self.countdown_started || self.moon_lord_ready {
            return;
        }
        if self.pillars.iter().all(|pillar| pillar.destroyed) {
            self.countdown_started = true;
            self.countdown_ticks = MOON_LORD_COUNTDOWN_TICKS;
            self.notices.push(IMPENDING_DOOM_MESSAGE);
        }
    }

    /// Advance the countdown by one tick.
    ///
    /// Returns the remaining countdown ticks (zero when inactive or ready).
    pub fn tick(&mut self) -> u32 {
        if self.countdown_started && !self.moon_lord_ready && self.countdown_ticks > 0 {
            self.countdown_ticks -= 1;
            if self.countdown_ticks == 0 {
                self.moon_lord_ready = true;
                self.notices.push(MOON_LORD_AWAKENED_MESSAGE);
            }
        }
        self.countdown_ticks
    }

    /// Pending notices without draining them.
    pub fn notices(&self) -> &[&'static str] {
        &self.notices
    }

    /// Remove and return pending notices for host display.
    pub fn take_notices(&mut self) -> Vec<&'static str> {
        core::mem::take(&mut self.notices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_invasions_scale_required_progress() {
        let goblin = StandardInvasion::new(StandardInvasionKind::GoblinArmy, 1);
        assert_eq!(goblin.total_required, 120);
        assert_eq!(goblin.progress, 0);
        assert_eq!(goblin.progress_percent(), 0.0);
        assert_eq!(goblin.milestone(), StandardInvasionMilestone::InProgress);

        let goblin_two = StandardInvasion::new(StandardInvasionKind::GoblinArmy, 2);
        assert_eq!(goblin_two.total_required, 160);

        let frost = StandardInvasion::new(StandardInvasionKind::FrostLegion, 3);
        assert_eq!(frost.total_required, 200);

        let pirate = StandardInvasion::new(StandardInvasionKind::PirateInvasion, 1);
        assert_eq!(pirate.total_required, 120);

        let martian = StandardInvasion::new(StandardInvasionKind::MartianMadness, 1);
        assert_eq!(martian.total_required, 200);
        let martian_three = StandardInvasion::new(StandardInvasionKind::MartianMadness, 3);
        assert_eq!(martian_three.total_required, 280);
    }

    #[test]
    fn goblin_pirate_and_martian_progress_to_completion() {
        let mut goblin = StandardInvasion::new(StandardInvasionKind::GoblinArmy, 1);
        assert!(!goblin.register_kill(NPC_GOBLIN_PEON, 59));
        assert_eq!(goblin.progress, 59);
        assert_eq!(goblin.milestone(), StandardInvasionMilestone::InProgress);
        assert_eq!(goblin.progress_percent(), 59.0 / 120.0 * 100.0);

        assert!(!goblin.register_kill(NPC_GOBLIN_THIEF, 1));
        assert_eq!(goblin.milestone(), StandardInvasionMilestone::Halfway);

        assert!(goblin.register_kill(NPC_GOBLIN_WARRIOR, 60));
        assert!(goblin.completed);
        assert_eq!(goblin.progress, 120);
        assert_eq!(goblin.progress_percent(), 100.0);
        assert_eq!(goblin.milestone(), StandardInvasionMilestone::Completed);
        assert!(!goblin.register_kill(NPC_GOBLIN_PEON, 10));
        assert_eq!(goblin.progress, 120);

        let mut pirate = StandardInvasion::new(StandardInvasionKind::PirateInvasion, 2);
        assert!(!pirate.register_kill(NPC_PIRATE_CAPTAIN, 100));
        assert!(pirate.register_kill(NPC_FLYING_DUTCHMAN, 60));
        assert!(pirate.completed);
        assert_eq!(pirate.progress, 160);

        let mut martian = StandardInvasion::new(StandardInvasionKind::MartianMadness, 1);
        assert!(!martian.register_kill(NPC_MARTIAN_SAUCER, 199));
        assert!(martian.register_kill(NPC_MARTIAN_GRUNT, 1));
        assert!(martian.completed);
        assert_eq!(martian.progress, 200);
    }

    #[test]
    fn standard_invasion_spawn_pools_and_hardmode_warlock() {
        assert_eq!(StandardInvasionKind::GoblinArmy.spawn_pool(false).len(), 5);
        assert_eq!(StandardInvasionKind::GoblinArmy.spawn_pool(true).len(), 6);
        assert!(
            StandardInvasionKind::GoblinArmy
                .spawn_pool(false)
                .contains(&NPC_GOBLIN_ARCHER)
        );
        assert!(
            !StandardInvasionKind::GoblinArmy
                .spawn_pool(false)
                .contains(&NPC_GOBLIN_WARLOCK)
        );
        assert!(
            StandardInvasionKind::GoblinArmy
                .spawn_pool(true)
                .contains(&NPC_GOBLIN_WARLOCK)
        );

        assert_eq!(
            StandardInvasionKind::GoblinArmy.pick_spawn(0, false),
            NPC_GOBLIN_PEON
        );
        assert_eq!(
            StandardInvasionKind::GoblinArmy.pick_spawn(5, true),
            NPC_GOBLIN_WARLOCK
        );

        let frost = StandardInvasion::new(StandardInvasionKind::FrostLegion, 1);
        assert_eq!(frost.pick_spawn(0, false), NPC_MISTER_STABBY);
        assert_eq!(frost.pick_spawn(1, false), NPC_SNOWMAN_GANGSTA);
        assert_eq!(frost.pick_spawn(2, false), NPC_SNOW_BALLA);

        let pirate = StandardInvasion::new(StandardInvasionKind::PirateInvasion, 1);
        assert_eq!(pirate.pick_spawn(5, false), NPC_FLYING_DUTCHMAN);

        let martian = StandardInvasion::new(StandardInvasionKind::MartianMadness, 1);
        assert_eq!(martian.pick_spawn(5, false), NPC_MARTIAN_SAUCER);
    }

    #[test]
    fn pumpkin_moon_reaches_wave_fifteen_with_vanilla_thresholds() {
        assert_eq!(MoonEventKind::PumpkinMoon.max_waves(), 15);
        assert_eq!(MoonEventKind::PumpkinMoon.wave_threshold(1), 0);
        assert_eq!(MoonEventKind::PumpkinMoon.wave_threshold(2), 40);
        assert_eq!(MoonEventKind::PumpkinMoon.wave_threshold(5), 180);
        assert_eq!(MoonEventKind::PumpkinMoon.wave_threshold(14), 1500);
        assert_eq!(MoonEventKind::PumpkinMoon.wave_threshold(15), 2500);

        let mut moon = MoonEventState::new(MoonEventKind::PumpkinMoon);
        assert_eq!(moon.wave, 1);
        assert!(moon.active);
        assert!(moon.enemy_pool().contains(&NPC_SCARECROW));
        assert!(moon.enemy_pool().contains(&NPC_SPLINTERLING));
        assert!(moon.enemy_pool().contains(&NPC_HELLHOUND));
        assert!(moon.enemy_pool().contains(&NPC_POLTERGEIST));
        assert!(moon.miniboss_pool().is_empty());

        assert!(!moon.register_kill(NPC_SCARECROW, 39));
        assert_eq!(moon.wave, 1);
        assert!(moon.register_kill(NPC_SCARECROW, 1));
        assert_eq!(moon.wave, 2);

        let mut previous = MoonEventKind::PumpkinMoon.wave_threshold(2);
        for target in 3..=15 {
            let threshold = MoonEventKind::PumpkinMoon.wave_threshold(target);
            let delta = threshold - previous;
            previous = threshold;
            assert!(moon.register_kill(NPC_SCARECROW, delta));
            assert_eq!(moon.wave, target);
            assert_eq!(moon.highest_wave, target);
        }
        assert_eq!(moon.wave_points, 2500);
        assert!(moon.is_final_wave());
        assert_eq!(moon.next_wave_threshold(), None);
        assert!(!moon.register_kill(NPC_PUMPKING, 500));
        assert_eq!(moon.wave, 15);

        assert!(!moon.register_kill(NPC_SCARECROW, 10));
        assert_eq!(moon.wave, 15);
        assert_eq!(moon.highest_wave, 15);
    }

    #[test]
    fn pumpkin_moon_spawn_pool_scales_with_wave() {
        assert_eq!(MoonEventKind::PumpkinMoon.miniboss_pool(3).len(), 0);
        assert_eq!(
            MoonEventKind::PumpkinMoon.miniboss_pool(4),
            &[NPC_HEADLESS_HORSEMAN]
        );
        assert_eq!(
            MoonEventKind::PumpkinMoon.miniboss_pool(7),
            &[NPC_HEADLESS_HORSEMAN, NPC_MOURNING_WOOD]
        );
        assert_eq!(
            MoonEventKind::PumpkinMoon.miniboss_pool(11),
            &[NPC_HEADLESS_HORSEMAN, NPC_MOURNING_WOOD, NPC_PUMPKING]
        );

        let mut moon = MoonEventState::new(MoonEventKind::PumpkinMoon);
        for _ in 0..15 {
            moon.register_kill(NPC_SCARECROW, 2500);
        }
        assert_eq!(moon.wave, 15);
        assert!(moon.spawn_pool().contains(&NPC_PUMPKING));
        assert_eq!(moon.pick_spawn(0), NPC_HEADLESS_HORSEMAN);
        assert_eq!(moon.pick_spawn(3), NPC_POLTERGEIST);
    }

    #[test]
    fn frost_moon_reaches_wave_twenty_and_ends_at_dawn() {
        assert_eq!(MoonEventKind::FrostMoon.max_waves(), 20);
        assert_eq!(MoonEventKind::FrostMoon.wave_threshold(1), 0);
        assert_eq!(MoonEventKind::FrostMoon.wave_threshold(2), 40);
        assert_eq!(MoonEventKind::FrostMoon.wave_threshold(20), 1500);

        let mut moon = MoonEventState::new(MoonEventKind::FrostMoon);
        let base = moon.enemy_pool();
        assert!(base.contains(&NPC_PRESENT_MIMIC));
        assert!(base.contains(&NPC_FLOCKO));
        assert!(base.contains(&NPC_GINGERBREAD_MAN));
        assert!(base.contains(&NPC_ZOMBIE_ELF));
        assert!(base.contains(&NPC_ELF_ARCHER));
        assert!(base.contains(&NPC_NUTCRACKER));
        assert!(base.contains(&NPC_YETI));

        let mut previous = 0;
        for target in 2..=20 {
            let threshold = MoonEventKind::FrostMoon.wave_threshold(target);
            let delta = threshold - previous;
            previous = threshold;
            assert!(moon.register_kill(NPC_ELF_ARCHER, delta));
            assert_eq!(moon.wave, target);
        }
        assert_eq!(moon.wave, 20);
        assert_eq!(moon.wave_points, 1500);
        assert!(moon.is_final_wave());

        assert_eq!(MoonEventKind::FrostMoon.miniboss_pool(7), &[NPC_EVERSCREAM]);
        assert_eq!(
            MoonEventKind::FrostMoon.miniboss_pool(11),
            &[NPC_EVERSCREAM, NPC_SANTA_NK1]
        );
        assert_eq!(
            MoonEventKind::FrostMoon.miniboss_pool(15),
            &[NPC_EVERSCREAM, NPC_SANTA_NK1, NPC_ICE_QUEEN]
        );
        assert!(moon.spawn_pool().contains(&NPC_ICE_QUEEN));

        assert!(!moon.tick(false));
        assert!(moon.active);
        assert!(!moon.ended_by_dawn);

        assert!(moon.tick(true));
        assert!(!moon.active);
        assert!(moon.ended_by_dawn);
        assert!(!moon.tick(true));
        assert!(!moon.register_kill(NPC_ICE_QUEEN, 100));
        assert_eq!(moon.wave, 20);
    }

    #[test]
    fn old_ones_army_tier_progression_and_portal_spawns() {
        assert_eq!(OoaTier::Tier1.max_waves(), 5);
        assert_eq!(OoaTier::Tier2.max_waves(), 7);
        assert_eq!(OoaTier::Tier3.max_waves(), 7);
        assert_eq!(OoaTier::Tier1.crystal_max_hp(), 1000);
        assert_eq!(OoaTier::Tier2.crystal_max_hp(), 3000);
        assert_eq!(OoaTier::Tier3.crystal_max_hp(), 5000);
        assert_eq!(OoaTier::Tier1.boss_npc(), NPC_DARK_MAGE);
        assert_eq!(OoaTier::Tier2.boss_npc(), NPC_OGRE);
        assert_eq!(OoaTier::Tier3.boss_npc(), NPC_BETSY);

        let layout_portals = [IVec2::new(-50, 0), IVec2::new(50, 0), IVec2::new(0, -30)];
        let mut army =
            OldOnesArmyState::with_layout(OoaTier::Tier1, IVec2::new(0, 10), &layout_portals);
        assert_eq!(army.crystal_hp, 1000);
        assert_eq!(army.wave, 1);
        assert_eq!(army.phase, OoaPhase::WaveActive);
        assert_eq!(army.crystal_percent(), 100.0);

        let spawn = army.portal_spawn(1, 1).unwrap();
        assert_eq!(spawn.portal_index, 1);
        assert_eq!(spawn.npc_id, NPC_ETHERIAN_JAVELIN);
        assert_eq!(spawn.position, IVec2::new(50, 0));
        assert_eq!(army.spawn_portal_enemy(0, 0), Some(NPC_ETHERIAN_GOBLIN));
        assert_eq!(army.spawn_portal_enemy(3, 0), None);

        for expected_wave in 1..=4 {
            assert_eq!(army.wave, expected_wave);
            assert_eq!(army.phase, OoaPhase::WaveActive);
            let required = army.wave_points_required;
            assert_eq!(
                army.register_kill(NPC_ETHERIAN_GOBLIN, required - 1),
                OoaPhase::WaveActive
            );
            let phase = army.register_kill(NPC_ETHERIAN_GOBLIN, 1);
            assert_eq!(
                phase,
                OoaPhase::InterWave {
                    ticks_remaining: OOA_INTER_WAVE_TICKS
                }
            );
            assert_eq!(army.portal_spawn(0, 0), None);
            assert_eq!(army.ticks_until_next_wave(), Some(OOA_INTER_WAVE_TICKS));
            for _ in 0..OOA_INTER_WAVE_TICKS - 1 {
                army.tick();
            }
            assert_eq!(army.wave, expected_wave);
            assert_eq!(army.ticks_until_next_wave(), Some(1));
            army.tick();
            assert_eq!(army.wave, expected_wave + 1);
            assert_eq!(army.phase, OoaPhase::WaveActive);
        }

        assert_eq!(army.wave, 5);
        assert_eq!(army.spawn_pool(), &OOA_TIER1_FINAL_POOL[..]);
        assert_eq!(army.spawn_portal_enemy(0, 2), Some(NPC_DARK_MAGE));

        // A non-boss kill can still clear the final wave via points.
        assert_eq!(
            army.register_kill(NPC_ETHERIAN_GOBLIN, army.wave_points_required),
            OoaPhase::Victory
        );
        assert!(army.is_victory());
        assert!(!army.is_active());
        assert_eq!(army.portal_spawn(0, 0), None);
    }

    #[test]
    fn old_ones_army_boss_and_crystal_defeat() {
        let mut tier1 = OldOnesArmyState::new(OoaTier::Tier1);
        for _ in 0..4 {
            let required = tier1.wave_points_required;
            tier1.register_kill(NPC_ETHERIAN_GOBLIN, required);
            assert!(tier1.is_active() || tier1.is_victory());
            for _ in 0..OOA_INTER_WAVE_TICKS {
                tier1.tick();
            }
        }
        assert_eq!(tier1.wave, 5);
        assert_eq!(tier1.register_kill(NPC_DARK_MAGE, 1), OoaPhase::Victory);
        assert!(tier1.is_victory());

        let mut tier2 = OldOnesArmyState::new(OoaTier::Tier2);
        for _ in 0..6 {
            let required = tier2.wave_points_required;
            tier2.register_kill(NPC_ETHERIAN_JAVELIN, required);
            for _ in 0..OOA_INTER_WAVE_TICKS {
                tier2.tick();
            }
        }
        assert_eq!(tier2.wave, 7);
        assert_eq!(tier2.register_kill(NPC_OGRE, 0), OoaPhase::Victory);

        let mut tier3 = OldOnesArmyState::new(OoaTier::Tier3);
        for _ in 0..6 {
            let required = tier3.wave_points_required;
            tier3.register_kill(NPC_ETHERIAN_JAVELIN, required);
            for _ in 0..OOA_INTER_WAVE_TICKS {
                tier3.tick();
            }
        }
        assert_eq!(tier3.wave, 7);
        assert_eq!(tier3.register_kill(NPC_BETSY, 1), OoaPhase::Victory);
        assert!(tier3.is_victory());

        let mut defeated = OldOnesArmyState::new(OoaTier::Tier1);
        assert_eq!(defeated.damage_crystal(400), OoaPhase::WaveActive);
        assert_eq!(defeated.crystal_hp, 600);
        assert!((defeated.crystal_percent() - 60.0).abs() < 1e-4);
        assert_eq!(defeated.damage_crystal(600), OoaPhase::Defeat);
        assert_eq!(defeated.crystal_hp, 0);
        assert!(defeated.is_defeat());
        assert!(!defeated.is_active());
        assert_eq!(defeated.damage_crystal(50), OoaPhase::Defeat);
        assert_eq!(defeated.register_kill(NPC_BETSY, 1000), OoaPhase::Defeat);
        assert_eq!(defeated.portal_spawn(0, 0), None);
    }

    #[test]
    fn lunar_pillars_place_across_world_quarters() {
        let event = LunarEventState::new(false, 8_400, 2_400);
        let positions: Vec<IVec2> = event.pillars.iter().map(|p| p.position).collect();
        assert_eq!(positions[0], IVec2::new(2_100, 600));
        assert_eq!(positions[1], IVec2::new(6_300, 600));
        assert_eq!(positions[2], IVec2::new(2_100, 1_800));
        assert_eq!(positions[3], IVec2::new(6_300, 1_800));
        for (index, position) in positions.iter().enumerate() {
            for other in &positions[index + 1..] {
                assert_ne!(position, other);
            }
        }
        assert_eq!(event.pillar(PillarKind::Solar).kind, PillarKind::Solar);
        assert_eq!(
            event.pillar(PillarKind::Vortex).kind.npc_id(),
            NPC_VORTEX_PILLAR
        );
        assert_eq!(event.remaining_pillars(), 4);
        assert!(!event.countdown_started);
        assert!(!event.moon_lord_ready);
    }

    #[test]
    fn lunar_classic_shield_requires_100_kills() {
        assert_eq!(shield_kills_required(false), 100);
        assert_eq!(shield_kills_required(true), 150);

        let mut event = LunarEventState::new(false, 8_400, 2_400);
        assert!(!event.kill_pillar_npc(NPC_SOLAR_PILLAR));

        for kind in PillarKind::ALL {
            for _ in 0..99 {
                assert!(!event.register_shield_kill(kind));
            }
            assert_eq!(event.pillar(kind).shield_kills, 99);
            assert_eq!(event.pillar(kind).shield_remaining(), 1);
            assert!(event.pillar(kind).is_shielded());
            assert!(!event.pillar(kind).shield_broken);
            assert!(event.register_shield_kill(kind));
            assert!(event.pillar(kind).shield_broken);
        }
    }

    #[test]
    fn lunar_shield_break_destruction_and_countdown() {
        let mut event = LunarEventState::new(false, 8_400, 2_400);
        for kind in PillarKind::ALL {
            assert!(!event.destroy_pillar(kind));
            for _ in 0..99 {
                assert!(!event.register_shield_kill(kind));
            }
            assert!(event.register_shield_kill(kind));
            assert!(event.pillar(kind).shield_broken);
            assert!(event.pillar(kind).is_vulnerable());
            assert!(!event.pillar(kind).is_shielded());
            assert_eq!(event.pillar(kind).shield_remaining(), 0);
            assert!(!event.register_shield_kill(kind));
        }

        assert_eq!(event.remaining_pillars(), 4);
        assert!(!event.kill_pillar_npc(NPC_GOBLIN_PEON));
        assert!(event.kill_pillar_npc(NPC_SOLAR_PILLAR));
        assert!(event.pillar(PillarKind::Solar).destroyed);
        assert_eq!(event.remaining_pillars(), 3);
        assert!(!event.kill_pillar_npc(NPC_SOLAR_PILLAR));
        assert!(!event.countdown_started);
        assert_eq!(event.tick(), 0);

        assert!(event.kill_pillar_npc(NPC_VORTEX_PILLAR));
        assert!(event.kill_pillar_npc(NPC_NEBULA_PILLAR));
        assert_eq!(event.remaining_pillars(), 1);
        assert!(!event.countdown_started);
        assert_eq!(event.tick(), 0);

        assert!(event.kill_pillar_npc(NPC_STARDUST_PILLAR));
        assert_eq!(event.remaining_pillars(), 0);
        assert!(event.countdown_started);
        assert_eq!(event.countdown_ticks, MOON_LORD_COUNTDOWN_TICKS);
        assert_eq!(event.countdown_ticks, 3_600);
        assert!(!event.moon_lord_ready);
        assert_eq!(event.notices(), &[IMPENDING_DOOM_MESSAGE]);
        assert_eq!(event.notices()[0], "Impending doom approaches...");

        for _ in 0..3_599 {
            assert_eq!(event.tick(), event.countdown_ticks);
        }
        assert_eq!(event.countdown_ticks, 1);
        assert!(!event.moon_lord_ready);
        assert!(!event.notices().contains(&MOON_LORD_AWAKENED_MESSAGE));

        assert_eq!(event.tick(), 0);
        assert!(event.moon_lord_ready);
        assert!(event.notices().contains(&MOON_LORD_AWAKENED_MESSAGE));
        assert_eq!(event.tick(), 0);
        assert_eq!(
            event.take_notices(),
            Vec::from([IMPENDING_DOOM_MESSAGE, MOON_LORD_AWAKENED_MESSAGE])
        );
        assert!(event.notices().is_empty());
    }

    #[test]
    fn lunar_expert_requires_150_shield_kills() {
        let mut event = LunarEventState::with_default_world(true);
        assert_eq!(event.pillar(PillarKind::Solar).shield_kills_required, 150);

        for _ in 0..149 {
            assert!(!event.register_shield_kill(PillarKind::Solar));
        }
        assert_eq!(event.pillar(PillarKind::Solar).shield_kills, 149);
        assert!(!event.pillar(PillarKind::Solar).shield_broken);
        assert!(event.register_shield_kill(PillarKind::Solar));
        assert!(event.pillar(PillarKind::Solar).shield_broken);

        assert_eq!(
            event.hit_shield(PillarKind::Vortex, 149),
            LunarOutcome::ShieldHit { remaining: 1 }
        );
        assert_eq!(
            event.hit_shield(PillarKind::Vortex, 1),
            LunarOutcome::ShieldBroken(PillarKind::Vortex)
        );
        assert_eq!(
            event.hit_shield(PillarKind::Vortex, 10),
            LunarOutcome::Ignored
        );
    }
}
