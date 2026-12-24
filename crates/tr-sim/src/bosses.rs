//! Deterministic progression and optional boss encounter state machines.
//!
//! Every encounter is a small multi-part machine advanced one tick at a time.
//! There is no random source: movement, attack cadence, phase transitions, and
//! defeat conditions depend only on the encounter state and explicit inputs.

use alloc::vec::Vec;
use tr_core::{ItemId, NpcId, ProjId, Vec2};

pub use crate::combat::DifficultyMode;
use crate::projectile::{ProjAiStyle, Projectile};
use crate::tiles::TILE_SIZE_F32;

/// Health for a single encounter. Summoned minions never change the denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BossBarSnapshot {
    pub name: &'static str,
    pub boss_head_id: u16,
    pub life: i32,
    pub max_life: i32,
    pub enraged: bool,
}

impl BossBarSnapshot {
    fn from_parts(
        name: &'static str,
        boss_head_id: u16,
        enraged: bool,
        parts: &[BossPart],
    ) -> Self {
        let mut bar = Self {
            name,
            boss_head_id,
            enraged,
            life: 0,
            max_life: 0,
        };
        for part in parts {
            bar.max_life = bar.max_life.saturating_add(part.max_life);
            if part.is_alive() {
                bar.life = bar.life.saturating_add(part.life);
            }
        }
        bar
    }
}

/// Inputs sampled together at the start of a simulation tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BossStepContext {
    pub target_pos: Vec2,
    pub target_alive: bool,
    pub is_day: bool,
    pub in_home_biome: bool,
    pub difficulty: DifficultyMode,
}

impl BossStepContext {
    fn expert(self) -> bool {
        matches!(
            self.difficulty,
            DifficultyMode::Expert | DifficultyMode::Master
        )
    }
}

/// Main-progression bosses from the King Slime through the Moon Lord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BossKind {
    KingSlime,
    EyeOfCthulhu,
    EaterOfWorlds,
    BrainOfCthulhu,
    QueenBee,
    Skeletron,
    WallOfFlesh,
    TheTwins,
    TheDestroyer,
    SkeletronPrime,
    Plantera,
    Golem,
    LunaticCultist,
    CelestialPillars,
    MoonLord,
}

impl BossKind {
    /// Every progression boss in vanilla order.
    pub const ALL: [Self; 15] = [
        Self::KingSlime,
        Self::EyeOfCthulhu,
        Self::EaterOfWorlds,
        Self::BrainOfCthulhu,
        Self::QueenBee,
        Self::Skeletron,
        Self::WallOfFlesh,
        Self::TheTwins,
        Self::TheDestroyer,
        Self::SkeletronPrime,
        Self::Plantera,
        Self::Golem,
        Self::LunaticCultist,
        Self::CelestialPillars,
        Self::MoonLord,
    ];

    /// Display name matching the vanilla encounter.
    pub const fn name(self) -> &'static str {
        match self {
            Self::KingSlime => "King Slime",
            Self::EyeOfCthulhu => "Eye of Cthulhu",
            Self::EaterOfWorlds => "Eater of Worlds",
            Self::BrainOfCthulhu => "Brain of Cthulhu",
            Self::QueenBee => "Queen Bee",
            Self::Skeletron => "Skeletron",
            Self::WallOfFlesh => "Wall of Flesh",
            Self::TheTwins => "The Twins",
            Self::TheDestroyer => "The Destroyer",
            Self::SkeletronPrime => "Skeletron Prime",
            Self::Plantera => "Plantera",
            Self::Golem => "Golem",
            Self::LunaticCultist => "Lunatic Cultist",
            Self::CelestialPillars => "Celestial Pillars",
            Self::MoonLord => "Moon Lord",
        }
    }

    /// Whether the encounter belongs to Hardmode progression.
    pub const fn is_hardmode(self) -> bool {
        matches!(
            self,
            Self::TheTwins
                | Self::TheDestroyer
                | Self::SkeletronPrime
                | Self::Plantera
                | Self::Golem
                | Self::LunaticCultist
                | Self::CelestialPillars
                | Self::MoonLord
        )
    }
}

/// Broad encounter phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BossPhase {
    Phase1,
    Phase2,
    Enraged,
    Defeated,
    Despawned,
}

impl BossPhase {
    /// Whether no further simulation happens in this phase.
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Defeated | Self::Despawned)
    }

    /// Whether the encounter is still active.
    pub const fn is_alive(self) -> bool {
        !self.is_terminal()
    }
}

/// One independently damageable piece of a boss encounter.
#[derive(Clone, Debug, PartialEq)]
pub struct BossPart {
    pub part_id: u16,
    pub name: &'static str,
    pub position: Vec2,
    pub velocity: Vec2,
    pub width: f32,
    pub height: f32,
    pub life: i32,
    pub max_life: i32,
    pub defense: i32,
    pub damage: i32,
    pub vulnerable: bool,
    pub active: bool,
}

impl BossPart {
    fn below_percent(&self, percent: i64) -> bool {
        i64::from(self.life) * 100 < i64::from(self.max_life) * percent
    }

    fn take_hit(&mut self, amount: i32) -> i32 {
        if amount <= 0 || !self.is_alive() || !self.vulnerable {
            return 0;
        }
        let dealt = amount.saturating_sub(self.defense).clamp(1, self.life);
        self.life -= dealt;
        self.active = self.life != 0;
        dealt
    }

    pub fn center(&self) -> Vec2 {
        self.position + Vec2::new(self.width, self.height) * 0.5
    }

    /// Whether this part can currently be targeted.
    pub fn is_alive(&self) -> bool {
        self.active && self.life > 0
    }
}

/// A projectile request produced by a boss attack tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BossProjectileSpawn {
    pub origin: Vec2,
    pub velocity: Vec2,
    pub damage: i32,
    pub proj_id: ProjId,
}

/// Cached kill/split indices used by the worm and cultist machines.
const PART_CORE: u16 = 0;
const PART_WORM_HEAD: u16 = 1;
const PART_WORM_BODY: u16 = 2;
const PART_WORM_TAIL: u16 = 3;
const PART_PROBE: u16 = 139;
const PART_TRUE_EYE: u16 = 400;
const EOW_BODY_SEGMENTS: usize = 6;
const BRAIN_CREEPERS: usize = 20;
const DESTROYER_BODY_SEGMENTS: usize = 8;
const PILLAR_SHIELD_CHARGES: i32 = 100;
const CULTIST_CYCLE_TICKS: u32 = 60;

const PROJ_STINGER: u16 = 55;
const PROJ_SKULL: u16 = 585;
const PROJ_DARK_SKULL: u16 = 270;
const PROJ_WOF_LEECH: u16 = 472;
const PROJ_EYE_LASER: u16 = 83;
const PROJ_CURSED_FLAME: u16 = 96;
const PROJ_PROBE: u16 = 101;
const PROJ_BOMB: u16 = 134;
const PROJ_PRIME_LASER: u16 = 100;
const PROJ_PLANTERA_SEED: u16 = 275;
const PROJ_GOLEM_LASER: u16 = 259;
const PROJ_CULTIST_FIREBALL: u16 = 467;
const PROJ_CULTIST_LIGHTNING: u16 = 468;
const PROJ_PILLAR_LASER: u16 = 601;
const PROJ_PHANTASMAL_EYE: u16 = 452;
const PROJ_PHANTASMAL_DEATHRAY: u16 = 455;
const PROJ_QUEEN_GEL: u16 = 926;
const PROJ_REGAL_GEL: u16 = 922;
const PROJ_CRYSTAL_SPIKE: u16 = 920;
const PROJ_BOUNCY_BALL: u16 = 921;
const PROJ_PRISMATIC_BOLT: u16 = 873;
const PROJ_SUN_DANCE: u16 = 923;
const PROJ_EVERLASTING_RAINBOW: u16 = 872;
const PROJ_ETHEREAL_LANCE: u16 = 919;
const PROJ_SHARKNADO: u16 = 384;
const PROJ_CTHULHUNADO: u16 = 386;
const PROJ_ICE_SPIKE: u16 = 961;
const PROJ_SHADOW_HAND: u16 = 965;

impl BossProjectileSpawn {
    /// Construct a hostile projectile for the simulation pool. Homing shots
    /// use the targets passed to `ProjectilePool::step_all`.
    pub fn into_projectile(self) -> Projectile {
        let mut shot = Projectile::new(
            self.proj_id,
            ProjAiStyle::Bullet,
            usize::MAX,
            self.origin,
            self.velocity,
            self.damage,
        );
        shot.friendly = false;
        shot.hostile = true;
        match self.proj_id.get() {
            PROJ_DARK_SKULL | PROJ_PRISMATIC_BOLT => {
                shot.ai_style = ProjAiStyle::MagicBolt;
                shot.ai[0] = 1.0;
                shot.tile_collide = false;
            }
            PROJ_QUEEN_GEL | PROJ_BOUNCY_BALL => {
                shot.ai_style = ProjAiStyle::Thrown;
                shot.max_bounces = 3;
            }
            PROJ_ICE_SPIKE
            | PROJ_SHADOW_HAND
            | PROJ_ETHEREAL_LANCE
            | PROJ_EVERLASTING_RAINBOW
            | PROJ_REGAL_GEL
            | PROJ_SHARKNADO
            | PROJ_CTHULHUNADO => {
                shot.tile_collide = false;
            }
            _ => {}
        }
        shot
    }

    /// A sweeping ray is sampled anew each tick. Test a circular hurtbox
    /// against the current segment instead of accumulating moving bullets.
    pub fn beam_hits(&self, center: Vec2, radius: f32) -> bool {
        let (length, half_width) = match self.proj_id.get() {
            PROJ_PHANTASMAL_DEATHRAY => (2400.0, 18.0),
            PROJ_SUN_DANCE => (1200.0, 15.0),
            _ => return false,
        };
        let axis = aim_velocity(Vec2::ZERO, self.velocity, 1.0);
        let offset = center - self.origin;
        let closest = axis * offset.dot(axis).clamp(0.0, length);
        let reach = half_width + radius;
        (offset - closest).length_squared() <= reach * reach
    }
}

/// A complete deterministic boss encounter.
#[derive(Clone, Debug, PartialEq)]
pub struct BossEncounter {
    pub kind: BossKind,
    pub phase: BossPhase,
    pub parts: Vec<BossPart>,
    pub timer: u32,
    pub sub_state: u8,
    pub direction: i8,
    pub enrage_condition_met: bool,
}

impl BossEncounter {
    /// Include each independently required life pool, even after one twin dies.
    pub fn bar_snapshot(&self) -> Option<BossBarSnapshot> {
        if self.phase.is_terminal() || self.parts.is_empty() {
            return None;
        }
        let head = match self.kind {
            BossKind::KingSlime => 6,
            BossKind::EyeOfCthulhu => {
                if self.phase == BossPhase::Phase2 {
                    3
                } else {
                    2
                }
            }
            BossKind::EaterOfWorlds => 1,
            BossKind::BrainOfCthulhu => 0,
            BossKind::QueenBee => 9,
            BossKind::Skeletron => 12,
            BossKind::WallOfFlesh => 17,
            BossKind::TheTwins => {
                if self.parts[0].is_alive() {
                    10
                } else {
                    14
                }
            }
            BossKind::TheDestroyer => 16,
            BossKind::SkeletronPrime => 13,
            BossKind::Plantera => {
                if self.phase == BossPhase::Phase2 {
                    8
                } else {
                    7
                }
            }
            BossKind::Golem => 4,
            BossKind::LunaticCultist => 20,
            BossKind::CelestialPillars => 26,
            BossKind::MoonLord => 21,
        };
        let count = match self.kind {
            BossKind::EaterOfWorlds | BossKind::TheTwins | BossKind::BrainOfCthulhu => {
                self.parts.len()
            }
            BossKind::MoonLord => 4.min(self.parts.len()),
            _ => 1,
        };
        Some(BossBarSnapshot::from_parts(
            self.kind.name(),
            head,
            self.enrage_condition_met,
            &self.parts[..count],
        ))
    }

