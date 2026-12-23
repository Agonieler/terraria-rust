//! World events and their tick-driven transitions.
//!
//! The clock mirrors Terraria's day/night split: a day lasts [`DAY_LENGTH`]
//! ticks and a night lasts [`NIGHT_LENGTH`] ticks at 60 Hz. Weather, event
//! triggers, invasions, and boss progression are deterministic functions of
//! the tick inputs and the supplied seed.

use alloc::vec::Vec;

/// Length of the daytime in ticks at 60 Hz (15 minutes).
pub const DAY_LENGTH: f64 = 54_000.0;
/// Length of the nighttime in ticks at 60 Hz (9 minutes).
pub const NIGHT_LENGTH: f64 = 32_400.0;
/// Length of one full day/night cycle in ticks at 60 Hz.
pub const FULL_DAY_LENGTH: f64 = DAY_LENGTH + NIGHT_LENGTH;

const BLOOD_MOON_CHANCE: u64 = 9;
const SOLAR_ECLIPSE_CHANCE: u64 = 20;
const SLIME_RAIN_CHANCE: u64 = 30;

const BLOOD_MOON_SALT: u64 = 0x243F_6A88_85A3_08D3;
const SOLAR_ECLIPSE_SALT: u64 = 0x1319_8A2E_0370_7344;
const SLIME_RAIN_SALT: u64 = 0xA409_3822_299F_31D0;

const WIND_STEP_PER_TICK: f32 = 0.05;

/// The eight vanilla moon phases in progression order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MoonPhase {
    /// Zero-indexed phase 0.
    #[default]
    Full = 0,
    /// Zero-indexed phase 1.
    WaningGibbous = 1,
    /// Zero-indexed phase 2.
    ThirdQuarter = 2,
    /// Zero-indexed phase 3.
    WaningCrescent = 3,
    /// Zero-indexed phase 4.
    New = 4,
    /// Zero-indexed phase 5.
    WaxingCrescent = 5,
    /// Zero-indexed phase 6.
    FirstQuarter = 6,
    /// Zero-indexed phase 7.
    WaxingGibbous = 7,
}

impl MoonPhase {
    /// Every moon phase in cycle order.
    pub const ALL: [Self; 8] = [
        Self::Full,
        Self::WaningGibbous,
        Self::ThirdQuarter,
        Self::WaningCrescent,
        Self::New,
        Self::WaxingCrescent,
        Self::FirstQuarter,
        Self::WaxingGibbous,
    ];

    /// Return the zero-based Terraria moon phase number.
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// Recover a phase from its zero-based number.
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Full),
            1 => Some(Self::WaningGibbous),
            2 => Some(Self::ThirdQuarter),
            3 => Some(Self::WaningCrescent),
            4 => Some(Self::New),
            5 => Some(Self::WaxingCrescent),
            6 => Some(Self::FirstQuarter),
            7 => Some(Self::WaxingGibbous),
            _ => None,
        }
    }

    /// Advance to the next phase, wrapping from waxing gibbous to full.
    pub const fn next(self) -> Self {
        match self {
            Self::Full => Self::WaningGibbous,
            Self::WaningGibbous => Self::ThirdQuarter,
            Self::ThirdQuarter => Self::WaningCrescent,
            Self::WaningCrescent => Self::New,
            Self::New => Self::WaxingCrescent,
            Self::WaxingCrescent => Self::FirstQuarter,
            Self::FirstQuarter => Self::WaxingGibbous,
            Self::WaxingGibbous => Self::Full,
        }
    }

    /// Whether this is the full moon phase.
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }
}

/// Vanilla invasion types tracked by the simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InvasionKind {
    /// No invasion is currently running.
    #[default]
    None,
    /// Goblin Army.
    GoblinArmy,
    /// Frost Legion.
    FrostLegion,
    /// Pirate Invasion.
    PirateInvasion,
    /// Martian Madness.
    MartianMadness,
}

impl InvasionKind {
    /// Every invasion kind, including [`InvasionKind::None`].
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::GoblinArmy,
        Self::FrostLegion,
        Self::PirateInvasion,
        Self::MartianMadness,
    ];

    /// Whether an invasion is active.
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Default number of kills required to clear an invasion.
    pub const fn default_size(self) -> u32 {
        match self {
            Self::None => 0,
            Self::GoblinArmy | Self::FrostLegion => 80,
            Self::PirateInvasion | Self::MartianMadness => 100,
        }
    }
}

/// Bit flags for the vanilla boss and progression milestones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BossProgression(u32);

