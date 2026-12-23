//! Deterministic vanilla main-progression boss encounter state machines.
//!
//! Every encounter is a small multi-part machine advanced one tick at a time.
//! There is no random source: movement, attack cadence, phase transitions, and
//! defeat conditions depend only on the encounter state and explicit inputs.

use alloc::vec::Vec;
use tr_core::{ProjId, Vec2};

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
const EOW_BODY_SEGMENTS: usize = 6;
const BRAIN_CREEPERS: usize = 20;
const DESTROYER_BODY_SEGMENTS: usize = 8;
const PILLAR_SHIELD_CHARGES: i32 = 100;
const CULTIST_CYCLE_TICKS: u32 = 60;

const PROJ_STINGER: u16 = 55;
const PROJ_SKULL: u16 = 585;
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
        encounter.refresh(Some(true));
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
        let Some(part) = self.parts.get(part_index) else {
            return 0;
        };
        if !part.active {
            return 0;
        }
        if !part.vulnerable {
            if self.kind == BossKind::CelestialPillars
                && part_index == 0
                && self.parts.len() > 1
                && self.parts[1].active
            {
                self.add_pillar_kill();
            }
            return 0;
        }
        let part_id = part.part_id;
        let defense = part.defense;
        let raw = amount - defense;
        let dealt = if raw < 1 { 1 } else { raw };
        let target = &mut self.parts[part_index];
        let actual = if dealt >= target.life {
            target.life
        } else {
            dealt
        };
        target.life -= actual;
        let died = target.life <= 0;
        if died {
            target.life = 0;
            target.active = false;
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
        if self.phase.is_terminal() {
            return Vec::new();
        }
        if !target_alive || (is_day && self.kind == BossKind::EyeOfCthulhu) {
            self.phase = BossPhase::Despawned;
            for part in &mut self.parts {
                part.active = false;
            }
            return Vec::new();
        }
        self.timer = self.timer.wrapping_add(1);
        let mut shots = Vec::new();
        match self.kind {
            BossKind::KingSlime => self.step_king_slime(target_pos),
            BossKind::EyeOfCthulhu => self.step_eye_of_cthulhu(target_pos),
            BossKind::EaterOfWorlds => self.step_worm(target_pos, 3.2),
            BossKind::BrainOfCthulhu => self.step_brain(target_pos),
            BossKind::QueenBee => self.step_queen_bee(target_pos, &mut shots),
            BossKind::Skeletron => self.step_skeletron(target_pos, &mut shots),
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
        self.refresh(Some(in_native_biome));
        shots
    }

    /// Recompute derived defenses, vulnerabilities, phases, and defeat.
    fn refresh(&mut self, in_native_biome: Option<bool>) {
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
        if let Some(in_biome) = in_native_biome {
            let biome_enrages = matches!(
                self.kind,
                BossKind::QueenBee | BossKind::WallOfFlesh | BossKind::Plantera
            );
            self.enrage_condition_met = biome_enrages && !in_biome;
        }
        match self.kind {
            BossKind::KingSlime | BossKind::EyeOfCthulhu | BossKind::QueenBee => {
                let low = self.parts[0].life * 2 <= self.parts[0].max_life;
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
                self.phase = if hands_left {
                    BossPhase::Phase1
                } else {
                    BossPhase::Phase2
                };
            }
            BossKind::WallOfFlesh => {
                let low = self.parts[0].life * 2 <= self.parts[0].max_life;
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
                    self.parts[0].active && self.parts[0].life * 2 <= self.parts[0].max_life;
                let hurt1 =
                    self.parts[1].active && self.parts[1].life * 2 <= self.parts[1].max_life;
                self.phase = if hurt0 || hurt1 {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::TheDestroyer | BossKind::SkeletronPrime => {
                let low = self.parts[0].life * 2 <= self.parts[0].max_life;
                self.phase = if low {
                    BossPhase::Phase2
                } else {
                    BossPhase::Phase1
                };
            }
            BossKind::Plantera => {
                let low = self.parts[0].life * 2 <= self.parts[0].max_life;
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
                let low = self.parts[0].life * 2 <= self.parts[0].max_life;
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
                let eyes_dead = self.parts[1..].iter().all(|p| !p.active);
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

    fn step_eye_of_cthulhu(&mut self, target: Vec2) {
        let phase2 = self.parts[0].life * 2 <= self.parts[0].max_life;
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
        let enraged = self.phase == BossPhase::Enraged;
        let phase2 = self.phase == BossPhase::Phase2;
        if self.timer % 90 == 0 {
            self.direction = if self.direction >= 0 { -1 } else { 1 };
        }
        let side = f32::from(self.direction) * 120.0;
        let hover = target + Vec2::new(side, -140.0);
        let speed = if enraged {
            6.0
        } else if phase2 {
            4.5
        } else {
            3.5
        };
        approach(&mut self.parts[0], hover, speed);
        let period = if enraged {
            20
        } else if phase2 {
            28
        } else {
            40
        };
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
            if phase2 || enraged {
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

    fn step_skeletron(&mut self, target: Vec2, shots: &mut Vec<BossProjectileSpawn>) {
        let phase2 = !self.parts[1].active && !self.parts[2].active;
        let speed = if phase2 { 4.5 } else { 3.0 };
        approach(&mut self.parts[0], target + Vec2::new(0.0, -120.0), speed);
        if self.parts[1].active {
            approach(&mut self.parts[1], target + Vec2::new(-140.0, -20.0), 4.0);
        }
        if self.parts[2].active {
            approach(&mut self.parts[2], target + Vec2::new(140.0, -20.0), 4.0);
        }
        let period = if phase2 { 35 } else { 60 };
        if self.timer % period == 0 {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            shots.push(fire(origin, target, 5.0, damage, projectile(PROJ_SKULL)));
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
            let phase2 = self.parts[0].life * 2 <= self.parts[0].max_life;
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
            let phase2 = self.parts[1].life * 2 <= self.parts[1].max_life;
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
        let speed = if self.parts[0].life * 2 <= self.parts[0].max_life {
            5.0
        } else {
            4.0
        };
        self.step_worm(target, speed);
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
        let phase2 = self.parts[0].life * 2 <= self.parts[0].max_life;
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
        let enraged = self.phase == BossPhase::Enraged;
        let speed = if enraged { 5.0 } else { 3.2 };
        approach(&mut self.parts[0], target + Vec2::new(0.0, -100.0), speed);
        if self.parts[1].active {
            approach(
                &mut self.parts[1],
                target + Vec2::new(130.0, 40.0),
                if enraged { 6.0 } else { 4.0 },
            );
        }
        let period = if enraged { 30 } else { 50 };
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
            if enraged {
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
        let phase2 = self.parts[0].life * 2 <= self.parts[0].max_life;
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
        let mut any_eye = false;
        for (index, offset) in eyes {
            if self.parts[index].active {
                any_eye = true;
                let anchor = self.parts[0].position;
                approach(&mut self.parts[index], anchor + offset, 4.0);
            }
        }
        if any_eye && self.timer % 60 == 0 {
            for part in &self.parts[1..] {
                if part.active {
                    shots.push(fire(
                        part.position,
                        target,
                        5.0,
                        part.damage,
                        projectile(PROJ_PHANTASMAL_EYE),
                    ));
                }
            }
        } else if !any_eye && self.parts[0].active && self.timer % 45 == 0 {
            let origin = self.parts[0].position;
            let damage = self.parts[0].damage;
            shots.push(fire(
                origin,
                target,
                9.0,
                damage,
                projectile(PROJ_PHANTASMAL_DEATHRAY),
            ));
        }
    }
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
fn sqrt_f32(value: f32) -> f32 {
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