    /// Build the encounter anatomy at `anchor`, scaling life for Expert/Master.
    pub fn spawn(kind: BossKind, anchor: Vec2, expert_scale: f32) -> Self {
        let scale = if expert_scale.is_finite() && expert_scale > 0.0 {
            expert_scale
        } else {
            1.0
        };
        let mut parts = Vec::new();
        let sub_state = 0u8;
        let direction = 1i8;
        match kind {
            BossKind::KingSlime => parts.push(part(
                PART_CORE,
                "King Slime",
                anchor,
                (120.0, 100.0),
                scale_life(2000, scale),
                10,
                40,
            )),
            BossKind::EyeOfCthulhu => parts.push(part(
                PART_CORE,
                "Eye of Cthulhu",
                anchor,
                (100.0, 100.0),
                scale_life(2800, scale),
                12,
                23,
            )),
            BossKind::EaterOfWorlds => {
                parts.push(part(
                    PART_WORM_HEAD,
                    "Eater of Worlds Head",
                    anchor,
                    (42.0, 42.0),
                    scale_life(150, scale),
                    2,
                    22,
                ));
                for i in 0..EOW_BODY_SEGMENTS {
                    let pos = anchor - Vec2::new((i as f32 + 1.0) * 32.0, 0.0);
                    parts.push(part(
                        PART_WORM_BODY,
                        "Eater of Worlds Body",
                        pos,
                        (34.0, 34.0),
                        scale_life(130, scale),
                        6,
                        13,
                    ));
                }
                let tail_pos = anchor - Vec2::new((EOW_BODY_SEGMENTS as f32 + 1.0) * 32.0, 0.0);
                parts.push(part(
                    PART_WORM_TAIL,
                    "Eater of Worlds Tail",
                    tail_pos,
                    (30.0, 30.0),
                    scale_life(110, scale),
                    6,
                    8,
                ));
            }
            BossKind::BrainOfCthulhu => {
                let mut brain = part(
                    PART_CORE,
                    "Brain of Cthulhu",
                    anchor,
                    (120.0, 100.0),
                    scale_life(1000, scale),
                    10,
                    30,
                );
                brain.vulnerable = false;
                parts.push(brain);
                for i in 0..BRAIN_CREEPERS {
                    let col = (i % 5) as f32 - 2.0;
                    let row = (i / 5) as f32 - 1.5;
                    let pos = anchor + Vec2::new(col * 42.0, -120.0 + row * 42.0);
                    parts.push(part(
                        20,
                        "Creeper",
                        pos,
                        (26.0, 26.0),
                        scale_life(100, scale),
                        4,
                        18,
                    ));
                }
            }
            BossKind::QueenBee => parts.push(part(
                PART_CORE,
                "Queen Bee",
                anchor,
                (80.0, 80.0),
                scale_life(3400, scale),
                8,
                30,
            )),
            BossKind::Skeletron => {
                parts.push(part(
                    PART_CORE,
                    "Skeletron Head",
                    anchor,
                    (60.0, 60.0),
                    scale_life(4400, scale),
                    50,
                    32,
                ));
                parts.push(part(
                    1,
                    "Skeletron Left Hand",
                    anchor + Vec2::new(-140.0, 60.0),
                    (44.0, 44.0),
                    scale_life(700, scale),
                    14,
                    20,
                ));
                parts.push(part(
                    2,
                    "Skeletron Right Hand",
                    anchor + Vec2::new(140.0, 60.0),
                    (44.0, 44.0),
                    scale_life(700, scale),
                    14,
                    20,
                ));
            }
            BossKind::WallOfFlesh => {
                parts.push(part(
                    PART_CORE,
                    "Wall of Flesh Mouth",
                    anchor,
                    (140.0, 120.0),
                    scale_life(8000, scale),
                    12,
                    50,
                ));
                parts.push(part(
                    1,
                    "Wall of Flesh Top Eye",
                    anchor + Vec2::new(0.0, -180.0),
                    (40.0, 40.0),
                    scale_life(1000, scale),
                    8,
                    25,
                ));
                parts.push(part(
                    2,
                    "Wall of Flesh Bottom Eye",
                    anchor + Vec2::new(0.0, 180.0),
                    (40.0, 40.0),
                    scale_life(1000, scale),
                    8,
                    25,
                ));
            }
            BossKind::TheTwins => {
                parts.push(part(
                    PART_CORE,
                    "Retinazer",
                    anchor + Vec2::new(-160.0, -100.0),
                    (80.0, 80.0),
                    scale_life(20000, scale),
                    10,
                    40,
                ));
                parts.push(part(
                    1,
                    "Spazmatism",
                    anchor + Vec2::new(160.0, -100.0),
                    (80.0, 80.0),
                    scale_life(20000, scale),
                    12,
                    40,
                ));
            }
            BossKind::TheDestroyer => {
                parts.push(part(
                    PART_WORM_HEAD,
                    "The Destroyer Head",
                    anchor,
                    (46.0, 46.0),
                    scale_life(12000, scale),
                    14,
                    55,
                ));
                for i in 0..DESTROYER_BODY_SEGMENTS {
                    let pos = anchor - Vec2::new((i as f32 + 1.0) * 32.0, 0.0);
                    parts.push(part(
                        PART_WORM_BODY,
                        "The Destroyer Body",
                        pos,
                        (38.0, 38.0),
                        scale_life(6000, scale),
                        18,
                        35,
                    ));
                }
                let tail_pos =
                    anchor - Vec2::new((DESTROYER_BODY_SEGMENTS as f32 + 1.0) * 32.0, 0.0);
                parts.push(part(
                    PART_WORM_TAIL,
                    "The Destroyer Tail",
                    tail_pos,
                    (34.0, 34.0),
                    scale_life(6000, scale),
                    16,
                    30,
                ));
            }
            BossKind::SkeletronPrime => {
                parts.push(part(
                    PART_CORE,
                    "Skeletron Prime Head",
                    anchor,
                    (76.0, 76.0),
                    scale_life(28000, scale),
                    24,
                    50,
                ));
                parts.push(part(
                    1,
                    "Prime Vice",
                    anchor + Vec2::new(-120.0, 40.0),
                    (40.0, 40.0),
                    scale_life(7000, scale),
                    18,
                    45,
                ));
                parts.push(part(
                    2,
                    "Prime Saw",
                    anchor + Vec2::new(120.0, 40.0),
                    (40.0, 40.0),
                    scale_life(7000, scale),
                    18,
                    45,
                ));
                parts.push(part(
                    3,
                    "Prime Cannon",
                    anchor + Vec2::new(-90.0, -120.0),
                    (40.0, 40.0),
                    scale_life(6500, scale),
                    16,
                    40,
                ));
                parts.push(part(
                    4,
                    "Prime Laser",
                    anchor + Vec2::new(90.0, -120.0),
                    (40.0, 40.0),
                    scale_life(6500, scale),
                    16,
                    40,
                ));
            }
            BossKind::Plantera => {
                parts.push(part(
                    PART_CORE,
                    "Plantera's Bulb",
                    anchor,
                    (96.0, 96.0),
                    scale_life(30000, scale),
                    14,
                    50,
                ));
                parts.push(part(
                    1,
                    "Plantera's Hook",
                    anchor + Vec2::new(120.0, 40.0),
                    (40.0, 40.0),
                    scale_life(4000, scale),
                    12,
                    40,
                ));
            }
            BossKind::Golem => {
                let mut body = part(
                    PART_CORE,
                    "Golem Body",
                    anchor,
                    (120.0, 140.0),
                    scale_life(16000, scale),
                    20,
                    60,
                );
                body.vulnerable = false;
                parts.push(body);
                parts.push(part(
                    1,
                    "Golem Head",
                    anchor + Vec2::new(0.0, -140.0),
                    (70.0, 70.0),
                    scale_life(4000, scale),
                    10,
                    40,
                ));
                parts.push(part(
                    2,
                    "Golem Left Fist",
                    anchor + Vec2::new(-120.0, 20.0),
                    (50.0, 50.0),
                    scale_life(3000, scale),
                    12,
                    40,
                ));
                parts.push(part(
                    3,
                    "Golem Right Fist",
                    anchor + Vec2::new(120.0, 20.0),
                    (50.0, 50.0),
                    scale_life(3000, scale),
                    12,
                    40,
                ));
            }
            BossKind::LunaticCultist => {
                parts.push(part(
                    PART_CORE,
                    "Lunatic Cultist",
                    anchor,
                    (80.0, 110.0),
                    scale_life(16000, scale),
                    14,
                    45,
                ));
                let mut clone = part(
                    1,
                    "Cultist Clone",
                    anchor + Vec2::new(80.0, -60.0),
                    (80.0, 110.0),
                    scale_life(1500, scale),
                    8,
                    35,
                );
                clone.active = false;
                parts.push(clone);
            }
            BossKind::CelestialPillars => {
                let mut core = part(
                    PART_CORE,
                    "Celestial Pillar",
                    anchor,
                    (100.0, 140.0),
                    scale_life(10000, scale),
                    20,
                    50,
                );
                core.vulnerable = false;
                parts.push(core);
                let mut shield = part(
                    1,
                    "Pillar Shield",
                    anchor,
                    (160.0, 200.0),
                    PILLAR_SHIELD_CHARGES,
                    0,
                    0,
                );
                shield.life = PILLAR_SHIELD_CHARGES;
                shield.max_life = PILLAR_SHIELD_CHARGES;
                parts.push(shield);
            }
            BossKind::MoonLord => {
                let mut core = part(
                    PART_CORE,
                    "True Core",
                    anchor,
                    (160.0, 180.0),
                    scale_life(45000, scale),
                    50,
                    110,
                );
                core.vulnerable = false;
                parts.push(core);
                parts.push(part(
                    1,
                    "Forehead Eye",
                    anchor + Vec2::new(0.0, -140.0),
                    (60.0, 60.0),
                    scale_life(15000, scale),
                    25,
                    60,
                ));
                parts.push(part(
                    2,
                    "Left Hand Eye",
                    anchor + Vec2::new(-180.0, 60.0),
                    (70.0, 70.0),
                    scale_life(15000, scale),
                    25,
                    60,
                ));
                parts.push(part(
                    3,
                    "Right Hand Eye",
                    anchor + Vec2::new(180.0, 60.0),
                    (70.0, 70.0),
                    scale_life(15000, scale),
                    25,
                    60,
                ));
            }
        }
        let mut encounter = Self {
            kind,
            phase: BossPhase::Phase1,
            parts,
            timer: 0,
            sub_state,
            direction,
            enrage_condition_met: false,
        };
        encounter.refresh(None);
        encounter
    }

    /// Return the index of the first part with `part_id`, if present.
    pub fn find_part(&self, part_id: u16) -> Option<usize> {
        self.parts.iter().position(|p| p.part_id == part_id)
    }

    /// Number of active parts.
    pub fn living_parts(&self) -> usize {
        self.parts.iter().filter(|p| p.active).count()
    }

    /// Register one shield kill against a Celestial Pillar.
    pub fn register_kill(&mut self) {
        if self.phase.is_terminal() {
            return;
        }
        self.add_pillar_kill();
    }

    /// Apply damage to one part, respecting vulnerability and defense.
    ///
    /// Returns the life actually removed. Invulnerable or inactive parts
    /// return 0. A shielded Celestial Pillar core absorbs the hit and records
    /// one kill credit toward dropping its shield.
    pub fn damage_part(&mut self, part_index: usize, amount: i32) -> i32 {
        if self.phase.is_terminal() || amount <= 0 {
            return 0;
        }
        let Some(hit) = self.parts.get(part_index) else {
            return 0;
        };
        if !hit.active {
            return 0;
        }
        if !hit.vulnerable {
            if self.kind == BossKind::CelestialPillars
                && part_index == 0
                && self.parts.len() > 1
                && self.parts[1].active
            {
                self.add_pillar_kill();
            }
            return 0;
        }
        let part_id = hit.part_id;
        let first_hit = hit.life == hit.max_life;
        let position = hit.position;
        let actual = self.parts[part_index].take_hit(amount);
        let died = !self.parts[part_index].active;
        // Append independent minions so existing hit indices remain stable.
        if self.kind == BossKind::TheDestroyer && part_id == PART_WORM_BODY && first_hit {
            self.parts.push(part(
                PART_PROBE,
                "Probe",
                position,
                (30.0, 30.0),
                200,
                20,
                50,
            ));
        }
        if self.kind == BossKind::MoonLord && (1..=3).contains(&part_index) && died {
            let mut eye = part(
                PART_TRUE_EYE,
                "True Eye of Cthulhu",
                position,
                (60.0, 60.0),
                100,
                0,
                60,
            );
            eye.vulnerable = false;
            self.parts.push(eye);
        }
        if died && self.kind == BossKind::CelestialPillars && part_index == 1 {
            self.sub_state = PILLAR_SHIELD_CHARGES as u8;
        } else if self.kind == BossKind::CelestialPillars && part_index == 1 {
            let remaining = self.parts[1].life.clamp(0, PILLAR_SHIELD_CHARGES);
            self.sub_state = (PILLAR_SHIELD_CHARGES - remaining) as u8;
        }
        if died && self.kind == BossKind::EaterOfWorlds && part_id == PART_WORM_BODY {
            self.split_eater(part_index);
        }
        self.refresh(None);
        actual
    }

    /// Advance movement, attacks, phase transitions, and despawn rules.
    pub fn step(
        &mut self,
        target_pos: Vec2,
        target_alive: bool,
        is_day: bool,
        in_native_biome: bool,
    ) -> Vec<BossProjectileSpawn> {
        self.step_with_context(BossStepContext {
            target_pos,
            target_alive,
            is_day,
            in_home_biome: in_native_biome,
            difficulty: DifficultyMode::Classic,
        })
    }

    /// Advance one tick, including difficulty-specific attack patterns.
    pub fn step_with_context(&mut self, ctx: BossStepContext) -> Vec<BossProjectileSpawn> {
        if self.phase.is_terminal() {
            return Vec::new();
        }
        let target_pos = ctx.target_pos;
        if !ctx.target_alive || (ctx.is_day && self.kind == BossKind::EyeOfCthulhu) {
            self.phase = BossPhase::Despawned;
            for part in &mut self.parts {
                part.active = false;
            }
            return Vec::new();
        }
        self.refresh(Some(ctx));
        self.timer = self.timer.wrapping_add(1);
        let mut shots = Vec::new();
        match self.kind {
            BossKind::KingSlime => self.step_king_slime(target_pos),
            BossKind::EyeOfCthulhu => self.step_eye_of_cthulhu(ctx),
            BossKind::EaterOfWorlds => self.step_worm(target_pos, 3.2),
            BossKind::BrainOfCthulhu => self.step_brain(target_pos),
            BossKind::QueenBee => self.step_queen_bee(target_pos, &mut shots),
            BossKind::Skeletron => self.step_skeletron(ctx, &mut shots),
            BossKind::WallOfFlesh => self.step_wall_of_flesh(target_pos, &mut shots),
            BossKind::TheTwins => self.step_twins(target_pos, &mut shots),
            BossKind::TheDestroyer => self.step_destroyer(target_pos, &mut shots),
            BossKind::SkeletronPrime => self.step_skeletron_prime(target_pos, &mut shots),
            BossKind::Plantera => self.step_plantera(target_pos, &mut shots),
            BossKind::Golem => self.step_golem(target_pos, &mut shots),
            BossKind::LunaticCultist => self.step_cultist(target_pos, &mut shots),
            BossKind::CelestialPillars => self.step_pillars(target_pos, &mut shots),
            BossKind::MoonLord => self.step_moon_lord(target_pos, &mut shots),
        }
        shots
    }