impl BossProgression {
    /// King Slime has been defeated.
    pub const KING_SLIME: Self = Self(1 << 0);
    /// Eye of Cthulhu has been defeated.
    pub const EYE_OF_CTHULHU: Self = Self(1 << 1);
    /// The world's evil boss (Eater of Worlds or Brain of Cthulhu) has been defeated.
    pub const EVIL_BOSS: Self = Self(1 << 2);
    /// Queen Bee has been defeated.
    pub const QUEEN_BEE: Self = Self(1 << 3);
    /// Skeletron has been defeated.
    pub const SKELETRON: Self = Self(1 << 4);
    /// Deerclops has been defeated.
    pub const DEERCLOPS: Self = Self(1 << 5);
    /// Wall of Flesh has been defeated, activating Hardmode.
    pub const WALL_OF_FLESH: Self = Self(1 << 6);
    /// Alias for [`Self::WALL_OF_FLESH`] representing Hardmode activation.
    pub const HARDMODE: Self = Self::WALL_OF_FLESH;
    /// Queen Slime has been defeated.
    pub const QUEEN_SLIME: Self = Self(1 << 7);
    /// The Destroyer has been defeated.
    pub const DESTROYER: Self = Self(1 << 8);
    /// The Twins have been defeated.
    pub const TWINS: Self = Self(1 << 9);
    /// Skeletron Prime has been defeated.
    pub const SKELETRON_PRIME: Self = Self(1 << 10);
    /// Plantera has been defeated.
    pub const PLANTERA: Self = Self(1 << 11);
    /// Golem has been defeated.
    pub const GOLEM: Self = Self(1 << 12);
    /// Duke Fishron has been defeated.
    pub const DUKE_FISHRON: Self = Self(1 << 13);
    /// Empress of Light has been defeated.
    pub const EMPRESS_OF_LIGHT: Self = Self(1 << 14);
    /// Lunatic Cultist has been defeated.
    pub const LUNATIC_CULTIST: Self = Self(1 << 15);
    /// The Celestial Pillars have been defeated.
    pub const FOUR_PILLARS: Self = Self(1 << 16);
    /// Moon Lord has been defeated.
    pub const MOON_LORD: Self = Self(1 << 17);

    /// Any of the three mechanical Hardmode bosses.
    pub const MECHANICAL_BOSSES: Self = Self::DESTROYER
        .union(Self::TWINS)
        .union(Self::SKELETRON_PRIME);

    /// Every defined progression milestone.
    pub const ALL: Self = Self((1u32 << 18) - 1);

    /// No milestones completed.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Build a set from raw bits, rejecting bits outside [`Self::ALL`].
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !Self::ALL.0 == 0 {
            Some(Self(bits))
        } else {
            None
        }
    }

    /// Build a set from raw bits, ignoring unknown bits.
    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Return the raw bit representation.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether no milestones are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether all bits in `other` are set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether at least one bit in `other` is set.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Add all bits from `other`.
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Remove all bits from `other`.
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// Combine two progression sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether Hardmode has been activated by defeating the Wall of Flesh.
    pub const fn is_hardmode(self) -> bool {
        self.contains(Self::WALL_OF_FLESH)
    }

    /// Whether at least one mechanical boss has been defeated.
    pub const fn has_mechanical_boss(self) -> bool {
        self.intersects(Self::MECHANICAL_BOSSES)
    }
}

impl core::ops::BitOr for BossProgression {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl core::ops::BitOrAssign for BossProgression {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

/// Tick-updated weather state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherState {
    /// Remaining rain duration in ticks.
    pub rain_time: u32,
    /// Maximum rain intensity, in the range `0.0..=1.0`.
    pub max_rain: f32,
    /// Current wind speed.
    pub wind_speed_current: f32,
    /// Target wind speed that the current speed approaches.
    pub wind_speed_target: f32,
    /// Whether a sandstorm is active.
    pub sandstorm_active: bool,
    /// Whether a Slime Rain event is active.
    pub slime_rain_active: bool,
}

impl WeatherState {
    /// Neutral weather with no rain, no wind, and no storms.
    pub const fn new() -> Self {
        Self {
            rain_time: 0,
            max_rain: 0.0,
            wind_speed_current: 0.0,
            wind_speed_target: 0.0,
            sandstorm_active: false,
            slime_rain_active: false,
        }
    }

    /// Whether rain is currently falling.
    pub const fn is_raining(&self) -> bool {
        self.rain_time > 0
    }

    /// Start rain for `duration` ticks with intensity clamped to `0.0..=1.0`.
    pub fn set_rain(&mut self, duration: u32, max_rain: f32) {
        self.rain_time = duration;
        self.max_rain = max_rain.clamp(0.0, 1.0);
    }

    /// Set the wind speed target.
    pub fn set_wind(&mut self, target: f32) {
        self.wind_speed_target = target;
    }

    /// Enable or disable a sandstorm.
    pub fn set_sandstorm(&mut self, active: bool) {
        self.sandstorm_active = active;
    }
}

/// Deterministic world clock, weather, events, invasions, and progression.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldEvents {
    /// Whether it is currently daytime.
    pub day_time: bool,
    /// Ticks elapsed in the current day or night.
    pub time: f64,
    /// Number of dawn transitions completed.
    pub day_count: u64,
    /// Current moon phase.
    pub moon_phase: MoonPhase,
    /// Whether a Blood Moon is active.
    pub blood_moon: bool,
    /// Whether a Solar Eclipse is active.
    pub solar_eclipse: bool,
    /// Whether a Lantern Night is active or scheduled for the coming night.
    pub lantern_night: bool,
    /// Active invasion kind, or [`InvasionKind::None`].
    pub invasion: InvasionKind,
    /// Invasion kills recorded so far.
    pub invasion_progress: u32,
    /// Kills required to complete the active invasion.
    pub invasion_size: u32,
    /// Current weather state.
    pub weather: WeatherState,
    /// Completed boss and progression milestones.
    pub progression: BossProgression,
}

impl WorldEvents {
    /// Create a fresh world at dawn of day zero with a full moon.
    pub const fn new() -> Self {
        Self {
            day_time: true,
            time: 0.0,
            day_count: 0,
            moon_phase: MoonPhase::Full,
            blood_moon: false,
            solar_eclipse: false,
            lantern_night: false,
            invasion: InvasionKind::None,
            invasion_progress: 0,
            invasion_size: 0,
            weather: WeatherState::new(),
            progression: BossProgression::empty(),
        }
    }

    /// Whether a Blood Moon may naturally start.
    pub const fn can_naturally_trigger_blood_moon(&self) -> bool {
        !self.blood_moon && !self.solar_eclipse
    }

    /// Whether a Solar Eclipse may naturally start.
    ///
    /// Hardmode must be active and at least one mechanical boss must have been
    /// defeated.
    pub const fn can_naturally_trigger_solar_eclipse(&self) -> bool {
        !self.solar_eclipse
            && self.progression.is_hardmode()
            && self.progression.has_mechanical_boss()
    }

    /// Whether Slime Rain may naturally start.
    pub const fn can_naturally_trigger_slime_rain(&self) -> bool {
        self.day_time && !self.solar_eclipse && !self.weather.slime_rain_active
    }

    /// Advance the simulation by one tick.
    ///
    /// `time_rate` is the number of clock ticks to add; non-finite or
    /// non-positive rates leave the clock still while weather still preserves
    /// its current state. `rng_seed` deterministically selects natural event
    /// rolls at each dusk and dawn.
    pub fn tick(&mut self, time_rate: f64, rng_seed: u64) -> Vec<WorldEventNotice> {
        let mut notices = Vec::new();
        let elapsed_ticks = if time_rate.is_finite() && time_rate > 0.0 {
            (time_rate.min(f64::from(u32::MAX)) + 0.5) as u32
        } else {
            0
        };

        self.update_weather(elapsed_ticks, &mut notices);
        self.advance_clock(time_rate, rng_seed, &mut notices);
        self.check_invasion_completion(&mut notices);
        notices
    }

    /// Start an invasion with an explicit kill target.
    ///
    /// A `size` of zero selects [`InvasionKind::default_size`]. Passing
    /// [`InvasionKind::None`] is a no-op. Any active invasion is replaced.
    pub fn trigger_invasion(&mut self, kind: InvasionKind, size: u32) -> Vec<WorldEventNotice> {
        let mut notices = Vec::new();
        if !kind.is_active() {
            return notices;
        }
        let size = if size == 0 { kind.default_size() } else { size };
        self.invasion = kind;
        self.invasion_progress = 0;
        self.invasion_size = size;
        notices.push(WorldEventNotice::InvasionStarted { kind, size });
        notices
    }

    /// Record a single kill toward the active invasion.
    pub fn record_invasion_kill(&mut self) -> Vec<WorldEventNotice> {
        self.record_invasion_kills(1)
    }

    /// Record multiple kills toward the active invasion.
    pub fn record_invasion_kills(&mut self, kills: u32) -> Vec<WorldEventNotice> {
        let mut notices = Vec::new();
        if !self.invasion.is_active() || kills == 0 {
            return notices;
        }
        self.invasion_progress = self.invasion_progress.saturating_add(kills);
        notices.push(WorldEventNotice::InvasionProgress {
            kind: self.invasion,
            progress: self.invasion_progress,
            size: self.invasion_size,
        });
        self.check_invasion_completion(&mut notices);
        notices
    }