    /// Recompute derived defenses, vulnerabilities, phases, and defeat.
    fn refresh(&mut self, context: Option<BossStepContext>) {
        if self.phase.is_terminal() {
            return;
        }
        if self.check_defeat() {
            self.phase = BossPhase::Defeated;
            for part in &mut self.parts {
                part.active = false;
                if part.life < 0 {
                    part.life = 0;
                }
            }
            return;
        }
        if let Some(ctx) = context {
            self.enrage_condition_met = match self.kind {
                BossKind::QueenBee | BossKind::WallOfFlesh | BossKind::Plantera => {
                    !ctx.in_home_biome
                }
                BossKind::Skeletron => ctx.is_day,
                _ => false,
            };
        }
        match self.kind {
            BossKind::KingSlime | BossKind::EyeOfCthulhu | BossKind::QueenBee => {
                let low = self.parts[0].life <= self.parts[0].max_life / 2;
                self.phase = if self.enrage_condition_met {
                    BossPhase::Enraged
                } else if low {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
                if self.kind == BossKind::EyeOfCthulhu {
                    self.parts[0].defense = if low { 0 } else { 12 };
                }
            }
            BossKind::EaterOfWorlds => self.phase = BossPhase::Phase1,
            BossKind::BrainOfCthulhu => {
                let creepers_left = self.parts[1..].iter().any(|p| p.active);
                self.parts[0].vulnerable = !creepers_left;
                self.phase = if creepers_left {
                    BossPhase::Phase1
                } else {
                    BossPhase::Phase2
                };
            }
            BossKind::Skeletron => {
                let hands_left = self.parts[1..].iter().any(|p| p.active);
                self.parts[0].defense = if hands_left { 50 } else { 10 };
                self.parts[0].damage = if self.enrage_condition_met { 9999 } else { 32 };
                self.phase = if self.enrage_condition_met {
                    BossPhase::Enraged
                } else if hands_left {
                    BossPhase::Phase1
                } else {
                    BossPhase::Phase2
                };
            }
            BossKind::WallOfFlesh => {
                let low = self.parts[0].life <= self.parts[0].max_life / 2;
                self.phase = if self.enrage_condition_met {
                    BossPhase::Enraged
                } else if low {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::TheTwins => {
                let hurt0 =
                    self.parts[0].active && self.parts[0].life <= self.parts[0].max_life / 2;
                let hurt1 =
                    self.parts[1].active && self.parts[1].life <= self.parts[1].max_life / 2;
                self.phase = if hurt0 || hurt1 {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::TheDestroyer | BossKind::SkeletronPrime => {
                let low = self.parts[0].life <= self.parts[0].max_life / 2;
                self.phase = if low {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::Plantera => {
                let low = self.parts[0].life <= self.parts[0].max_life / 2;
                self.phase = if self.enrage_condition_met || low {
                    BossPhase::Enraged
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::Golem => {
                let exposed =
                    !self.parts[1].active && !self.parts[2].active && !self.parts[3].active;
                self.parts[0].vulnerable = exposed;
                self.phase = if exposed {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::LunaticCultist => {
                let low = self.parts[0].life <= self.parts[0].max_life / 2;
                self.phase = if low {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::CelestialPillars => {
                let shield_active = self.parts[1].active && self.parts[1].life > 0;
                if !shield_active || self.sub_state >= PILLAR_SHIELD_CHARGES as u8 {
                    if shield_active {
                        self.parts[1].life = 0;
                        self.parts[1].active = false;
                    }
                    self.sub_state = PILLAR_SHIELD_CHARGES as u8;
                    self.parts[0].vulnerable = true;
                    self.phase = BossPhase::Phase2;
                } else {
                    self.parts[0].vulnerable = false;
                    self.phase = BossPhase::Phase1;
                }
            }
            BossKind::MoonLord => {
                let eyes_dead = self.parts[1..=3].iter().all(|p| !p.active);
                self.parts[0].vulnerable = eyes_dead;
                self.phase = if eyes_dead {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
        }
    }

    fn check_defeat(&self) -> bool {
        match self.kind {
            BossKind::EaterOfWorlds => self.parts.iter().all(|p| !p.active),
            BossKind::TheTwins => !self.parts[0].active && !self.parts[1].active,
            _ => !self.parts[0].active,
        }
    }

    fn add_pillar_kill(&mut self) {
        if self.kind != BossKind::CelestialPillars
            || self.parts.len() < 2
            || !self.parts[1].active
            || self.parts[1].life <= 0
            || self.sub_state >= PILLAR_SHIELD_CHARGES as u8
        {
            return;
        }
        self.sub_state = self.sub_state.saturating_add(1);
        let remaining = PILLAR_SHIELD_CHARGES - i32::from(self.sub_state);
        self.parts[1].life = remaining.max(0);
        if self.sub_state >= PILLAR_SHIELD_CHARGES as u8 {
            self.parts[1].life = 0;
            self.parts[1].active = false;
            self.parts[0].vulnerable = true;
            self.phase = BossPhase::Phase2;
        }
    }

    fn split_eater(&mut self, cut_index: usize) {
        let left_alive = self.parts[..cut_index].iter().any(|p| p.active);
        let right_alive = self.parts[cut_index + 1..].iter().any(|p| p.active);
        if !left_alive || !right_alive {
            return;
        }
        let position = self.parts[cut_index].position;
        let scale = if self.parts[0].max_life > 0 {
            self.parts[0].max_life as f32 / 150.0
        } else {
            1.0
        };
        let left_tail = part(
            PART_WORM_TAIL,
            "Eater of Worlds Tail",
            position - Vec2::new(32.0, 0.0),
            (30.0, 30.0),
            scale_life(110, scale),
            6,
            8,
        );
        let right_head = part(
            PART_WORM_HEAD,
            "Eater of Worlds Head",
            position + Vec2::new(32.0, 0.0),
            (42.0, 42.0),
            scale_life(150, scale),
            2,
            22,
        );
        self.parts.insert(cut_index, left_tail);
        self.parts.insert(cut_index + 2, right_head);
    }

    fn step_worm(&mut self, target: Vec2, speed: f32) {
        let mut previous: Option<Vec2> = None;
        for part in &mut self.parts {
            if part.part_id == PART_PROBE {
                break;
            }
            if !part.active {
                previous = None;
                continue;
            }
            let old = part.position;
            if part.part_id == PART_WORM_HEAD {
                approach(part, target, speed);
            } else if let Some(anchor) = previous {
                let spacing = if part.part_id == PART_WORM_TAIL {
                    28.0
                } else {
                    32.0
                };
                follow(part, anchor, speed, spacing);
            } else {
                approach(part, target, speed);
            }
            previous = Some(old);
        }
    }

    fn step_king_slime(&mut self, target: Vec2) {
        let speed = if self.phase == BossPhase::Phase2 {
            5.0
        } else {
            3.5
        };
        approach(&mut self.parts[0], target + Vec2::new(0.0, -80.0), speed);
    }

    fn step_eye_of_cthulhu(&mut self, ctx: BossStepContext) {
        let target = ctx.target_pos;
        if ctx.expert() && self.parts[0].below_percent(35) {
            // Lock the heading at launch so each charge can overshoot.
            let tick = self.sub_state;
            self.sub_state = (tick + 1) % 90;
            let eye = &mut self.parts[0];
            if tick < 60 {
                dash(eye, target, tick % 12 == 0, 18.0);
            } else {
                approach(eye, target + Vec2::new(0.0, -180.0), 6.0);
            }
            return;
        }
        self.sub_state = 0;
        let phase2 = self.parts[0].life <= self.parts[0].max_life / 2;
        let dashing = self.timer % 180 >= 120;
        let part = &mut self.parts[0];
        if dashing {
            approach(part, target, if phase2 { 9.0 } else { 6.0 });
        } else {
            let speed = if phase2 { 4.5 } else { 3.0 };
            approach(part, target + Vec2::new(0.0, -180.0), speed);
        }
    }

    fn step_brain(&mut self, target: Vec2) {
        let phase2 = !self.parts[0].vulnerable;
        if phase2 {
            approach(&mut self.parts[0], target, 6.0);
        } else {
            approach(&mut self.parts[0], target + Vec2::new(0.0, -220.0), 2.0);
        }
        for (i, part) in self.parts.iter_mut().enumerate().skip(1) {
            if !part.active {
                continue;
            }
            let col = ((i - 1) % 5) as f32 - 2.0;
            let row = ((i - 1) / 5) as f32 - 1.5;
            let offset = Vec2::new(col * 32.0, -140.0 + row * 32.0);
            approach(part, target + offset, 2.4);
        }
    }

    fn step_queen_bee(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let rate = if self.enrage_condition_met { 2 } else { 1 };
        let phase2 = self.parts[0].life <= self.parts[0].max_life / 2;
        if self.timer % 90 == 0 {
            self.direction = if self.direction >= 0 { -1 } else { 1 };
        }
        let side = f32::from(self.direction) * 120.0;
        let hover = target + Vec2::new(side, -140.0);
        let speed = if phase2 { 4.5 } else { 3.5 };
        approach(&mut self.parts[0], hover, speed * rate as f32);
        let period = if phase2 { 28 } else { 40 } / rate;
        if self.timer % period == 0 {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            let base = aim_velocity(origin, target, 5.5);
            shots.push(BossProjectileSpawn {
                origin,
                velocity: base,
                damage,
                proj_id: projectile(PROJ_STINGER),
            });
            if phase2 {
                let perp = Vec2::new(-base.y, base.x) * 0.25;
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base + perp,
                    damage,
                    proj_id: projectile(PROJ_STINGER),
                });
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base - perp,
                    damage,
                    proj_id: projectile(PROJ_STINGER),
                });
            }
        }
    }

    fn step_skeletron(&mut self, ctx: BossStepContext, shots: &mut Vec<BossProjectileSpawn>) {
        let target = ctx.target_pos;
        if ctx.is_day {
            approach(&mut self.parts[0], target, 32.0);
            return;
        }
        let phase2 = !self.parts[1].active && !self.parts[2].active;
        let speed = if phase2 { 4.5 } else { 3.0 };
        approach(&mut self.parts[0], target + Vec2::new(0.0, -120.0), speed);
        if self.parts[1].active {
            approach(&mut self.parts[1], target + Vec2::new(-140.0, -20.0), 4.0);
        }
        if self.parts[2].active {
            approach(&mut self.parts[2], target + Vec2::new(140.0, -20.0), 4.0);
        }
        let (period, speed, id) = if ctx.expert() {
            if self.parts[1].active && self.parts[2].active {
                return;
            }
            (if phase2 { 15 } else { 30 }, 7.0, PROJ_DARK_SKULL)
        } else {
            (if phase2 { 35 } else { 60 }, 5.0, PROJ_SKULL)
        };
        if self.timer % period == 0 {
            let head = &self.parts[0];
            shots.push(fire(
                head.position,
                target,
                speed,
                head.damage,
                projectile(id),
            ));
        }
    }

    fn step_wall_of_flesh(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        const SWEEP_PERIOD: u32 = 120;
        if self.timer % SWEEP_PERIOD == 0 {
            self.direction = if self.direction >= 0 { -1 } else { 1 };
        }
        let speed = if self.phase == BossPhase::Enraged {
            5.0
        } else {
            3.2
        };
        let vx = f32::from(self.direction) * speed;
        for part in &mut self.parts {
            if part.active {
                part.velocity = Vec2::new(vx, 0.0);
                part.position.x += vx;
            }
        }
        if self.timer % 75 == 0 {
            for part in &self.parts[1..] {
                if part.active {
                    shots.push(fire(
                        part.position,
                        target,
                        5.0,
                        part.damage,
                        projectile(PROJ_WOF_LEECH),
                    ));
                }
            }
        }
    }

    fn step_twins(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        if self.parts[0].active {
            let phase2 = self.parts[0].life <= self.parts[0].max_life / 2;
            let hover = target + Vec2::new(-140.0, -160.0);
            approach(&mut self.parts[0], hover, if phase2 { 4.5 } else { 3.0 });
            let period = if phase2 { 30 } else { 50 };
            if self.timer % period == 0 {
                let origin = self.parts[0].position;
                let damage = self.parts[0].damage;
                let speed = if phase2 { 7.0 } else { 5.5 };
                let base = aim_velocity(origin, target, speed);
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base,
                    damage,
                    proj_id: projectile(PROJ_EYE_LASER),
                });
                if phase2 {
                    let perp = Vec2::new(-base.y, base.x) * 0.2;
                    shots.push(BossProjectileSpawn {
                        origin,
                        velocity: base - perp,
                        damage,
                        proj_id: projectile(PROJ_EYE_LASER),
                    });
                }
            }
        }
        if self.parts[1].active {
            let phase2 = self.parts[1].life <= self.parts[1].max_life / 2;
            if phase2 {
                let cycle = self.timer % 120;
                if cycle >= 60 {
                    approach(&mut self.parts[1], target, 8.0);
                } else {
                    approach(&mut self.parts[1], target + Vec2::new(120.0, 80.0), 4.0);
                }
            } else {
                approach(&mut self.parts[1], target + Vec2::new(120.0, 80.0), 3.2);
            }
            let period = if phase2 { 35 } else { 55 };
            if self.timer % period == 0 {
                let origin = self.parts[1].position;
                let damage = self.parts[1].damage;
                let base = aim_velocity(origin, target, 5.0);
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base,
                    damage,
                    proj_id: projectile(PROJ_CURSED_FLAME),
                });
                if phase2 {
                    let perp = Vec2::new(-base.y, base.x) * 0.25;
                    shots.push(BossProjectileSpawn {
                        origin,
                        velocity: base + perp,
                        damage,
                        proj_id: projectile(PROJ_CURSED_FLAME),
                    });
                    shots.push(BossProjectileSpawn {
                        origin,
                        velocity: base - perp,
                        damage,
                        proj_id: projectile(PROJ_CURSED_FLAME),
                    });
                }
            }
        }
    }

    fn step_destroyer(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let speed = if self.parts[0].life <= self.parts[0].max_life / 2 {
            5.0
        } else {
            4.0
        };
        self.step_worm(target, speed);
        for (i, probe) in self.parts[DESTROYER_BODY_SEGMENTS + 2..]
            .iter_mut()
            .enumerate()
        {
            if !probe.active {
                continue;
            }
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            approach(
                probe,
                target + Vec2::new(side * 120.0, -80.0 - 32.0 * (i / 2) as f32),
                5.0,
            );
            if self.timer % 60 == 0 {
                shots.push(fire(
                    probe.position,
                    target,
                    7.0,
                    probe.damage,
                    projectile(PROJ_EYE_LASER),
                ));
            }
        }
        if self.timer % 90 == 0 {
            let body_count = self
                .parts
                .iter()
                .filter(|p| p.active && p.part_id == PART_WORM_BODY)
                .count();
            if body_count > 0 {
                let pick = (self.sub_state as usize) % body_count;
                self.sub_state = self.sub_state.wrapping_add(1);
                if let Some((index, _)) = self
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.active && p.part_id == PART_WORM_BODY)
                    .nth(pick)
                {
                    let origin = self.parts[index].position;
                    let damage = self.parts[index].damage;
                    shots.push(fire(origin, target, 4.5, damage, projectile(PROJ_PROBE)));
                }
            }
        }
    }

    fn step_skeletron_prime(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let phase2 = self.parts[0].life <= self.parts[0].max_life / 2;
        let head_speed = if phase2 { 4.5 } else { 3.2 };
        approach(
            &mut self.parts[0],
            target + Vec2::new(0.0, -140.0),
            head_speed,
        );
        let limbs = [
            (1, Vec2::new(-110.0, 20.0), 4.5),
            (2, Vec2::new(110.0, 20.0), 4.5),
            (3, Vec2::new(-90.0, -180.0), 3.0),
            (4, Vec2::new(90.0, -180.0), 3.0),
        ];
        for (index, offset, speed) in limbs {
            if self.parts[index].active {
                approach(&mut self.parts[index], target + offset, speed);
            }
        }
        if self.parts[3].active && self.timer % 80 == 0 {
            let origin = self.parts[3].position;
            let damage = self.parts[3].damage;
            shots.push(fire(origin, target, 4.0, damage, projectile(PROJ_BOMB)));
        }
        if self.parts[4].active && self.timer % 55 == 0 {
            let origin = self.parts[4].position;
            let damage = self.parts[4].damage;
            shots.push(fire(
                origin,
                target,
                7.0,
                damage,
                projectile(PROJ_PRIME_LASER),
            ));
        }
    }

    fn step_plantera(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let rate = if self.enrage_condition_met { 2 } else { 1 };
        let low = self.parts[0].life <= self.parts[0].max_life / 2;
        let speed = if low { 5.0 } else { 3.2 };
        approach(
            &mut self.parts[0],
            target + Vec2::new(0.0, -100.0),
            speed * rate as f32,
        );
        if self.parts[1].active {
            approach(
                &mut self.parts[1],
                target + Vec2::new(130.0, 40.0),
                if low { 6.0 } else { 4.0 } * rate as f32,
            );
        }
        let period = if low { 30 } else { 50 } / rate;
        if self.timer % period == 0 {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            let base = aim_velocity(origin, target, 5.5);
            shots.push(BossProjectileSpawn {
                origin,
                velocity: base,
                damage,
                proj_id: projectile(PROJ_PLANTERA_SEED),
            });
            if low {
                let perp = Vec2::new(-base.y, base.x) * 0.25;
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base + perp,
                    damage,
                    proj_id: projectile(PROJ_PLANTERA_SEED),
                });
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base - perp,
                    damage,
                    proj_id: projectile(PROJ_PLANTERA_SEED),
                });
            }
        }
    }

    fn step_golem(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let exposed = self.parts[0].vulnerable;
        let body_speed = if exposed { 3.2 } else { 2.0 };
        approach(
            &mut self.parts[0],
            target + Vec2::new(0.0, 40.0),
            body_speed,
        );
        if self.parts[1].active {
            approach(&mut self.parts[1], target + Vec2::new(0.0, -160.0), 3.0);
            if self.timer % 70 == 0 {
                let origin = self.parts[1].position;
                let damage = self.parts[1].damage;
                shots.push(fire(
                    origin,
                    target,
                    6.0,
                    damage,
                    projectile(PROJ_GOLEM_LASER),
                ));
            }
        }
        if self.parts[2].active {
            approach(&mut self.parts[2], target + Vec2::new(-100.0, 20.0), 4.5);
        }
        if self.parts[3].active {
            approach(&mut self.parts[3], target + Vec2::new(100.0, 20.0), 4.5);
        }
        if exposed && self.timer % 60 == 0 {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            shots.push(fire(
                origin,
                target,
                6.5,
                damage,
                projectile(PROJ_GOLEM_LASER),
            ));
        }
    }

    fn step_cultist(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let phase2 = self.parts[0].life <= self.parts[0].max_life / 2;
        let cycle_len = if phase2 {
            CULTIST_CYCLE_TICKS / 2
        } else {
            CULTIST_CYCLE_TICKS
        };
        let stage = ((self.timer / cycle_len) % 4) as u8;
        let entered = stage != self.sub_state && self.timer >= cycle_len;
        self.sub_state = stage;
        approach(&mut self.parts[0], target + Vec2::new(0.0, -160.0), 3.8);
        if stage == 3 {
            if entered && !self.parts[1].active {
                self.parts[1].life = self.parts[1].max_life;
                self.parts[1].active = true;
                self.parts[1].position = self.parts[0].position + Vec2::new(80.0, -40.0);
            }
            if self.parts[1].active {
                approach(&mut self.parts[1], target + Vec2::new(-80.0, -200.0), 3.8);
            }
        } else if self.parts[1].active {
            self.parts[1].active = false;
        }
        if entered {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            match stage {
                1 => {
                    let base = aim_velocity(origin, target, 5.5);
                    let perp = Vec2::new(-base.y, base.x) * 0.3;
                    shots.push(BossProjectileSpawn {
                        origin,
                        velocity: base + perp,
                        damage,
                        proj_id: projectile(PROJ_CULTIST_FIREBALL),
                    });
                    shots.push(BossProjectileSpawn {
                        origin,
                        velocity: base - perp,
                        damage,
                        proj_id: projectile(PROJ_CULTIST_FIREBALL),
                    });
                }
                2 => shots.push(fire(
                    origin,
                    target,
                    9.0,
                    damage,
                    projectile(PROJ_CULTIST_LIGHTNING),
                )),
                _ => {}
            }
        }
    }

    fn step_pillars(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        self.parts[0].velocity = Vec2::ZERO;
        let shielded = !self.parts[0].vulnerable;
        let period = if shielded { 80 } else { 50 };
        if self.timer % period == 0 {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            let base = aim_velocity(origin, target, 5.5);
            shots.push(BossProjectileSpawn {
                origin,
                velocity: base,
                damage,
                proj_id: projectile(PROJ_PILLAR_LASER),
            });
            if !shielded {
                let perp = Vec2::new(-base.y, base.x) * f32::from(self.direction) * 0.2;
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base + perp,
                    damage,
                    proj_id: projectile(PROJ_PILLAR_LASER),
                });
                shots.push(BossProjectileSpawn {
                    origin,
                    velocity: base - perp,
                    damage,
                    proj_id: projectile(PROJ_PILLAR_LASER),
                });
            }
        }
    }