    /// Mark a boss or milestone as defeated.
    ///
    /// Defeating the Wall of Flesh activates Hardmode and schedules a Lantern
    /// Night for the coming night. Defeating any new boss milestone also
    /// schedules a Lantern Night.
    pub fn defeat_boss(&mut self, milestone: BossProgression) -> Vec<WorldEventNotice> {
        let mut notices = Vec::new();
        if milestone.is_empty() {
            return notices;
        }

        let already_defeated = self.progression.contains(milestone);
        let was_hardmode = self.progression.is_hardmode();
        self.progression.insert(milestone);

        if !already_defeated {
            notices.push(WorldEventNotice::BossDefeated { milestone });
        }
        if milestone.contains(BossProgression::WALL_OF_FLESH) && !was_hardmode {
            notices.push(WorldEventNotice::HardmodeActivated);
        }
        if !already_defeated {
            self.schedule_lantern_night(&mut notices);
        }
        notices
    }

    fn schedule_lantern_night(&mut self, notices: &mut Vec<WorldEventNotice>) {
        if !self.lantern_night {
            self.lantern_night = true;
            notices.push(WorldEventNotice::LanternNightScheduled);
        }
    }

    fn check_invasion_completion(&mut self, notices: &mut Vec<WorldEventNotice>) {
        if self.invasion.is_active()
            && self.invasion_size > 0
            && self.invasion_progress >= self.invasion_size
        {
            let kind = self.invasion;
            self.invasion = InvasionKind::None;
            self.invasion_progress = 0;
            self.invasion_size = 0;
            notices.push(WorldEventNotice::InvasionCompleted { kind });
            self.schedule_lantern_night(notices);
        }
    }

    fn update_weather(&mut self, elapsed_ticks: u32, notices: &mut Vec<WorldEventNotice>) {
        if elapsed_ticks == 0 {
            return;
        }
        if self.weather.rain_time > 0 {
            self.weather.rain_time = self.weather.rain_time.saturating_sub(elapsed_ticks);
            if self.weather.rain_time == 0 {
                self.weather.max_rain = 0.0;
                notices.push(WorldEventNotice::RainEnded);
            }
        }

        let max_step = WIND_STEP_PER_TICK * elapsed_ticks as f32;
        let delta = self.weather.wind_speed_target - self.weather.wind_speed_current;
        if delta > max_step {
            self.weather.wind_speed_current += max_step;
        } else if delta < -max_step {
            self.weather.wind_speed_current -= max_step;
        } else {
            self.weather.wind_speed_current = self.weather.wind_speed_target;
        }
    }

    fn advance_clock(
        &mut self,
        time_rate: f64,
        rng_seed: u64,
        notices: &mut Vec<WorldEventNotice>,
    ) {
        let mut remaining = if time_rate.is_finite() && time_rate > 0.0 {
            time_rate
        } else {
            0.0
        };

        loop {
            let phase_length = if self.day_time {
                DAY_LENGTH
            } else {
                NIGHT_LENGTH
            };
            if self.time >= phase_length {
                let excess = self.time - phase_length;
                self.time = 0.0;
                self.transition(rng_seed, notices);
                remaining += excess;
                if remaining <= 0.0 {
                    break;
                }
                continue;
            }

            let to_boundary = phase_length - self.time;
            if remaining < to_boundary {
                self.time += remaining;
                break;
            }

            remaining -= to_boundary;
            self.time = 0.0;
            self.transition(rng_seed, notices);
            if remaining <= 0.0 {
                break;
            }
        }
    }

    fn transition(&mut self, rng_seed: u64, notices: &mut Vec<WorldEventNotice>) {
        if self.day_time {
            self.begin_night(rng_seed, notices);
        } else {
            self.begin_day(rng_seed, notices);
        }
    }

    fn begin_night(&mut self, rng_seed: u64, notices: &mut Vec<WorldEventNotice>) {
        self.day_time = false;
        notices.push(WorldEventNotice::Dusk {
            day: self.day_count,
        });

        if self.solar_eclipse {
            self.solar_eclipse = false;
            notices.push(WorldEventNotice::SolarEclipseEnded);
        }
        if self.weather.slime_rain_active {
            self.weather.slime_rain_active = false;
            notices.push(WorldEventNotice::SlimeRainEnded);
        }

        if self.can_naturally_trigger_blood_moon()
            && deterministic_chance(rng_seed, self.day_count, BLOOD_MOON_SALT, BLOOD_MOON_CHANCE)
        {
            self.blood_moon = true;
            notices.push(WorldEventNotice::BloodMoonStarted);
        }
    }