    fn step_moon_lord(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        approach(&mut self.parts[0], target + Vec2::new(0.0, -140.0), 1.8);
        let eyes = [
            (1, Vec2::new(0.0, -140.0)),
            (2, Vec2::new(-180.0, 60.0)),
            (3, Vec2::new(180.0, 60.0)),
        ];
        for (index, offset) in eyes {
            if self.parts[index].active {
                let anchor = self.parts[0].position;
                approach(&mut self.parts[index], anchor + offset, 4.0);
            }
        }
        let forehead = &self.parts[1];
        let tick = self.timer % 360;
        if forehead.active && (120..=210).contains(&tick) {
            let aim = aim_velocity(forehead.position, target, 1.0);
            let sweep = (tick as f32 - 165.0) / 45.0;
            let direction = aim + Vec2::new(-aim.y, aim.x) * sweep;
            shots.push(fire(
                forehead.position,
                forehead.position + direction,
                9.0,
                forehead.damage * 2,
                projectile(PROJ_PHANTASMAL_DEATHRAY),
            ));
        }
        for (i, eye) in self.parts[4..].iter_mut().enumerate() {
            let side = (i as f32 - 1.0) * 180.0 * self.direction as f32;
            approach(eye, target + Vec2::new(side, -200.0), 6.0);
        }
        if self.timer % 180 == 0 {
            self.direction = -self.direction;
        }
        for eye in &self.parts[1..] {
            let period = if eye.part_id == PART_TRUE_EYE { 45 } else { 60 };
            if eye.active && self.timer % period == 0 {
                shots.push(fire(
                    eye.position,
                    target,
                    5.0,
                    eye.damage,
                    projectile(PROJ_PHANTASMAL_EYE),
                ));
            }
        }
    }
}

/// Optional encounters have their own registry to keep progression matches exhaustive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExtraBossKind {
    QueenSlime,
    EmpressOfLight,
    DukeFishron,
    Deerclops,
}

impl ExtraBossKind {
    pub const fn summon_item_id(self) -> u16 {
        match self {
            Self::QueenSlime => 4988,     // Gelatin Crystal
            Self::EmpressOfLight => 4961, // Prismatic Lacewing
            Self::DukeFishron => crate::fishing::TRUFFLE_WORM.get(),
            Self::Deerclops => 5120, // Deer Thing
        }
    }

    pub fn from_summon_item(item: ItemId) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.summon_item_id() == item.get())
    }

    pub const fn npc_id(self) -> NpcId {
        match self {
            Self::QueenSlime => crate::loot::NPC_QUEEN_SLIME,
            Self::EmpressOfLight => crate::loot::NPC_EMPRESS_OF_LIGHT,
            Self::DukeFishron => crate::loot::NPC_DUKE_FISHRON,
            Self::Deerclops => crate::loot::NPC_DEERCLOPS,
        }
    }

    pub const ALL: [Self; 4] = [
        Self::QueenSlime,
        Self::EmpressOfLight,
        Self::DukeFishron,
        Self::Deerclops,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::QueenSlime => "Queen Slime",
            Self::EmpressOfLight => "Empress of Light",
            Self::DukeFishron => "Duke Fishron",
            Self::Deerclops => "Deerclops",
        }
    }
}

/// Enrage is independent of the health phase, including during Fishron's fog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtraBossPhase {
    Phase1,
    Phase2,
    Phase3,
    Defeated,
    Despawned,
}

impl ExtraBossPhase {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Defeated | Self::Despawned)
    }
}

const CRYSTAL_SLIME: u16 = 658;
const BOUNCY_SLIME: u16 = 659;
const HEAVENLY_SLIME: u16 = 660;
const DETONATING_BUBBLE: u16 = 371;

/// Part zero is the boss. Later slots hold independently targetable minions.
/// Grounded attacks use the spawn height as the floor in this world-free model.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraBossEncounter {
    pub kind: ExtraBossKind,
    pub phase: ExtraBossPhase,
    pub parts: Vec<BossPart>,
    pub timer: u32,
    pub enrage_condition_met: bool,
    pub invisible: bool,
    /// Cleared permanently on the first point of nighttime Empress damage.
    pub daytime_only_fight: bool,
    phase_tick: u32,
    ground_y: f32,
    direction: f32,
    last_context: BossStepContext,
}

impl ExtraBossEncounter {
    pub fn bar_snapshot(&self) -> Option<BossBarSnapshot> {
        if self.phase.is_terminal() || self.parts.is_empty() {
            return None;
        }
        let head = match self.kind {
            ExtraBossKind::QueenSlime => {
                if self.winged() {
                    36
                } else {
                    35
                }
            }
            ExtraBossKind::EmpressOfLight => 34,
            ExtraBossKind::DukeFishron => {
                if self.phase == ExtraBossPhase::Phase1 {
                    18
                } else {
                    19
                }
            }
            ExtraBossKind::Deerclops => 39,
        };
        Some(BossBarSnapshot::from_parts(
            self.kind.name(),
            head,
            self.enrage_condition_met,
            &self.parts[..1],
        ))
    }

    pub fn spawn(kind: ExtraBossKind, anchor: Vec2, expert_scale: f32) -> Self {
        let (size, life, defense, damage) = match kind {
            ExtraBossKind::QueenSlime => ((114.0, 100.0), 18000, 26, 60),
            ExtraBossKind::EmpressOfLight => ((100.0, 100.0), 70000, 50, 80),
            ExtraBossKind::DukeFishron => ((150.0, 100.0), 60000, 50, 100),
            ExtraBossKind::Deerclops => ((60.0, 154.0), 7000, 10, 20),
        };
        let scale = if expert_scale.is_finite() && expert_scale > 0.0 {
            expert_scale
        } else {
            1.0
        };
        let body = part(
            PART_CORE,
            kind.name(),
            anchor,
            size,
            scale_life(life, scale),
            defense,
            damage,
        );
        Self {
            kind,
            phase: ExtraBossPhase::Phase1,
            parts: alloc::vec![body],
            timer: 0,
            enrage_condition_met: false,
            invisible: false,
            daytime_only_fight: kind == ExtraBossKind::EmpressOfLight,
            phase_tick: 0,
            ground_y: anchor.y,
            direction: 1.0,
            last_context: BossStepContext {
                target_pos: anchor,
                target_alive: true,
                is_day: false,
                in_home_biome: true,
                difficulty: DifficultyMode::Classic,
            },
        }
    }

    pub fn winged(&self) -> bool {
        self.kind == ExtraBossKind::QueenSlime && self.phase == ExtraBossPhase::Phase2
    }

    pub fn dark_fog(&self) -> bool {
        self.kind == ExtraBossKind::DukeFishron && self.phase == ExtraBossPhase::Phase3
    }

    pub fn drops_terraprisma(&self) -> bool {
        self.kind == ExtraBossKind::EmpressOfLight
            && self.phase == ExtraBossPhase::Defeated
            && self.daytime_only_fight
    }

    /// Use the most recently sampled tick (night before the first tick).
    pub fn damage_part(&mut self, index: usize, amount: i32) -> i32 {
        if self.phase.is_terminal() || index >= self.parts.len() || amount <= 0 {
            return 0;
        }
        let dealt = self.parts[index].take_hit(amount);
        if index == 0 && dealt > 0 {
            if self.kind == ExtraBossKind::EmpressOfLight && !self.last_context.is_day {
                self.daytime_only_fight = false;
            }
            if !self.parts[0].active {
                self.finish(ExtraBossPhase::Defeated);
            } else if self.kind != ExtraBossKind::Deerclops {
                self.update_context(self.last_context);
            }
        }
        dealt
    }

    /// Supply hit-time conditions explicitly, including hits before the first tick.
    pub fn damage_part_with_context(
        &mut self,
        index: usize,
        amount: i32,
        ctx: BossStepContext,
    ) -> i32 {
        if !self.phase.is_terminal() && index < self.parts.len() && amount > 0 {
            self.update_context(ctx);
        }
        self.damage_part(index, amount)
    }

    fn finish(&mut self, phase: ExtraBossPhase) {
        self.phase = phase;
        self.invisible = false;
        for p in &mut self.parts {
            p.active = false;
        }
    }

    fn update_context(&mut self, ctx: BossStepContext) {
        self.last_context = ctx;
        let body = &mut self.parts[0];
        let phase =
            if self.kind == ExtraBossKind::DukeFishron && ctx.expert() && body.below_percent(15) {
                ExtraBossPhase::Phase3
            } else if self.kind != ExtraBossKind::Deerclops && body.below_percent(50) {
                ExtraBossPhase::Phase2
            } else {
                ExtraBossPhase::Phase1
            };
        if self.phase != phase {
            self.phase = phase;
            self.phase_tick = 0;
            self.invisible = false;
            body.velocity = Vec2::ZERO;
        }
        match self.kind {
            ExtraBossKind::EmpressOfLight => {
                self.enrage_condition_met = ctx.is_day;
                body.damage = if ctx.is_day { 9999 } else { 80 };
            }
            ExtraBossKind::DukeFishron => {
                self.enrage_condition_met = !ctx.in_home_biome;
                let factor = if ctx.in_home_biome { 1 } else { 2 };
                body.damage = if phase == ExtraBossPhase::Phase1 {
                    100
                } else {
                    150
                } * factor;
                body.defense = if phase == ExtraBossPhase::Phase1 {
                    50
                } else {
                    40
                } * factor;
            }
            ExtraBossKind::Deerclops => {
                const RANGE: f32 = 30.0 * TILE_SIZE_F32;
                body.vulnerable = ctx.target_alive
                    && (ctx.target_pos - body.position).length_squared() <= RANGE * RANGE;
            }
            ExtraBossKind::QueenSlime => {}
        }
    }

    pub fn step_with_context(&mut self, ctx: BossStepContext) -> Vec<BossProjectileSpawn> {
        let mut shots = Vec::new();
        if self.phase.is_terminal() {
            return shots;
        }
        self.update_context(ctx);
        if !ctx.target_alive {
            if self.kind == ExtraBossKind::Deerclops {
                self.parts[0].velocity = Vec2::ZERO;
            } else {
                self.finish(ExtraBossPhase::Despawned);
            }
            return shots;
        }
        self.timer = self.timer.wrapping_add(1);
        // Advance the attack clock twice at dawn without skipping an event
        // or restarting the sequence when the lighting changes.
        let rate = if self.kind == ExtraBossKind::EmpressOfLight && ctx.is_day {
            2
        } else {
            1
        };
        for _ in 0..rate {
            match self.kind {
                ExtraBossKind::QueenSlime => self.step_queen_slime(ctx.target_pos, &mut shots),
                ExtraBossKind::EmpressOfLight => self.step_empress(ctx.target_pos, &mut shots),
                ExtraBossKind::DukeFishron => self.step_fishron(ctx.target_pos, &mut shots),
                ExtraBossKind::Deerclops => self.step_deerclops(ctx.target_pos, &mut shots),
            }
            self.phase_tick = self.phase_tick.wrapping_add(1);
        }
        shots
    }

    fn step_queen_slime(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let tick = self.phase_tick;
        let winged = self.winged();
        let queen = &mut self.parts[0];
        if winged {
            let side = if tick % 180 < 90 { -160.0 } else { 160.0 };
            approach(queen, target + Vec2::new(side, -200.0), 8.0);
            if tick % 40 == 0 {
                let aim = aim_velocity(queen.position, target, 7.0);
                for i in -2..=2 {
                    let velocity = aim + Vec2::new(-aim.y, aim.x) * (i as f32 * 0.35);
                    shots.push(BossProjectileSpawn {
                        origin: queen.position,
                        velocity,
                        damage: queen.damage,
                        proj_id: projectile(PROJ_QUEEN_GEL),
                    });
                }
            }
        } else {
            let jump = tick % 60;
            let slam = tick / 60 % 3 == 2;
            if jump == 0 {
                queen.velocity = Vec2::new(
                    ((target.x - queen.position.x) / 40.0).clamp(-7.0, 7.0),
                    if slam { -15.0 } else { -10.0 },
                );
            }
            if slam && jump == 30 {
                queen.velocity = Vec2::new(0.0, 24.0);
            }
            let landed = bounce(queen, self.ground_y);
            if landed && slam {
                for side in [-1.0, 1.0] {
                    shots.push(BossProjectileSpawn {
                        origin: queen.position,
                        velocity: Vec2::new(side * 8.0, 0.0),
                        damage: queen.damage,
                        proj_id: projectile(PROJ_REGAL_GEL),
                    });
                }
            }
            if landed {
                let (id, name) = match tick / 60 % 3 {
                    0 => (CRYSTAL_SLIME, "Crystal Slime"),
                    1 => (HEAVENLY_SLIME, "Heavenly Slime"),
                    _ => (BOUNCY_SLIME, "Bouncy Slime"),
                };
                if !self.parts[1..].iter().any(|p| p.part_id == id && p.active) {
                    let (size, life, defense, damage) = if id == HEAVENLY_SLIME {
                        ((40.0, 30.0), 120, 30, 50)
                    } else {
                        ((24.0, 18.0), 150, 35, 40)
                    };
                    let slime = part(
                        id,
                        name,
                        self.parts[0].position,
                        size,
                        life,
                        defense,
                        damage,
                    );
                    if let Some(slot) = self.parts.iter_mut().find(|p| p.part_id == id) {
                        *slot = slime;
                    } else {
                        self.parts.push(slime);
                    }
                }
            }
        }
        for slime in &mut self.parts[1..] {
            if !slime.active {
                continue;
            }
            if slime.part_id == HEAVENLY_SLIME {
                approach(slime, target, 4.0);
            } else {
                if slime.position.y == self.ground_y && self.timer % 45 == 0 {
                    slime.velocity = Vec2::new(
                        ((target.x - slime.position.x) / 30.0).clamp(-5.0, 5.0),
                        -7.0,
                    );
                }
                bounce(slime, self.ground_y);
                if self.timer % 75 == 0 {
                    let id = if slime.part_id == CRYSTAL_SLIME {
                        PROJ_CRYSTAL_SPIKE
                    } else {
                        PROJ_BOUNCY_BALL
                    };
                    shots.push(fire(
                        slime.position,
                        target,
                        6.0,
                        slime.damage,
                        projectile(id),
                    ));
                }
            }
        }
    }
}

fn bounce(body: &mut BossPart, floor: f32) -> bool {
    if body.position.y >= floor && body.velocity.y == 0.0 {
        return false;
    }
    body.position = body.position + body.velocity;
    body.velocity.y += 0.5;
    if body.position.y < floor {
        return false;
    }
    body.position.y = floor;
    body.velocity = Vec2::ZERO;
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EmpressAttack {
    Bolts,
    Dash,
    SunDance,
    Rainbow,
    Lances,
    LanceWalls,
    SpiralBolts,
}

impl EmpressAttack {
    fn at(phase: ExtraBossPhase, tick: u32) -> (Self, u32, usize) {
        use EmpressAttack::*;
        const FIRST: [EmpressAttack; 10] = [
            Bolts, Dash, SunDance, Dash, Rainbow, Bolts, Dash, Lances, Dash, Rainbow,
        ];
        const SECOND: [EmpressAttack; 10] = [
            LanceWalls,
            Bolts,
            Dash,
            Rainbow,
            SpiralBolts,
            SunDance,
            Lances,
            Dash,
            Bolts,
            Dash,
        ];
        let sequence = if phase == ExtraBossPhase::Phase1 {
            FIRST
        } else {
            SECOND
        };
        let slot = (tick / 90) as usize % sequence.len();
        (sequence[slot], tick % 90, slot)
    }
}

/// Directions in 120ths of a turn. Interpolate between 30-degree spokes
/// and normalize to keep projectile speeds constant without libm.
fn radial(step: u32) -> Vec2 {
    const C: f32 = 0.866_025_4;
    const SPOKES: [Vec2; 4] = [
        Vec2::new(1.0, 0.0),
        Vec2::new(C, 0.5),
        Vec2::new(0.5, C),
        Vec2::new(0.0, 1.0),
    ];
    let i = (step % 30 / 10) as usize;
    let v = SPOKES[i] + (SPOKES[i + 1] - SPOKES[i]) * ((step % 10) as f32 * 0.1);
    let v = aim_velocity(Vec2::ZERO, v, 1.0);
    match step / 30 % 4 {
        0 => v,
        1 => Vec2::new(-v.y, v.x),
        2 => v * -1.0,
        _ => Vec2::new(v.y, -v.x),
    }
}

impl ExtraBossEncounter {
    fn step_empress(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        use EmpressAttack::*;
        let (attack, tick, slot) = EmpressAttack::at(self.phase, self.phase_tick);
        let body = &mut self.parts[0];
        let side = if slot % 4 < 2 { -1.0 } else { 1.0 };
        if attack == Dash {
            if tick < 30 {
                approach(body, target + Vec2::new(side * 320.0, 0.0), 18.0);
            } else if tick < 60 {
                dash(body, target, tick == 30, 24.0);
            } else {
                approach(body, target + Vec2::new(-side * 240.0, -240.0), 12.0);
            }
            return;
        }
        if attack != SunDance || tick < 15 {
            approach(body, target + Vec2::new(side * 160.0, -260.0), 9.0);
        } else {
            body.velocity = Vec2::ZERO;
        }
        let mut emit = |origin, velocity, id| {
            shots.push(BossProjectileSpawn {
                origin,
                velocity,
                damage: body.damage,
                proj_id: projectile(id),
            });
        };
        match attack {
            Bolts | SpiralBolts if tick < 60 && tick % 5 == 0 => {
                let angle = if attack == SpiralBolts {
                    tick * 3
                } else {
                    tick * 2
                };
                emit(body.position, radial(angle) * 8.0, PROJ_PRISMATIC_BOLT);
            }
            SunDance if (15..75).contains(&tick) => {
                for i in 0..6 {
                    emit(body.position, radial(tick + i * 20), PROJ_SUN_DANCE);
                }
            }
            Rainbow if tick < 48 && tick % 4 == 0 => {
                for i in 0..12 {
                    emit(
                        body.position,
                        radial(i * 10 + tick / 4) * (3.0 + tick as f32 * 0.1),
                        PROJ_EVERLASTING_RAINBOW,
                    );
                }
            }
            Lances if tick < 72 && tick % 6 == 0 => {
                let axis = radial(tick * 5 / 3);
                emit(target - axis * 360.0, axis * 14.0, PROJ_ETHEREAL_LANCE);
            }
            LanceWalls if tick % 20 == 0 => {
                let axis = radial(tick * 3 / 4);
                let spacing = Vec2::new(-axis.y, axis.x) * 64.0;
                for lane in -4..=4 {
                    emit(
                        target - axis * 400.0 + spacing * lane as f32,
                        axis * 14.0,
                        PROJ_ETHEREAL_LANCE,
                    );
                }
            }
            _ => {}
        }
    }

    fn step_fishron(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let tick = self.phase_tick;
        let speed = if self.enrage_condition_met { 2.0 } else { 1.0 };
        let second = self.phase == ExtraBossPhase::Phase2;
        let (count, period, dash_speed) = if second { (3, 32, 24.0) } else { (5, 44, 16.0) };
        let block = count * period + 60;
        // Expire the previous volley together, keeping hit indices stable.
        if tick % (2 * block) == 0 {
            self.parts.truncate(1);
        }
        let body = &mut self.parts[0];
        if self.phase == ExtraBossPhase::Phase3 {
            // Each group starts with a hidden teleport and a 20-tick pause.
            // A charge occupies 20 ticks, including its recovery.
            let group_tick = match tick % 180 {
                t @ 0..40 => t,
                t @ 40..100 => t - 40,
                t => t - 100,
            };
            if group_tick == 0 {
                self.direction = -self.direction;
                body.position = target + Vec2::new(self.direction * 240.0, -120.0);
            }
            self.invisible = group_tick < 20 || group_tick % 20 >= 15;
            if self.invisible {
                body.velocity = Vec2::ZERO;
            } else {
                dash(body, target, group_tick % 20 == 0, 32.0 * speed);
            }
        } else {
            let local = tick % block;
            let bubbles = tick / block % 2 == 0;
            if local < count * period {
                let windup = period - 20;
                let charge = local % period;
                if charge < windup {
                    let side = if local / period % 2 == 0 { -1.0 } else { 1.0 };
                    approach(body, target + Vec2::new(side * 240.0, -120.0), 10.0 * speed);
                } else {
                    dash(body, target, charge == windup, dash_speed * speed);
                }
            } else {
                let special = local - count * period;
                let hover = if second && bubbles {
                    radial(special * 2) * 200.0
                } else {
                    Vec2::new(0.0, -260.0)
                };
                approach(body, target + hover, 12.0 * speed);
                if bubbles && special % 6 == 0 {
                    let mut bubble = part(
                        DETONATING_BUBBLE,
                        "Detonating Bubble",
                        body.position,
                        (36.0, 36.0),
                        1,
                        0,
                        body.damage,
                    );
                    bubble.velocity = radial(special * 2) * 4.0;
                    self.parts.push(bubble);
                } else if !bubbles && special == 0 {
                    if second {
                        shots.push(fire(
                            body.position,
                            target,
                            8.0,
                            body.damage,
                            projectile(PROJ_CTHULHUNADO),
                        ));
                    } else {
                        for side in [-1.0, 1.0] {
                            shots.push(BossProjectileSpawn {
                                origin: body.position,
                                velocity: Vec2::new(side * 5.0, 3.0),
                                damage: body.damage,
                                proj_id: projectile(PROJ_SHARKNADO),
                            });
                        }
                    }
                }
            }
        }
        for bubble in &mut self.parts[1..] {
            if !bubble.active {
                continue;
            }
            if !bubble.vulnerable {
                bubble.active = false;
                continue;
            }
            bubble.velocity = bubble.velocity * 0.9 + aim_velocity(bubble.position, target, 0.7);
            bubble.position = bubble.position + bubble.velocity;
            if (target - bubble.position).length_squared() < 18.0 * 18.0 {
                // Expose the expanded contact hitbox for one tick at detonation.
                bubble.vulnerable = false;
                bubble.width = 72.0;
                bubble.height = 72.0;
                bubble.velocity = Vec2::ZERO;
            }
        }
    }

    fn step_deerclops(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let tick = self.phase_tick % 180;
        let body = &mut self.parts[0];
        if !(60..108).contains(&tick) {
            let dx = target.x - body.position.x;
            body.velocity = Vec2::new(dx.clamp(-2.0, 2.0), 0.0);
            body.position.x += body.velocity.x;
        } else {
            body.velocity = Vec2::ZERO;
            // The stomp locks the wave direction even if the player crosses over.
            if tick == 60 {
                self.direction = if target.x < body.position.x {
                    -1.0
                } else {
                    1.0
                };
            }
            if tick % 3 == 0 {
                let spike = (tick - 60) / 3;
                let x = self.direction * spike as f32 * 2.0 * TILE_SIZE_F32;
                shots.push(BossProjectileSpawn {
                    origin: body.position + Vec2::new(x, 0.0),
                    velocity: Vec2::new(0.0, -5.0 - spike as f32 * 0.3),
                    damage: body.damage * 2,
                    proj_id: projectile(PROJ_ICE_SPIKE),
                });
            }
        }
        if tick == 135 {
            for x in [-160.0, 0.0, 160.0] {
                let origin = target + Vec2::new(x, -180.0);
                shots.push(fire(
                    origin,
                    target,
                    7.0,
                    body.damage * 2,
                    projectile(PROJ_SHADOW_HAND),
                ));
            }
        }
    }
}

fn dash(body: &mut BossPart, target: Vec2, launch: bool, speed: f32) {
    if launch {
        body.velocity = aim_velocity(body.position, target, speed);
    }
    body.position = body.position + body.velocity;
}

fn scale_life(base: i32, scale: f32) -> i32 {
    let value = (base as f32 * scale + 0.5) as i32;
    if value < 1 { 1 } else { value }
}

fn part(
    part_id: u16,
    name: &'static str,
    position: Vec2,
    size: (f32, f32),
    life: i32,
    defense: i32,
    damage: i32,
) -> BossPart {
    BossPart {
        part_id,
        name,
        position,
        velocity: Vec2::ZERO,
        width: size.0,
        height: size.1,
        life,
        max_life: life,
        defense,
        damage,
        vulnerable: true,
        active: true,
    }
}

fn projectile(raw: u16) -> ProjId {
    ProjId::new(raw).unwrap_or(ProjId::MIN)
}

/// Fast deterministic square root without `std` math intrinsics.
pub(crate) fn sqrt_f32(value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }
    let half = value * 0.5;
    let bits = value.to_bits();
    let mut y = f32::from_bits(0x5f37_59df_u32 - (bits >> 1));
    for _ in 0..3 {
        y *= 1.5 - half * y * y;
    }
    y * value
}