    fn begin_day(&mut self, rng_seed: u64, notices: &mut Vec<WorldEventNotice>) {
        self.day_time = true;
        if self.blood_moon {
            self.blood_moon = false;
            notices.push(WorldEventNotice::BloodMoonEnded);
        }
        if self.lantern_night {
            self.lantern_night = false;
            notices.push(WorldEventNotice::LanternNightEnded);
        }

        self.day_count = self.day_count.wrapping_add(1);
        self.moon_phase = self.moon_phase.next();
        notices.push(WorldEventNotice::Dawn {
            day: self.day_count,
            moon_phase: self.moon_phase,
        });

        if self.can_naturally_trigger_solar_eclipse()
            && deterministic_chance(
                rng_seed,
                self.day_count,
                SOLAR_ECLIPSE_SALT,
                SOLAR_ECLIPSE_CHANCE,
            )
        {
            self.solar_eclipse = true;
            notices.push(WorldEventNotice::SolarEclipseStarted);
        }

        if self.can_naturally_trigger_slime_rain()
            && deterministic_chance(rng_seed, self.day_count, SLIME_RAIN_SALT, SLIME_RAIN_CHANCE)
        {
            self.weather.slime_rain_active = true;
            notices.push(WorldEventNotice::SlimeRainStarted);
        }
    }
}

impl Default for WorldEvents {
    fn default() -> Self {
        Self::new()
    }
}

/// Observable transitions emitted by a tick or a manual event update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorldEventNotice {
    /// Night began after the day elapsed.
    Dusk {
        /// Day count at dusk.
        day: u64,
    },
    /// Day began after the night elapsed.
    Dawn {
        /// Incremented day count.
        day: u64,
        /// Moon phase after advancing.
        moon_phase: MoonPhase,
    },
    /// A natural Blood Moon started at dusk.
    BloodMoonStarted,
    /// A Blood Moon ended at dawn.
    BloodMoonEnded,
    /// A natural Solar Eclipse started at dawn.
    SolarEclipseStarted,
    /// A Solar Eclipse ended at dusk.
    SolarEclipseEnded,
    /// Natural Slime Rain started at dawn.
    SlimeRainStarted,
    /// Slime Rain ended at dusk.
    SlimeRainEnded,
    /// Active rain ended.
    RainEnded,
    /// A Lantern Night was scheduled after a boss or invasion defeat.
    LanternNightScheduled,
    /// A Lantern Night ended at dawn.
    LanternNightEnded,
    /// An invasion started and replaced any previous invasion.
    InvasionStarted {
        /// Invasion type.
        kind: InvasionKind,
        /// Kills required to complete it.
        size: u32,
    },
    /// Invasion kill progress changed.
    InvasionProgress {
        /// Invasion type.
        kind: InvasionKind,
        /// Kills recorded so far.
        progress: u32,
        /// Kills required to complete it.
        size: u32,
    },
    /// An invasion reached its kill target.
    InvasionCompleted {
        /// Completed invasion type.
        kind: InvasionKind,
    },
    /// A boss or progression milestone was recorded for the first time.
    BossDefeated {
        /// Milestone bits that were newly recorded.
        milestone: BossProgression,
    },
    /// The Wall of Flesh activated Hardmode.
    HardmodeActivated,
}

fn splitmix64(mut state: u64) -> u64 {
    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
}