fn aim_velocity(origin: Vec2, target: Vec2, speed: f32) -> Vec2 {
    let delta = target - origin;
    let dist_sq = delta.length_squared();
    if dist_sq <= 1.0e-6 {
        Vec2::new(speed, 0.0)
    } else {
        let dist = sqrt_f32(dist_sq);
        delta * (speed / dist)
    }
}

fn fire(
    origin: Vec2,
    target: Vec2,
    speed: f32,
    damage: i32,
    proj_id: ProjId,
) -> BossProjectileSpawn {
    BossProjectileSpawn {
        origin,
        velocity: aim_velocity(origin, target, speed),
        damage,
        proj_id,
    }
}

fn approach(part: &mut BossPart, target: Vec2, speed: f32) {
    let delta = target - part.position;
    let dist_sq = delta.length_squared();
    if dist_sq > 0.0 {
        let dist = sqrt_f32(dist_sq);
        let travel = if speed < dist { speed } else { dist };
        part.velocity = delta * (travel / dist);
        part.position = part.position + part.velocity;
    } else {
        part.velocity = Vec2::ZERO;
    }
}

fn follow(part: &mut BossPart, anchor: Vec2, speed: f32, spacing: f32) {
    let delta = anchor - part.position;
    let dist_sq = delta.length_squared();
    if dist_sq > spacing * spacing {
        let dist = sqrt_f32(dist_sq);
        let travel = (dist - spacing).min(speed);
        part.velocity = delta * (travel / dist);
        part.position = part.position + part.velocity;
    } else {
        part.velocity = Vec2::ZERO;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_snapshots_cover_every_encounter_and_exclude_minions() {
        for kind in BossKind::ALL {
            let boss = BossEncounter::spawn(kind, Vec2::ZERO, 1.0);
            let bar = boss.bar_snapshot().unwrap();
            assert_eq!(bar.name, kind.name());
            assert_eq!(bar.life, bar.max_life);
            assert!(bar.life > 0);
        }
        let mut twins = spawn(BossKind::TheTwins);
        let initial = twins.bar_snapshot().unwrap();
        let dealt = twins.damage_part(0, i32::MAX);
        let bar = twins.bar_snapshot().unwrap();
        assert_eq!(bar.max_life, initial.max_life);
        assert_eq!(bar.life, initial.life - dealt);
        for kind in ExtraBossKind::ALL {
            let item = ItemId::new(kind.summon_item_id()).unwrap();
            assert_eq!(ExtraBossKind::from_summon_item(item), Some(kind));
            let mut boss = extra(kind);
            let initial = boss.bar_snapshot().unwrap();
            assert_eq!(initial.name, kind.name());
            boss.parts.push(boss.parts[0].clone());
            assert_eq!(boss.bar_snapshot(), Some(initial));
            boss.damage_part(0, i32::MAX);
            assert_eq!(boss.bar_snapshot(), None);
        }
    }

    fn context() -> BossStepContext {
        BossStepContext {
            target_pos: Vec2::new(400.0, 100.0),
            target_alive: true,
            is_day: false,
            in_home_biome: true,
            difficulty: DifficultyMode::Classic,
        }
    }

    fn extra(kind: ExtraBossKind) -> ExtraBossEncounter {
        ExtraBossEncounter::spawn(kind, Vec2::new(100.0, 100.0), 1.0)
    }

    #[test]
    fn classic_wrapper_replays_the_same_inputs_for_every_kind() {
        let mut ctx = context();
        for kind in BossKind::ALL {
            let mut legacy = spawn(kind);
            let mut explicit = legacy.clone();
            for tick in 0..240 {
                ctx.in_home_biome = !(60..120).contains(&tick);
                ctx.is_day = tick >= 200;
                assert_eq!(
                    legacy.step(ctx.target_pos, true, ctx.is_day, ctx.in_home_biome),
                    explicit.step_with_context(ctx)
                );
                assert_eq!(legacy, explicit);
            }
        }
    }

    #[test]
    fn eye_flurry_starts_strictly_below_35_percent_and_locks_each_dash() {
        for difficulty in [
            DifficultyMode::Classic,
            DifficultyMode::Journey,
            DifficultyMode::Expert,
            DifficultyMode::Master,
        ] {
            let mut ctx = BossStepContext {
                difficulty,
                ..context()
            };
            let mut eye = spawn(BossKind::EyeOfCthulhu);
            eye.parts[0].life = 980;
            eye.step_with_context(ctx);
            assert!(eye.parts[0].velocity.length_squared() < 100.0);
            eye.damage_part(0, 1);
            let mut fast_ticks = 0;
            let mut launches = 0;
            let mut last = Vec2::ZERO;
            for t in 0..90 {
                ctx.target_pos =
                    Vec2::new(if t % 24 < 12 { 600.0 } else { -600.0 }, t as f32 * 4.0);
                eye.step_with_context(ctx);
                let v = eye.parts[0].velocity;
                if v.length_squared() > 16.0 * 16.0 {
                    fast_ticks += 1;
                    if v != last {
                        assert_eq!(t % 12, 0);
                        launches += 1;
                    }
                }
                last = v;
            }
            assert_eq!(
                (launches, fast_ticks),
                if ctx.expert() { (5, 60) } else { (0, 0) }
            );
        }
    }

    #[test]
    fn skeletron_dawn_chases_and_remains_enraged_when_hit() {
        let mut boss = spawn(BossKind::Skeletron);
        let ctx = BossStepContext {
            is_day: true,
            ..context()
        };
        boss.step_with_context(ctx);
        assert_eq!(boss.phase, BossPhase::Enraged);
        assert_eq!(boss.parts[0].damage, 9999);
        assert!(boss.parts[0].velocity.length_squared() > 900.0);
        boss.damage_part(1, i32::MAX);
        assert_eq!(boss.phase, BossPhase::Enraged);
        boss.step_with_context(context());
        assert_eq!(boss.parts[0].damage, 32);
        assert_eq!(boss.phase, BossPhase::Phase1);
    }

    #[test]
    fn broken_hand_unlocks_homing_skulls_in_expert_and_master() {
        use crate::{projectile::ProjectilePool, tiles::WorldTiles};
        for difficulty in [DifficultyMode::Expert, DifficultyMode::Master] {
            let ctx = BossStepContext {
                difficulty,
                ..context()
            };
            let mut boss = spawn(BossKind::Skeletron);
            for _ in 0..60 {
                assert!(boss.step_with_context(ctx).is_empty());
            }
            boss.damage_part(2, i32::MAX);
            let skull = (0..30)
                .flat_map(|_| boss.step_with_context(ctx))
                .next()
                .unwrap();
            assert_eq!(skull.proj_id.get(), PROJ_DARK_SKULL);
            let mut pool = ProjectilePool::new();
            let slot = pool.spawn(skull.into_projectile()).unwrap();
            let world = WorldTiles::new(64, 64);
            pool.step_all(&world, &[skull.origin + Vec2::new(200.0, 0.0)]);
            assert!(pool.get(slot).unwrap().velocity.x > 6.0);
            pool.step_all(&world, &[skull.origin + Vec2::new(0.0, 200.0)]);
            assert!(pool.get(slot).unwrap().velocity.y > 6.0);
        }
    }

    #[test]
    fn queen_bee_and_plantera_double_speed_and_fire_rate_in_both_health_phases() {
        for (kind, high, low) in [(BossKind::QueenBee, 40, 28), (BossKind::Plantera, 50, 30)] {
            for period in [high, low] {
                let mut home = spawn(kind);
                if period == low {
                    home.parts[0].life /= 3;
                }
                let mut away = home.clone();
                let ctx = BossStepContext {
                    target_pos: Vec2::new(5000.0, 0.0),
                    ..context()
                };
                let mut home_count = 0;
                let mut away_count = 0;
                for _ in 0..period {
                    home_count += home.step_with_context(ctx).len();
                    away_count += away
                        .step_with_context(BossStepContext {
                            in_home_biome: false,
                            ..ctx
                        })
                        .len();
                    assert!(away.enrage_condition_met);
                    let normal = home.parts[0].velocity.length_squared();
                    assert!((away.parts[0].velocity.length_squared() - 4.0 * normal).abs() < 0.001);
                }
                assert!(home_count > 0);
                assert_eq!(away_count, 2 * home_count);
                away.step_with_context(ctx);
                assert!(!away.enrage_condition_met);
            }
        }
    }

    #[test]
    fn destroyer_releases_one_targetable_probe_per_damaged_body() {
        let mut boss = spawn(BossKind::TheDestroyer);
        let first_probe = boss.parts.len();
        let start = boss.parts[1].position;
        boss.damage_part(0, 100);
        boss.damage_part(1, 0);
        assert_eq!(boss.parts.len(), first_probe);
        boss.damage_part(1, 50);
        boss.damage_part(1, 50);
        boss.damage_part(2, i32::MAX);
        assert_eq!(count_active(&boss, "Probe"), 2);
        assert_eq!(boss.parts[first_probe].position, start);
        boss.damage_part(first_probe, i32::MAX);
        let shots: Vec<_> = (0..60)
            .flat_map(|_| boss.step_with_context(context()))
            .collect();
        assert_eq!(shots.len(), 1);
        assert_eq!(shots[0].origin, boss.parts[first_probe + 1].position);
        assert_eq!(shots[0].proj_id.get(), PROJ_EYE_LASER);
        boss.damage_part(0, i32::MAX);
        assert_eq!(boss.living_parts(), 0);
    }

    #[test]
    fn moon_lord_sweeps_from_forehead_and_detached_eyes_do_not_shield_core() {
        let mut boss = spawn(BossKind::MoonLord);
        let ctx = context();
        let hand = boss.parts[2].position;
        boss.damage_part(2, i32::MAX);
        assert_eq!(boss.parts[4].position, hand);
        assert_eq!(boss.damage_part(4, 100), 0);
        let mut hits = Vec::new();
        let mut detached_shot = false;
        for _ in 0..210 {
            for shot in boss.step_with_context(ctx) {
                if shot.proj_id.get() == PROJ_PHANTASMAL_DEATHRAY {
                    assert_eq!(shot.origin, boss.parts[1].position);
                    hits.push(shot.beam_hits(ctx.target_pos, 4.0));
                }
                detached_shot |= shot.origin == boss.parts[4].position;
            }
        }
        assert!(detached_shot);
        assert_eq!(hits.len(), 91);
        assert!(!hits[0] && hits[45] && !hits[90]);
        boss.damage_part(1, i32::MAX);
        assert!(!boss.parts[0].vulnerable);
        boss.damage_part(3, i32::MAX);
        assert_eq!(count_active(&boss, "True Eye of Cthulhu"), 3);
        assert!(boss.parts[0].vulnerable);
        for _ in 0..360 {
            assert!(
                boss.step_with_context(ctx)
                    .iter()
                    .all(|s| s.proj_id.get() != PROJ_PHANTASMAL_DEATHRAY)
            );
        }
        boss.damage_part(0, i32::MAX);
        assert_eq!(boss.living_parts(), 0);
    }

    #[test]
    fn queen_slime_lands_spawns_slimes_slams_then_flies_and_bounces_gel() {
        use crate::{projectile::ProjectilePool, tiles::WorldTiles};
        use tr_core::{IVec2, TileId};
        let mut queen = extra(ExtraBossKind::QueenSlime);
        let ctx = context();
        queen.damage_part(0, 9026);
        assert_eq!(queen.parts[0].life, 9000);
        assert!(!queen.winged());
        let mut slams = 0;
        for t in 0..180 {
            let shots = queen.step_with_context(ctx);
            if t == 0 {
                assert!(queen.parts[0].velocity.y < 0.0);
            }
            if shots.iter().any(|s| s.proj_id.get() == PROJ_REGAL_GEL) {
                slams += 1;
                assert_eq!(queen.parts[0].position.y, 100.0);
            }
        }
        assert_eq!(slams, 1);
        for name in ["Crystal Slime", "Heavenly Slime", "Bouncy Slime"] {
            assert!(queen.parts.iter().any(|p| p.active && p.name == name));
        }
        queen.damage_part(0, 1);
        assert!(queen.winged());
        let volley = queen.step_with_context(ctx);
        assert!(queen.parts[0].position.y < 100.0);
        assert_eq!(volley.len(), 5);
        assert!(
            volley
                .iter()
                .all(|shot| shot.proj_id.get() == PROJ_QUEEN_GEL)
        );
        let mut gel = volley[2].into_projectile();
        gel.position = Vec2::new(32.0, 32.0);
        gel.velocity = Vec2::new(0.0, 6.0);
        let mut pool = ProjectilePool::new();
        let slot = pool.spawn(gel).unwrap();
        let mut world = WorldTiles::new(10, 10);
        world.set_tile(IVec2::new(2, 3), TileId::new(1).unwrap());
        for _ in 0..2 {
            pool.step_all(&world, &[]);
        }
        let bounced = pool.get(slot).unwrap();
        assert_eq!(bounced.bounces, 1);
        assert!(bounced.active && bounced.velocity.y < 0.0);
    }

    #[test]
    fn empress_only_counts_actual_health_lost_for_terraprisma() {
        let night = context();
        let day = BossStepContext {
            is_day: true,
            ..night
        };
        let mut empress = extra(ExtraBossKind::EmpressOfLight);
        assert!(!empress.drops_terraprisma());
        empress.step_with_context(night);
        assert_eq!(empress.damage_part(0, 0), 0);
        assert_eq!(empress.damage_part(1, 100), 0);
        empress.step_with_context(day);
        assert_eq!(empress.parts[0].damage, 9999);
        assert_eq!(empress.damage_part(0, 1050), 1000);
        empress.step_with_context(night);
        assert_eq!(empress.parts[0].damage, 80);
        assert!(empress.daytime_only_fight);
        let mut mixed = empress.clone();
        assert_eq!(mixed.damage_part(0, 1), 1);
        assert!(!mixed.daytime_only_fight);
        for boss in [&mut mixed, &mut empress] {
            boss.damage_part_with_context(0, i32::MAX, day);
            assert_eq!(boss.phase, ExtraBossPhase::Defeated);
            assert!(boss.step_with_context(night).is_empty());
        }
        assert!(empress.drops_terraprisma());
        assert!(!mixed.drops_terraprisma());
        let mut first_hit = extra(ExtraBossKind::EmpressOfLight);
        first_hit.damage_part_with_context(0, i32::MAX, day);
        assert!(first_hit.drops_terraprisma());
    }

    #[test]
    fn empress_cycles_attacks_rotates_rays_and_accelerates_by_day() {
        let mut night = extra(ExtraBossKind::EmpressOfLight);
        let mut day = night.clone();
        let mut attacks = Vec::new();
        let mut rays = Vec::new();
        for slot in 0..10 {
            let mut id = None;
            let mut dash = false;
            for _ in 0..90 {
                for s in night.step_with_context(context()) {
                    assert!(s.damage < 9999);
                    id.get_or_insert(s.proj_id.get());
                    if slot == 2 && s.proj_id.get() == PROJ_SUN_DANCE {
                        rays.push(s);
                    }
                }
                dash |= night.parts[0].velocity.length_squared() > 22.0 * 22.0;
            }
            assert_eq!(dash, id.is_none());
            attacks.push(id);
            let mut day_id = None;
            for _ in 0..45 {
                for s in day.step_with_context(BossStepContext {
                    is_day: true,
                    ..context()
                }) {
                    assert!(s.damage >= 9999);
                    day_id.get_or_insert(s.proj_id.get());
                }
            }
            assert_eq!(day_id, id);
            assert_eq!(day.parts[0].position, night.parts[0].position);
        }
        assert_eq!(
            attacks,
            [
                Some(PROJ_PRISMATIC_BOLT),
                None,
                Some(PROJ_SUN_DANCE),
                None,
                Some(PROJ_EVERLASTING_RAINBOW),
                Some(PROJ_PRISMATIC_BOLT),
                None,
                Some(PROJ_ETHEREAL_LANCE),
                None,
                Some(PROJ_EVERLASTING_RAINBOW),
            ]
        );
        assert_eq!(rays.len(), 60 * 6);
        assert_ne!(rays[0].velocity, rays[6].velocity);
        night.damage_part(0, 36000);
        let wall = night.step_with_context(context());
        assert_eq!(wall.len(), 9);
        assert!(wall.iter().all(|s| s.proj_id.get() == PROJ_ETHEREAL_LANCE));
    }

    #[test]
    fn fishron_alternates_dash_groups_bubbles_and_tornadoes() {
        let mut duke = extra(ExtraBossKind::DukeFishron);
        let ctx = context();
        duke.damage_part(0, 30050);
        assert_eq!(duke.phase, ExtraBossPhase::Phase1);
        for (count, block, speed, tornado) in [
            (5, 280, 16.0, PROJ_SHARKNADO),
            (3, 156, 24.0, PROJ_CTHULHUNADO),
        ] {
            for volley in 0..2 {
                let mut launches = 0;
                let mut dashing = false;
                let mut storm = false;
                for _ in 0..block {
                    let shots = duke.step_with_context(ctx);
                    storm |= shots.iter().any(|s| s.proj_id.get() == tornado);
                    let fast =
                        (sqrt_f32(duke.parts[0].velocity.length_squared()) - speed).abs() < 0.01;
                    if fast && !dashing {
                        launches += 1;
                    }
                    dashing = fast;
                }
                assert_eq!(launches, count);
                assert_eq!(storm, volley == 1);
                if volley == 0 {
                    assert_eq!(
                        duke.parts
                            .iter()
                            .filter(|p| p.part_id == DETONATING_BUBBLE)
                            .count(),
                        10
                    );
                    let bubble = duke
                        .parts
                        .iter()
                        .position(|p| p.active && p.vulnerable && p.part_id == DETONATING_BUBBLE)
                        .unwrap();
                    assert_eq!(duke.damage_part(bubble, 1), 1);
                }
            }
            duke.damage_part(0, 1);
            assert_eq!(duke.phase, ExtraBossPhase::Phase2);
        }
    }

    #[test]
    fn fishron_expert_fog_teleports_before_one_two_three_dashes() {
        for difficulty in [DifficultyMode::Expert, DifficultyMode::Master] {
            let mut duke = extra(ExtraBossKind::DukeFishron);
            let ctx = BossStepContext {
                difficulty,
                ..context()
            };
            duke.damage_part_with_context(0, 51050, ctx);
            assert_eq!(duke.parts[0].life, 9000);
            assert_eq!(duke.phase, ExtraBossPhase::Phase2);
            duke.damage_part(0, 1);
            assert!(duke.dark_fog());
            let mut visible = false;
            let mut launches = Vec::new();
            for tick in 0..180 {
                let old = duke.parts[0].position;
                duke.step_with_context(ctx);
                if [0, 40, 100].contains(&tick) {
                    assert!(duke.invisible && old != duke.parts[0].position);
                    assert_eq!(duke.parts[0].velocity, Vec2::ZERO);
                }
                if !duke.invisible && !visible {
                    assert!(duke.parts[0].velocity.length_squared() > 900.0);
                    launches.push(tick);
                }
                visible = !duke.invisible;
            }
            assert_eq!(launches, [20, 60, 80, 120, 140, 160]);
            duke.step_with_context(context());
            assert!(!duke.dark_fog() && !duke.invisible);
            assert_eq!(duke.phase, ExtraBossPhase::Phase2);
        }
    }

    #[test]
    fn fishron_ocean_enrage_is_reversible() {
        let mut duke = extra(ExtraBossKind::DukeFishron);
        let mut outside = duke.clone();
        duke.step_with_context(context());
        outside.step_with_context(BossStepContext {
            in_home_biome: false,
            ..context()
        });
        assert!(outside.enrage_condition_met);
        assert_eq!(outside.parts[0].damage, 2 * duke.parts[0].damage);
        assert_eq!(outside.parts[0].defense, 2 * duke.parts[0].defense);
        assert_eq!(outside.parts[0].velocity, duke.parts[0].velocity * 2.0);
        outside.step_with_context(context());
        assert!(!outside.enrage_condition_met);
        assert_eq!(outside.parts[0].damage, duke.parts[0].damage);
    }

    #[test]
    fn deerclops_shields_beyond_thirty_tiles_and_waits_for_respawn() {
        let mut deer = extra(ExtraBossKind::Deerclops);
        let mut ctx = context();
        ctx.target_pos = deer.parts[0].position + Vec2::new(481.0, 0.0);
        deer.step_with_context(ctx);
        assert!(!deer.parts[0].vulnerable);
        assert_eq!(deer.damage_part(0, 2000), 0);
        ctx.target_pos = deer.parts[0].position + Vec2::new(288.0, 384.0);
        deer.step_with_context(ctx);
        assert_eq!(deer.damage_part(0, 100), 90);
        let position = deer.parts[0].position;
        for _ in 0..200 {
            assert!(
                deer.step_with_context(BossStepContext {
                    target_alive: false,
                    ..ctx
                })
                .is_empty()
            );
        }
        assert!(deer.parts[0].active);
        assert_eq!(deer.parts[0].position, position);
        deer.step_with_context(ctx);
        assert!(deer.parts[0].vulnerable);
    }

    #[test]
    fn deerclops_stomp_locks_spike_direction_and_summons_airborne_hands() {
        for sign in [-1.0, 1.0] {
            let mut deer = extra(ExtraBossKind::Deerclops);
            let mut ctx = context();
            ctx.target_pos.x = 100.0 + sign * 300.0;
            let mut spikes = Vec::new();
            let mut hands = 0;
            for tick in 0..180 {
                if tick == 61 {
                    ctx.target_pos.x = 100.0 - sign * 300.0;
                }
                for s in deer.step_with_context(ctx) {
                    match s.proj_id.get() {
                        PROJ_ICE_SPIKE => {
                            assert_eq!(deer.parts[0].velocity, Vec2::ZERO);
                            assert_eq!(s.origin.y, 100.0);
                            assert!(s.velocity.y < 0.0);
                            spikes.push(s.origin.x);
                        }
                        PROJ_SHADOW_HAND => {
                            hands += 1;
                            assert!(s.origin.y < ctx.target_pos.y && s.velocity.y > 0.0);
                        }
                        _ => panic!("unexpected attack"),
                    }
                }
            }
            assert_eq!(hands, 3);
            assert_eq!(spikes.len(), 16);
            assert!(spikes.windows(2).all(|w| (w[1] - w[0]) * sign > 0.0));
        }
    }

    fn spawn(kind: BossKind) -> BossEncounter {
        BossEncounter::spawn(kind, Vec2::new(100.0, 200.0), 1.0)
    }

    fn count_active(enc: &BossEncounter, name: &str) -> usize {
        enc.parts
            .iter()
            .filter(|p| p.active && p.name == name)
            .count()
    }

    #[test]
    fn eater_of_worlds_splits_when_a_body_segment_dies() {
        let mut enc = spawn(BossKind::EaterOfWorlds);
        assert_eq!(enc.parts.len(), 8);
        assert_eq!(count_active(&enc, "Eater of Worlds Head"), 1);
        assert_eq!(count_active(&enc, "Eater of Worlds Body"), 6);
        assert_eq!(count_active(&enc, "Eater of Worlds Tail"), 1);

        let cut = enc
            .parts
            .iter()
            .position(|p| p.part_id == PART_WORM_BODY && p.active)
            .expect("body segment");
        let dealt = enc.damage_part(cut, 10_000_000);
        assert!(dealt > 0);
        assert_eq!(enc.parts.len(), 10);
        assert_eq!(count_active(&enc, "Eater of Worlds Head"), 2);
        assert_eq!(count_active(&enc, "Eater of Worlds Tail"), 2);
        assert!(
            enc.parts
                .iter()
                .any(|p| p.part_id == PART_WORM_BODY && !p.active && p.life == 0)
        );
        assert_ne!(enc.phase, BossPhase::Defeated);

        let before = enc.parts[0].position;
        let _ = enc.step(Vec2::new(400.0, 200.0), true, false, true);
        assert!(enc.parts[0].position != before);
        assert_ne!(enc.phase, BossPhase::Defeated);
    }

    #[test]
    fn brain_of_cthulhu_is_invulnerable_until_all_creepers_die() {
        let mut enc = spawn(BossKind::BrainOfCthulhu);
        assert_eq!(enc.parts.len(), 21);
        assert_eq!(enc.parts[0].name, "Brain of Cthulhu");
        assert_eq!(count_active(&enc, "Creeper"), 20);
        assert!(!enc.parts[0].vulnerable);
        assert_eq!(enc.phase, BossPhase::Phase1);

        let life = enc.parts[0].life;
        assert_eq!(enc.damage_part(0, 500), 0);
        assert_eq!(enc.parts[0].life, life);

        for index in 1..enc.parts.len() {
            let dealt = enc.damage_part(index, 10_000_000);
            assert!(dealt > 0);
        }
        assert_eq!(count_active(&enc, "Creeper"), 0);
        assert!(enc.parts[0].vulnerable);
        assert_eq!(enc.phase, BossPhase::Phase2);

        let dealt = enc.damage_part(0, 100);
        assert!(dealt > 0);
        assert!(enc.parts[0].life < life);
    }

    #[test]
    fn skeletron_head_defense_drops_when_both_hands_die() {
        let mut enc = spawn(BossKind::Skeletron);
        assert_eq!(count_active(&enc, "Skeletron Head"), 1);
        assert_eq!(count_active(&enc, "Skeletron Left Hand"), 1);
        assert_eq!(count_active(&enc, "Skeletron Right Hand"), 1);
        assert_eq!(enc.parts[0].defense, 50);

        let armored = enc.damage_part(0, 40);
        assert_eq!(armored, 1);
        assert!(enc.damage_part(1, 10_000_000) > 0);
        assert_eq!(enc.parts[0].defense, 50);
        assert_eq!(enc.phase, BossPhase::Phase1);
        assert!(enc.damage_part(2, 10_000_000) > 0);

        assert_eq!(enc.parts[0].defense, 10);
        assert_eq!(enc.phase, BossPhase::Phase2);
        let unarmored = enc.damage_part(0, 40);
        assert_eq!(unarmored, 30);
        assert!(unarmored > armored);
        assert_ne!(enc.phase, BossPhase::Defeated);
    }

    #[test]
    fn wall_of_flesh_sweeps_horizontally_and_reverses() {
        let mut enc = BossEncounter::spawn(BossKind::WallOfFlesh, Vec2::new(0.0, 0.0), 1.0);
        assert_eq!(enc.parts.len(), 3);
        assert_eq!(enc.parts[0].name, "Wall of Flesh Mouth");
        assert_eq!(enc.parts[1].name, "Wall of Flesh Top Eye");
        assert_eq!(enc.parts[2].name, "Wall of Flesh Bottom Eye");
        assert!(enc.parts[1].position.y < enc.parts[0].position.y);
        assert!(enc.parts[2].position.y > enc.parts[0].position.y);

        let target = Vec2::new(400.0, 0.0);
        let start_x = enc.parts[0].position.x;
        for _ in 0..10 {
            let _ = enc.step(target, true, false, true);
        }
        assert!(enc.parts[0].position.x > start_x);
        assert_eq!(enc.direction, 1);

        while enc.timer < 119 {
            let _ = enc.step(target, true, false, true);
            assert_eq!(enc.direction, 1);
        }
        let rightmost = enc.parts[0].position.x;
        assert!(rightmost > start_x);
        let _ = enc.step(target, true, false, true);
        assert_eq!(enc.direction, -1);
        assert!(enc.parts[0].position.x < rightmost);
    }

    #[test]
    fn the_twins_require_both_bosses_defeated() {
        let mut enc = spawn(BossKind::TheTwins);
        assert_eq!(enc.parts.len(), 2);
        assert_eq!(enc.parts[0].name, "Retinazer");
        assert_eq!(enc.parts[1].name, "Spazmatism");
        assert_eq!(enc.parts[0].damage, 40);

        assert!(enc.damage_part(0, 10_000_000) > 0);
        assert!(!enc.parts[0].active);
        assert!(enc.parts[1].active);
        assert_ne!(enc.phase, BossPhase::Defeated);

        let mut saw_shot = false;
        for _ in 0..60 {
            let shots = enc.step(Vec2::new(0.0, 0.0), true, false, true);
            saw_shot |= shots
                .iter()
                .any(|s| s.proj_id == projectile(PROJ_CURSED_FLAME));
        }
        assert!(saw_shot);
        assert!(enc.phase.is_alive());

        assert!(enc.damage_part(1, 10_000_000) > 0);
        assert!(!enc.parts[1].active);
        assert_eq!(enc.phase, BossPhase::Defeated);
    }

    #[test]
    fn celestial_pillar_shield_drops_after_100_kills() {
        let mut enc = spawn(BossKind::CelestialPillars);
        assert_eq!(enc.parts.len(), 2);
        assert_eq!(enc.parts[0].name, "Celestial Pillar");
        assert_eq!(enc.parts[1].name, "Pillar Shield");
        assert_eq!(enc.parts[1].life, 100);
        assert!(!enc.parts[0].vulnerable);
        assert_eq!(enc.sub_state, 0);

        let core_life = enc.parts[0].life;
        assert_eq!(enc.damage_part(0, 500), 0);
        assert_eq!(enc.parts[0].life, core_life);

        let mut fresh = spawn(BossKind::CelestialPillars);
        for _ in 0..99 {
            fresh.register_kill();
        }
        assert_eq!(fresh.sub_state, 99);
        assert_eq!(fresh.parts[1].life, 1);
        assert!(fresh.parts[1].active);
        assert!(!fresh.parts[0].vulnerable);
        assert_eq!(fresh.phase, BossPhase::Phase1);
        let _ = fresh.step(Vec2::new(0.0, 0.0), true, false, true);
        assert!(!fresh.parts[0].vulnerable);

        fresh.register_kill();
        assert_eq!(fresh.sub_state, 100);
        assert_eq!(fresh.parts[1].life, 0);
        assert!(!fresh.parts[1].active);
        assert!(fresh.parts[0].vulnerable);
        assert_eq!(fresh.phase, BossPhase::Phase2);

        let dealt = fresh.damage_part(0, 200);
        assert_eq!(dealt, 180);
        assert_eq!(fresh.parts[0].life, core_life - 180);
    }

    #[test]
    fn moon_lord_three_eyes_unlock_true_core_and_defeat() {
        let mut enc = spawn(BossKind::MoonLord);
        assert_eq!(enc.parts.len(), 4);
        assert_eq!(enc.parts[0].name, "True Core");
        assert_eq!(enc.parts[1].name, "Forehead Eye");
        assert_eq!(enc.parts[2].name, "Left Hand Eye");
        assert_eq!(enc.parts[3].name, "Right Hand Eye");
        assert!(!enc.parts[0].vulnerable);
        let core_life = enc.parts[0].life;
        assert_eq!(enc.damage_part(0, 10_000_000), 0);
        assert_eq!(enc.parts[0].life, core_life);

        for _ in 0..60 {
            let shots = enc.step(Vec2::new(400.0, 200.0), true, false, true);
            assert!(
                shots
                    .iter()
                    .all(|s| s.proj_id != projectile(PROJ_PHANTASMAL_DEATHRAY))
            );
        }

        assert!(enc.damage_part(1, 10_000_000) > 0);
        assert!(!enc.parts[0].vulnerable);
        assert_eq!(enc.phase, BossPhase::Phase1);
        assert!(enc.damage_part(2, 10_000_000) > 0);
        assert!(!enc.parts[0].vulnerable);
        assert_eq!(enc.phase, BossPhase::Phase1);
        assert!(enc.damage_part(3, 10_000_000) > 0);
        assert!(enc.parts[0].vulnerable);
        assert_eq!(enc.phase, BossPhase::Phase2);

        let dealt = enc.damage_part(0, 10_000_000);
        assert!(dealt > 0);
        assert!(!enc.parts[0].active);
        assert_eq!(enc.phase, BossPhase::Defeated);
    }

    #[test]
    fn golem_body_unlocks_after_head_and_fists_die() {
        let mut enc = spawn(BossKind::Golem);
        assert_eq!(enc.parts.len(), 4);
        assert!(!enc.parts[0].vulnerable);
        assert_eq!(enc.damage_part(0, 500), 0);
        assert!(enc.damage_part(1, 10_000_000) > 0);
        assert!(!enc.parts[0].vulnerable);
        assert!(enc.damage_part(2, 10_000_000) > 0);
        assert!(!enc.parts[0].vulnerable);
        assert!(enc.damage_part(3, 10_000_000) > 0);
        assert!(enc.parts[0].vulnerable);
        assert_eq!(enc.phase, BossPhase::Phase2);
        assert!(enc.damage_part(0, 500) > 0);
    }

    #[test]
    fn plantera_enrages_outside_jungle_and_below_half_health() {
        let mut enc = spawn(BossKind::Plantera);
        assert_eq!(enc.parts[0].name, "Plantera's Bulb");
        let _ = enc.step(Vec2::new(0.0, 0.0), true, false, true);
        assert_eq!(enc.phase, BossPhase::Phase1);
        assert!(!enc.enrage_condition_met);
        let _ = enc.step(Vec2::new(0.0, 0.0), true, false, false);
        assert!(enc.enrage_condition_met);
        assert_eq!(enc.phase, BossPhase::Enraged);

        let mut low = spawn(BossKind::Plantera);
        let _ = low.step(Vec2::new(0.0, 0.0), true, false, true);
        let half = low.parts[0].max_life / 2 + 20;
        assert!(low.damage_part(0, half) > 0);
        assert_eq!(low.phase, BossPhase::Enraged);
    }

    #[test]
    fn lunatic_cultist_cycles_ritual_fireball_lightning_clone() {
        let mut enc = spawn(BossKind::LunaticCultist);
        assert_eq!(enc.parts.len(), 2);
        assert_eq!(enc.parts[0].name, "Lunatic Cultist");
        assert!(!enc.parts[1].active);
        let target = Vec2::new(300.0, 300.0);
        let mut saw_fireball = false;
        let mut saw_lightning = false;
        let mut saw_clone = false;
        for _ in 0..CULTIST_CYCLE_TICKS {
            let shots = enc.step(target, true, false, true);
            saw_fireball |= shots
                .iter()
                .any(|s| s.proj_id == projectile(PROJ_CULTIST_FIREBALL));
        }
        assert_eq!(enc.sub_state, 1);
        assert!(saw_fireball);

        for _ in 0..(CULTIST_CYCLE_TICKS * 3) {
            let shots = enc.step(target, true, false, true);
            saw_fireball |= shots
                .iter()
                .any(|s| s.proj_id == projectile(PROJ_CULTIST_FIREBALL));
            saw_lightning |= shots
                .iter()
                .any(|s| s.proj_id == projectile(PROJ_CULTIST_LIGHTNING));
            saw_clone |= enc.parts[1].active;
            assert_ne!(enc.phase, BossPhase::Defeated);
        }
        assert!(saw_fireball);
        assert!(saw_lightning);
        assert!(saw_clone);
    }

    #[test]
    fn eye_of_cthulhu_despawns_in_daylight_and_on_dead_target() {
        let mut enc = spawn(BossKind::EyeOfCthulhu);
        let _ = enc.step(Vec2::new(0.0, 0.0), true, true, true);
        assert_eq!(enc.phase, BossPhase::Despawned);
        assert_eq!(enc.living_parts(), 0);
        assert!(enc.step(Vec2::new(0.0, 0.0), true, false, true).is_empty());

        let mut other = spawn(BossKind::Skeletron);
        let _ = other.step(Vec2::new(0.0, 0.0), false, false, true);
        assert_eq!(other.phase, BossPhase::Despawned);
    }

    #[test]
    fn destroyer_releases_probes_and_all_bosses_step() {
        let mut destroyer = spawn(BossKind::TheDestroyer);
        assert_eq!(destroyer.parts.len(), DESTROYER_BODY_SEGMENTS + 2);
        let mut probed = false;
        for _ in 0..120 {
            let shots = destroyer.step(Vec2::new(300.0, 200.0), true, false, true);
            probed |= shots.iter().any(|s| s.proj_id == projectile(PROJ_PROBE));
        }
        assert!(probed);

        for kind in BossKind::ALL {
            let mut enc = spawn(kind);
            assert!(!enc.parts.is_empty(), "{} has no anatomy", kind.name());
            assert!(enc.phase.is_alive());
            for _ in 0..5 {
                let _ = enc.step(Vec2::new(200.0, 300.0), true, false, true);
                for part in &enc.parts {
                    assert!(part.position.x.is_finite());
                    assert!(part.position.y.is_finite());
                    assert!(part.velocity.x.is_finite());
                    assert!(part.velocity.y.is_finite());
                }
            }
        }
    }
}