#[allow(clippy::manual_is_multiple_of)]
fn deterministic_chance(seed: u64, day: u64, salt: u64, sides: u64) -> bool {
    let mixed = splitmix64(seed ^ salt ^ splitmix64(day.wrapping_add(salt)));
    mixed % sides == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(left: f32, right: f32) -> bool {
        (left - right).abs() < 1e-6
    }

    fn find_blood_moon_seed() -> u64 {
        for seed in 0..10_000 {
            let mut world = WorldEvents::new();
            world.tick(DAY_LENGTH, seed);
            if world.blood_moon {
                return seed;
            }
        }
        panic!("no seed triggered a Blood Moon");
    }

    fn find_solar_eclipse_seed() -> u64 {
        for seed in 0..10_000 {
            let mut world = WorldEvents::new();
            world.defeat_boss(BossProgression::WALL_OF_FLESH);
            world.defeat_boss(BossProgression::DESTROYER);
            world.tick(FULL_DAY_LENGTH, seed);
            if world.solar_eclipse {
                return seed;
            }
        }
        panic!("no seed triggered a Solar Eclipse");
    }

    fn find_slime_rain_seed() -> u64 {
        for seed in 0..10_000 {
            let mut world = WorldEvents::new();
            world.tick(FULL_DAY_LENGTH, seed);
            if world.weather.slime_rain_active {
                return seed;
            }
        }
        panic!("no seed triggered Slime Rain");
    }

    #[test]
    fn full_day_and_night_cycle_transitions() {
        let mut world = WorldEvents::new();
        assert!(world.day_time);
        assert_eq!(world.day_count, 0);

        let notices = world.tick(DAY_LENGTH * 0.5, 0);
        assert!(notices.is_empty());
        assert!(world.day_time);
        assert!(world.time > 26_999.0 && world.time < 27_001.0);

        let notices = world.tick(DAY_LENGTH * 0.5, 0);
        assert!(notices.contains(&WorldEventNotice::Dusk { day: 0 }));
        assert!(!world.day_time);
        assert_eq!(world.time, 0.0);

        let notices = world.tick(NIGHT_LENGTH * 0.5, 0);
        assert!(notices.is_empty());
        assert!(!world.day_time);
        assert!(world.time > 16_199.0 && world.time < 16_201.0);

        let notices = world.tick(NIGHT_LENGTH * 0.5, 0);
        assert!(notices.contains(&WorldEventNotice::Dawn {
            day: 1,
            moon_phase: MoonPhase::WaningGibbous,
        }));
        assert!(world.day_time);
        assert_eq!(world.time, 0.0);
        assert_eq!(world.day_count, 1);
        assert_eq!(world.moon_phase, MoonPhase::WaningGibbous);
    }

    #[test]
    fn large_tick_crosses_multiple_boundaries() {
        let mut world = WorldEvents::new();
        let notices = world.tick(FULL_DAY_LENGTH * 3.0 + 100.0, 42);
        assert_eq!(world.day_count, 3);
        assert!(world.day_time);
        assert!((world.time - 100.0).abs() < 1e-9);
        let dusk_count = notices
            .iter()
            .filter(|notice| matches!(notice, WorldEventNotice::Dusk { .. }))
            .count();
        let dawn_count = notices
            .iter()
            .filter(|notice| matches!(notice, WorldEventNotice::Dawn { .. }))
            .count();
        assert_eq!(dusk_count, 3);
        assert_eq!(dawn_count, 3);
    }

    #[test]
    fn moon_phases_advance_once_per_dawn_and_wrap() {
        let mut world = WorldEvents::new();
        assert_eq!(world.moon_phase, MoonPhase::Full);

        let expected = [
            MoonPhase::WaningGibbous,
            MoonPhase::ThirdQuarter,
            MoonPhase::WaningCrescent,
            MoonPhase::New,
            MoonPhase::WaxingCrescent,
            MoonPhase::FirstQuarter,
            MoonPhase::WaxingGibbous,
            MoonPhase::Full,
        ];
        for (offset, phase) in expected.iter().enumerate() {
            world.tick(FULL_DAY_LENGTH, 7);
            assert_eq!(world.moon_phase, *phase);
            assert_eq!(world.day_count, offset as u64 + 1);
            assert_eq!(world.moon_phase.index(), (offset as u8 + 1) % 8);
        }
        assert_eq!(MoonPhase::Full.next(), MoonPhase::WaningGibbous);
        assert_eq!(MoonPhase::WaxingGibbous.next(), MoonPhase::Full);
        assert_eq!(MoonPhase::from_index(7), Some(MoonPhase::WaxingGibbous));
        assert_eq!(MoonPhase::from_index(8), None);
    }

    #[test]
    fn natural_blood_moon_starts_at_dusk_and_ends_at_dawn() {
        let seed = find_blood_moon_seed();
        let mut world = WorldEvents::new();
        let notices = world.tick(DAY_LENGTH, seed);
        assert!(world.blood_moon);
        assert!(!world.day_time);
        assert!(notices.contains(&WorldEventNotice::BloodMoonStarted));

        let notices = world.tick(NIGHT_LENGTH, seed);
        assert!(!world.blood_moon);
        assert!(world.day_time);
        assert!(notices.contains(&WorldEventNotice::BloodMoonEnded));
    }

    #[test]
    fn natural_slime_rain_starts_at_dawn_and_ends_at_dusk() {
        let seed = find_slime_rain_seed();
        let mut world = WorldEvents::new();
        let notices = world.tick(FULL_DAY_LENGTH, seed);
        assert!(world.weather.slime_rain_active);
        assert!(world.day_time);
        assert!(notices.contains(&WorldEventNotice::SlimeRainStarted));

        let notices = world.tick(DAY_LENGTH, seed);
        assert!(!world.weather.slime_rain_active);
        assert!(!world.day_time);
        assert!(notices.contains(&WorldEventNotice::SlimeRainEnded));
    }

    #[test]
    fn solar_eclipse_is_progression_gated() {
        let mut world = WorldEvents::new();
        for seed in 0..250 {
            let notices = world.tick(FULL_DAY_LENGTH, seed);
            assert!(!world.solar_eclipse);
            assert!(
                !notices
                    .iter()
                    .any(|notice| matches!(notice, WorldEventNotice::SolarEclipseStarted))
            );
        }

        world.defeat_boss(BossProgression::WALL_OF_FLESH);
        assert!(world.progression.is_hardmode());
        assert!(!world.progression.has_mechanical_boss());
        assert!(!world.can_naturally_trigger_solar_eclipse());
        for seed in 0..250 {
            let notices = world.tick(FULL_DAY_LENGTH, seed);
            assert!(!world.solar_eclipse);
            assert!(
                !notices
                    .iter()
                    .any(|notice| matches!(notice, WorldEventNotice::SolarEclipseStarted))
            );
        }

        world.defeat_boss(BossProgression::DESTROYER);
        assert!(world.can_naturally_trigger_solar_eclipse());
        let seed = find_solar_eclipse_seed();
        let mut world = WorldEvents::new();
        world.defeat_boss(BossProgression::WALL_OF_FLESH);
        world.defeat_boss(BossProgression::DESTROYER);
        let notices = world.tick(FULL_DAY_LENGTH, seed);
        assert!(world.solar_eclipse);
        assert!(world.day_time);
        assert!(notices.contains(&WorldEventNotice::SolarEclipseStarted));

        let notices = world.tick(DAY_LENGTH, seed);
        assert!(!world.solar_eclipse);
        assert!(!world.day_time);
        assert!(notices.contains(&WorldEventNotice::SolarEclipseEnded));
    }

    #[test]
    fn solar_eclipse_gate_accepts_any_mechanical_boss() {
        for boss in [
            BossProgression::DESTROYER,
            BossProgression::TWINS,
            BossProgression::SKELETRON_PRIME,
        ] {
            let progression = BossProgression::WALL_OF_FLESH | boss;
            assert!(!progression.is_empty());
            assert!(progression.is_hardmode());
            assert!(progression.has_mechanical_boss());

            let mut world = WorldEvents::new();
            world.progression = progression;
            assert!(world.can_naturally_trigger_solar_eclipse());
        }
        assert!(!BossProgression::WALL_OF_FLESH.has_mechanical_boss());
    }

    #[test]
    fn invasion_runs_until_kill_target_and_completes() {
        let mut world = WorldEvents::new();
        let notices = world.trigger_invasion(InvasionKind::GoblinArmy, 3);
        assert_eq!(
            notices,
            [WorldEventNotice::InvasionStarted {
                kind: InvasionKind::GoblinArmy,
                size: 3,
            }]
        );
        assert_eq!(world.invasion, InvasionKind::GoblinArmy);
        assert_eq!(world.invasion_size, 3);
        assert_eq!(world.invasion_progress, 0);

        let notices = world.record_invasion_kill();
        assert_eq!(
            notices,
            [WorldEventNotice::InvasionProgress {
                kind: InvasionKind::GoblinArmy,
                progress: 1,
                size: 3,
            }]
        );
        assert_eq!(world.invasion, InvasionKind::GoblinArmy);

        let _ = world.record_invasion_kill();
        assert_eq!(world.invasion_progress, 2);

        let notices = world.record_invasion_kill();
        assert_eq!(
            notices,
            [
                WorldEventNotice::InvasionProgress {
                    kind: InvasionKind::GoblinArmy,
                    progress: 3,
                    size: 3,
                },
                WorldEventNotice::InvasionCompleted {
                    kind: InvasionKind::GoblinArmy,
                },
                WorldEventNotice::LanternNightScheduled,
            ]
        );
        assert_eq!(world.invasion, InvasionKind::None);
        assert_eq!(world.invasion_progress, 0);
        assert_eq!(world.invasion_size, 0);
        assert!(world.lantern_night);

        let notices = world.record_invasion_kill();
        assert!(notices.is_empty());
    }

    #[test]
    fn invasion_default_size_and_tick_completion() {
        let mut world = WorldEvents::new();
        world.trigger_invasion(InvasionKind::PirateInvasion, 0);
        assert_eq!(
            world.invasion_size,
            InvasionKind::PirateInvasion.default_size()
        );
        assert_eq!(world.invasion_size, 100);
        let notices = world.record_invasion_kills(100);
        assert!(notices.contains(&WorldEventNotice::InvasionCompleted {
            kind: InvasionKind::PirateInvasion,
        }));

        world.trigger_invasion(InvasionKind::FrostLegion, 2);
        world.invasion_progress = 2;
        let notices = world.tick(1.0, 0);
        assert!(notices.contains(&WorldEventNotice::InvasionCompleted {
            kind: InvasionKind::FrostLegion,
        }));
        assert_eq!(world.invasion, InvasionKind::None);
    }

    #[test]
    fn wall_of_flesh_activates_hardmode_and_schedules_lantern_night() {
        let mut world = WorldEvents::new();
        assert!(!world.progression.is_hardmode());
        assert!(!world.lantern_night);

        let notices = world.defeat_boss(BossProgression::WALL_OF_FLESH);
        assert!(notices.contains(&WorldEventNotice::BossDefeated {
            milestone: BossProgression::WALL_OF_FLESH,
        }));
        assert!(notices.contains(&WorldEventNotice::HardmodeActivated));
        assert!(notices.contains(&WorldEventNotice::LanternNightScheduled));
        assert!(world.progression.is_hardmode());
        assert!(world.progression.contains(BossProgression::HARDMODE));
        assert!(world.lantern_night);

        let notices = world.defeat_boss(BossProgression::WALL_OF_FLESH);
        assert!(notices.is_empty());
        assert!(world.lantern_night);

        let notices = world.tick(FULL_DAY_LENGTH, 1);
        assert!(notices.contains(&WorldEventNotice::LanternNightEnded));
        assert!(!world.lantern_night);
    }

    #[test]
    fn progression_tracks_all_milestones() {
        let milestones = [
            BossProgression::KING_SLIME,
            BossProgression::EYE_OF_CTHULHU,
            BossProgression::EVIL_BOSS,
            BossProgression::QUEEN_BEE,
            BossProgression::SKELETRON,
            BossProgression::DEERCLOPS,
            BossProgression::WALL_OF_FLESH,
            BossProgression::QUEEN_SLIME,
            BossProgression::DESTROYER,
            BossProgression::TWINS,
            BossProgression::SKELETRON_PRIME,
            BossProgression::PLANTERA,
            BossProgression::GOLEM,
            BossProgression::DUKE_FISHRON,
            BossProgression::EMPRESS_OF_LIGHT,
            BossProgression::LUNATIC_CULTIST,
            BossProgression::FOUR_PILLARS,
            BossProgression::MOON_LORD,
        ];
        let mut world = WorldEvents::new();
        let mut expected_bits = 0;
        for (index, milestone) in milestones.iter().enumerate() {
            assert_eq!(milestone.bits(), 1 << index);
            expected_bits |= milestone.bits();
            world.defeat_boss(*milestone);
            assert!(world.progression.contains(*milestone));
        }
        assert_eq!(expected_bits, BossProgression::ALL.bits());
        assert_eq!(world.progression, BossProgression::ALL);
        assert_eq!(BossProgression::HARDMODE, BossProgression::WALL_OF_FLESH);
        assert_eq!(
            BossProgression::from_bits(BossProgression::ALL.bits()),
            Some(BossProgression::ALL)
        );
        assert_eq!(BossProgression::from_bits(1 << 18), None);
        assert!(BossProgression::KING_SLIME.contains(BossProgression::KING_SLIME));
        assert!(!BossProgression::KING_SLIME.contains(BossProgression::QUEEN_BEE));
        let mut combined = BossProgression::empty();
        combined |= BossProgression::TWINS;
        combined.insert(BossProgression::PLANTERA);
        assert!(combined.contains(BossProgression::TWINS | BossProgression::PLANTERA));
        combined.remove(BossProgression::TWINS);
        assert!(!combined.contains(BossProgression::TWINS));
        assert!(combined.contains(BossProgression::PLANTERA));
        assert_eq!(BossProgression::empty(), BossProgression::default());
    }

    #[test]
    fn weather_rain_and_wind_update_deterministically() {
        let mut world = WorldEvents::new();
        world.weather.set_rain(5, 2.0);
        assert_eq!(world.weather.rain_time, 5);
        assert!(approx_eq(world.weather.max_rain, 1.0));
        assert!(world.weather.is_raining());

        let notices = world.tick(4.0, 0);
        assert_eq!(world.weather.rain_time, 1);
        assert!(!notices.contains(&WorldEventNotice::RainEnded));

        let notices = world.tick(1.0, 0);
        assert_eq!(world.weather.rain_time, 0);
        assert_eq!(world.weather.max_rain, 0.0);
        assert!(!world.weather.is_raining());
        assert!(notices.contains(&WorldEventNotice::RainEnded));

        let mut left = WorldEvents::new();
        let mut right = WorldEvents::new();
        left.weather.set_wind(1.0);
        right.weather.set_wind(1.0);
        left.tick(1.0, 99);
        right.tick(1.0, 99);
        assert_eq!(left, right);
        assert!(approx_eq(
            left.weather.wind_speed_current,
            WIND_STEP_PER_TICK
        ));

        left.weather.set_sandstorm(true);
        left.tick(1.0, 99);
        assert!(left.weather.sandstorm_active);
    }

    #[test]
    fn nonpositive_time_rate_keeps_clock_still() {
        let mut world = WorldEvents::new();
        world.tick(-100.0, 5);
        assert_eq!(world.time, 0.0);
        world.tick(f64::NAN, 5);
        assert_eq!(world.time, 0.0);
        world.tick(f64::INFINITY, 5);
        assert_eq!(world.time, 0.0);
        assert!(world.day_time);
    }
}
