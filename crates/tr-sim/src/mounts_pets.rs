//! Vanilla mounts, minecarts, grappling hooks, wings, and pets simulation.
//!
//! This module is deterministic and headless. One call advances a state by
//! one or more 60 Hz ticks from explicit input and environment flags. No
//! clocks, I/O, rendering, or third-party dependencies are used.

use alloc::vec::Vec;

use crate::lighting::RgbLight;
use crate::physics::MoveInput;
use crate::tiles::TILE_SIZE_F32;
use tr_core::{IVec2, Vec2};

/// Sentinel flight-time value used by mounts with unlimited flight.
pub const INFINITE_FLIGHT_TICKS: u32 = u32::MAX;

/// Number of extra flight ticks granted per rocket-boot tier.
pub const ROCKET_BOOT_FLIGHT_TICKS_PER_LEVEL: u32 = 30;

/// Unicorn charge needed before ramming damage becomes active.
pub const CHARGE_RAM_THRESHOLD: f32 = 0.5;
const CHARGE_PER_TICK: f32 = 0.05;
const CHARGE_DECAY_PER_TICK: f32 = 0.1;
const WATER_JUMP_FACTOR: f32 = 0.75;
const WATER_FLOAT_ACCEL: f32 = 1.0;
const FLIGHT_VERTICAL_ACCEL: f32 = 0.8;
const WING_VERTICAL_ACCEL: f32 = 0.65;
const WING_GLIDE_ACCEL: f32 = 0.5;

const MINECART_SNAP_RATE: f32 = 0.5;
const MINECART_MAX_SNAP: f32 = 24.0;
const MINECART_ACCEL: f32 = 0.18;
const MINECART_FRICTION: f32 = 0.04;
const MINECART_BOOSTER_IMPULSE: f32 = 0.8;
const MINECART_BOOSTER_CAP_MULTIPLIER: f32 = 1.5;
const MINECART_BUMPER_RESTITUTION: f32 = 0.9;
const MINECART_JUMP_SPEED: f32 = 5.6;
const MINECART_GRAVITY: f32 = 0.4;
const MINECART_DETACH_TICKS: u16 = 12;
const MINECART_BUMPER_COOLDOWN: u16 = 12;
const MINECART_PLATE_COOLDOWN: u16 = 30;

fn sanitize_dt(dt_scale: f32) -> f32 {
    if dt_scale.is_finite() {
        dt_scale.clamp(0.0, 4.0)
    } else {
        0.0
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

fn floor_to_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn ceil_to_u32(value: f32) -> u32 {
    if !value.is_finite() || value <= 0.0 {
        return 0;
    }
    let truncated = value as u32;
    if (truncated as f32) < value {
        truncated.saturating_add(1)
    } else {
        truncated
    }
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

fn length(v: Vec2) -> f32 {
    sqrt_f32(v.length_squared())
}

fn normalized(v: Vec2) -> Option<Vec2> {
    let len = length(v);
    if !len.is_finite() || len <= 1.0e-5 {
        None
    } else {
        Some(v * (1.0 / len))
    }
}

fn tile_of(point: Vec2) -> IVec2 {
    IVec2::new(
        floor_to_i32(point.x / TILE_SIZE_F32),
        floor_to_i32(point.y / TILE_SIZE_F32),
    )
}

// ---------------------------------------------------------------------------
// Mounts
// ---------------------------------------------------------------------------

/// Broad movement archetype of a mount.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MountKind {
    /// Ground mount with normal running and jumping.
    #[default]
    Ground = 0,
    /// Ground mount with a high bounce jump.
    Jump = 1,
    /// Airborne or hovering mount.
    Flying = 2,
    /// Water-capable swimming mount.
    Swimming = 3,
    /// Mount that also swims through lava safely.
    Lava = 4,
    /// Rail-bound minecart mount.
    Minecart = 5,
}

/// Iconic vanilla mount identities covered by the simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MountId {
    /// Slime Mount: high bounce, water float, enemy stomp.
    #[default]
    Slime = 0,
    /// Bunny Mount.
    Bunny = 1,
    /// Unicorn Mount: charge acceleration and ramming damage.
    Unicorn = 2,
    /// Basilisk Mount.
    Basilisk = 3,
    /// Golf Cart mount.
    GolfCart = 4,
    /// Pogo Stick mount.
    PogoStick = 5,
    /// Flamingo mount.
    Flamingo = 6,
    /// Bee Mount: limited flight.
    Bee = 7,
    /// Cosmic Car Key UFO: infinite hover.
    Ufo = 8,
    /// Witch's Broom: fast infinite hover.
    WitchsBroom = 9,
    /// Black Spot pirate ship: infinite hover.
    PirateShip = 10,
    /// Shrimpy Truffle / Cute Fishron: water and rain boost.
    ShrimpyTruffle = 11,
    /// Turtle mount.
    Turtle = 12,
    /// Lava Shark mount: fast in water and lava, lava immune.
    LavaShark = 13,
    /// Wooden Minecart.
    WoodenMinecart = 14,
    /// Iron Minecart.
    IronMinecart = 15,
    /// Mechanical Cart.
    MechanicalCart = 16,
    /// Meowmere Minecart.
    MeowmereMinecart = 17,
}

impl MountId {
    /// Every mount in discriminant order.
    pub const ALL: [Self; 18] = [
        Self::Slime,
        Self::Bunny,
        Self::Unicorn,
        Self::Basilisk,
        Self::GolfCart,
        Self::PogoStick,
        Self::Flamingo,
        Self::Bee,
        Self::Ufo,
        Self::WitchsBroom,
        Self::PirateShip,
        Self::ShrimpyTruffle,
        Self::Turtle,
        Self::LavaShark,
        Self::WoodenMinecart,
        Self::IronMinecart,
        Self::MechanicalCart,
        Self::MeowmereMinecart,
    ];

    /// Archetype of this mount.
    pub const fn kind(self) -> MountKind {
        match self {
            Self::Slime | Self::Bunny | Self::PogoStick => MountKind::Jump,
            Self::Unicorn | Self::Basilisk | Self::GolfCart | Self::Flamingo => MountKind::Ground,
            Self::Bee | Self::Ufo | Self::WitchsBroom | Self::PirateShip | Self::ShrimpyTruffle => {
                MountKind::Flying
            }
            Self::Turtle => MountKind::Swimming,
            Self::LavaShark => MountKind::Lava,
            Self::WoodenMinecart
            | Self::IronMinecart
            | Self::MechanicalCart
            | Self::MeowmereMinecart => MountKind::Minecart,
        }
    }

    /// Immutable tuning data for this mount.
    pub fn spec(self) -> MountSpec {
        let mut spec = MountSpec::base(self, self.kind());
        match self {
            Self::Slime => {
                spec.max_run_speed = 3.0;
                spec.run_accel = 0.2;
                spec.jump_speed = 12.0;
                spec.height_boost = 18.0;
                spec.water_float = true;
                spec.stomp_bounce = true;
            }
            Self::Bunny => {
                spec.max_run_speed = 6.2;
                spec.run_accel = 0.3;
                spec.jump_speed = 10.0;
                spec.height_boost = 10.0;
            }
            Self::Unicorn => {
                spec.max_run_speed = 11.0;
                spec.run_accel = 0.25;
                spec.jump_speed = 7.2;
                spec.height_boost = 26.0;
                spec.ram_damage = 90;
                spec.charge_acceleration = 2.0;
                spec.charge_speed_multiplier = 1.25;
            }
            Self::Basilisk => {
                spec.max_run_speed = 8.2;
                spec.run_accel = 0.25;
                spec.jump_speed = 8.0;
                spec.height_boost = 22.0;
            }
            Self::GolfCart => {
                spec.max_run_speed = 5.0;
                spec.run_accel = 0.18;
                spec.jump_speed = 5.5;
                spec.height_boost = 12.0;
            }
            Self::PogoStick => {
                spec.max_run_speed = 7.0;
                spec.run_accel = 0.22;
                spec.jump_speed = 9.5;
                spec.height_boost = 6.0;
            }
            Self::Flamingo => {
                spec.max_run_speed = 6.2;
                spec.run_accel = 0.24;
                spec.jump_speed = 8.0;
                spec.height_boost = 24.0;
                spec.water_float = true;
            }
            Self::Bee => {
                spec.max_run_speed = 6.2;
                spec.run_accel = 0.25;
                spec.jump_speed = 5.5;
                spec.height_boost = 12.0;
                spec.max_flight_ticks = 240;
                spec.flight_ascent_speed = 5.0;
                spec.flight_descent_speed = 3.5;
                spec.flight_recharge_per_tick = 4;
            }
            Self::Ufo => {
                spec.max_run_speed = 8.2;
                spec.run_accel = 0.4;
                spec.jump_speed = 5.5;
                spec.height_boost = 22.0;
                spec.infinite_flight = true;
                spec.flight_ascent_speed = 5.5;
                spec.flight_descent_speed = 4.5;
                spec.flight_recharge_per_tick = 0;
            }
            Self::WitchsBroom => {
                spec.max_run_speed = 9.2;
                spec.run_accel = 0.45;
                spec.jump_speed = 5.5;
                spec.height_boost = 20.0;
                spec.infinite_flight = true;
                spec.flight_ascent_speed = 6.0;
                spec.flight_descent_speed = 5.0;
                spec.flight_recharge_per_tick = 0;
            }
            Self::PirateShip => {
                spec.max_run_speed = 7.2;
                spec.run_accel = 0.35;
                spec.jump_speed = 5.5;
                spec.height_boost = 22.0;
                spec.infinite_flight = true;
                spec.flight_ascent_speed = 5.0;
                spec.flight_descent_speed = 4.0;
                spec.flight_recharge_per_tick = 0;
            }
            Self::ShrimpyTruffle => {
                spec.max_run_speed = 6.6;
                spec.run_accel = 0.3;
                spec.jump_speed = 6.0;
                spec.height_boost = 16.0;
                spec.max_flight_ticks = 300;
                spec.flight_ascent_speed = 5.2;
                spec.flight_descent_speed = 4.0;
                spec.flight_recharge_per_tick = 6;
                spec.water_speed_multiplier = 2.0;
                spec.rain_speed_multiplier = 2.0;
                spec.water_damage_multiplier = 1.15;
                spec.rain_damage_multiplier = 1.15;
            }
            Self::Turtle => {
                spec.max_run_speed = 2.0;
                spec.run_accel = 0.15;
                spec.jump_speed = 5.0;
                spec.height_boost = 14.0;
                spec.water_speed_multiplier = 2.0;
                spec.water_float = true;
            }
            Self::LavaShark => {
                spec.max_run_speed = 4.0;
                spec.run_accel = 0.22;
                spec.jump_speed = 6.5;
                spec.height_boost = 20.0;
                spec.water_speed_multiplier = 2.5;
                spec.lava_speed_multiplier = 2.5;
                spec.lava_immune = true;
            }
            Self::WoodenMinecart => {
                spec.max_run_speed = 5.25;
                spec.run_accel = 0.18;
                spec.height_boost = 8.0;
            }
            Self::IronMinecart => {
                spec.max_run_speed = 6.25;
                spec.run_accel = 0.2;
                spec.height_boost = 9.0;
            }
            Self::MechanicalCart => {
                spec.max_run_speed = 7.5;
                spec.run_accel = 0.24;
                spec.height_boost = 10.0;
            }
            Self::MeowmereMinecart => {
                spec.max_run_speed = 8.0;
                spec.run_accel = 0.25;
                spec.height_boost = 10.0;
            }
        }
        spec
    }
}

/// Static tuning data for one mount.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MountSpec {
    /// Mount identity.
    pub id: MountId,
    /// Movement archetype.
    pub kind: MountKind,
    /// Maximum horizontal speed in pixels per tick before multipliers.
    pub max_run_speed: f32,
    /// Horizontal acceleration in pixels per tick squared.
    pub run_accel: f32,
    /// Initial upward jump speed in pixels per tick.
    pub jump_speed: f32,
    /// Multiplier applied to external gravity while mounted.
    pub gravity_scale: f32,
    /// Extra rider height in pixels.
    pub height_boost: f32,
    /// Maximum finite flight ticks. Zero for non-flying mounts.
    pub max_flight_ticks: u32,
    /// Whether flight is unlimited.
    pub infinite_flight: bool,
    /// Vertical ascent speed while flying.
    pub flight_ascent_speed: f32,
    /// Vertical descent speed while actively descending.
    pub flight_descent_speed: f32,
    /// Flight ticks restored per grounded tick.
    pub flight_recharge_per_tick: u32,
    /// Horizontal speed multiplier in water.
    pub water_speed_multiplier: f32,
    /// Horizontal speed multiplier in lava.
    pub lava_speed_multiplier: f32,
    /// Whether the mount floats on the water surface.
    pub water_float: bool,
    /// Whether the mount prevents lava damage.
    pub lava_immune: bool,
    /// Whether descending on an enemy bounces the mount upward.
    pub stomp_bounce: bool,
    /// Contact ramming damage when fully charging.
    pub ram_damage: i32,
    /// Acceleration multiplier while charging.
    pub charge_acceleration: f32,
    /// Speed multiplier at full charge.
    pub charge_speed_multiplier: f32,
    /// Horizontal speed multiplier in rain.
    pub rain_speed_multiplier: f32,
    /// Damage multiplier in rain.
    pub rain_damage_multiplier: f32,
    /// Damage multiplier in water.
    pub water_damage_multiplier: f32,
}

impl MountSpec {
    const fn base(id: MountId, kind: MountKind) -> Self {
        Self {
            id,
            kind,
            max_run_speed: 3.0,
            run_accel: 0.15,
            jump_speed: 5.8,
            gravity_scale: 1.0,
            height_boost: 12.0,
            max_flight_ticks: 0,
            infinite_flight: false,
            flight_ascent_speed: 4.5,
            flight_descent_speed: 4.0,
            flight_recharge_per_tick: 4,
            water_speed_multiplier: 1.0,
            lava_speed_multiplier: 1.0,
            water_float: false,
            lava_immune: false,
            stomp_bounce: false,
            ram_damage: 0,
            charge_acceleration: 1.0,
            charge_speed_multiplier: 1.0,
            rain_speed_multiplier: 1.0,
            rain_damage_multiplier: 1.0,
            water_damage_multiplier: 1.0,
        }
    }

    /// Whether this mount can fly at all.
    pub const fn can_fly(&self) -> bool {
        self.infinite_flight || self.max_flight_ticks > 0
    }
}

/// Mutable state of one active mount.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveMount {
    /// Mount identity.
    pub id: MountId,
    /// Current mount velocity in pixels per tick.
    pub velocity: Vec2,
    /// Target velocity computed by the last step.
    pub target_velocity: Vec2,
    /// Remaining flight ticks, or [`INFINITE_FLIGHT_TICKS`].
    pub flight_ticks: u32,
    /// Maximum flight ticks for this mount.
    pub max_flight_ticks: u32,
    /// Whether the mount is actively flying or hovering.
    pub flying: bool,
    /// Whether the mount is holding altitude.
    pub hovering: bool,
    /// Whether the mount is floating on water.
    pub floating: bool,
    /// Unicorn charge in `0.0..=1.0`.
    pub charge: f32,
    /// Whether the charge threshold is met.
    pub charging: bool,
    /// Whether ramming damage is active this tick.
    pub ramming: bool,
    /// Ramming damage active this tick, zero when not ramming.
    pub ram_damage: i32,
    /// Whether enemy stomp bounce is available this tick.
    pub stomp_bounce: bool,
    /// Extra rider height in pixels.
    pub height_boost: f32,
    /// Damage multiplier from mount environment effects.
    pub damage_multiplier: f32,
    /// Horizontal speed multiplier from mount environment effects.
    pub speed_multiplier: f32,
    /// Whether this mount is immune to lava.
    pub lava_immune: bool,
    /// Whether the mount was grounded on the last step.
    pub grounded: bool,
    /// Last non-zero facing direction.
    pub facing: i8,
    flight_drain_accumulator: f32,
}

impl Default for ActiveMount {
    fn default() -> Self {
        Self::new(MountId::Slime)
    }
}

impl ActiveMount {
    /// Create an active mount at rest with full flight time.
    pub fn new(id: MountId) -> Self {
        let spec = id.spec();
        let max_flight_ticks = if spec.infinite_flight {
            INFINITE_FLIGHT_TICKS
        } else {
            spec.max_flight_ticks
        };
        Self {
            id,
            velocity: Vec2::ZERO,
            target_velocity: Vec2::ZERO,
            flight_ticks: max_flight_ticks,
            max_flight_ticks,
            flying: false,
            hovering: false,
            floating: false,
            charge: 0.0,
            charging: false,
            ramming: false,
            ram_damage: 0,
            stomp_bounce: false,
            height_boost: spec.height_boost,
            damage_multiplier: 1.0,
            speed_multiplier: 1.0,
            lava_immune: spec.lava_immune,
            grounded: false,
            facing: 1,
            flight_drain_accumulator: 0.0,
        }
    }

    /// Static tuning data for this mount.
    pub fn spec(&self) -> MountSpec {
        self.id.spec()
    }

    /// Extra height contributed by the mount in pixels.
    pub fn height_boost(&self) -> f32 {
        self.height_boost
    }

    /// Apply the bounce from stomping an enemy.
    ///
    /// Returns the upward speed applied, or zero when the mount cannot stomp.
    pub fn stomp_enemy(&mut self) -> f32 {
        let spec = self.id.spec();
        if !spec.stomp_bounce {
            return 0.0;
        }
        let bounce = spec.jump_speed * 1.25;
        self.velocity.y = -bounce;
        self.target_velocity.y = -bounce;
        self.stomp_bounce = true;
        self.floating = false;
        bounce
    }

    /// Advance the mount by `dt_scale` ticks.
    #[allow(clippy::too_many_arguments)]
    pub fn step_mount(
        &mut self,
        input: MoveInput,
        in_water: bool,
        in_lava: bool,
        in_rain: bool,
        grounded: bool,
        dt_scale: f32,
    ) -> MountStep {
        let dt = sanitize_dt(dt_scale);
        let spec = self.id.spec();
        self.grounded = grounded;
        self.lava_immune = spec.lava_immune;

        let move_x = input.move_x.clamp(-1.0, 1.0);
        if move_x > 0.0 {
            self.facing = 1;
        } else if move_x < 0.0 {
            self.facing = -1;
        }

        // Environment speed and damage modifiers.
        let mut speed_multiplier = 1.0_f32;
        if in_water {
            speed_multiplier = speed_multiplier.max(spec.water_speed_multiplier);
        }
        if in_lava {
            speed_multiplier = speed_multiplier.max(spec.lava_speed_multiplier);
        }
        if in_rain {
            speed_multiplier = speed_multiplier.max(spec.rain_speed_multiplier);
        }
        let mut damage_multiplier = 1.0_f32;
        if in_water {
            damage_multiplier = damage_multiplier.max(spec.water_damage_multiplier);
        }
        if in_rain {
            damage_multiplier = damage_multiplier.max(spec.rain_damage_multiplier);
        }
        if in_lava && !spec.lava_immune {
            speed_multiplier *= 0.5;
        }
        let boost_active = self.id == MountId::ShrimpyTruffle && (in_water || in_rain);

        // Charge build-up for ramming mounts.
        let mut charge_active = false;
        if spec.ram_damage > 0 && spec.charge_acceleration > 1.0 {
            if grounded && move_x != 0.0 && !in_water && !in_lava {
                self.charge =
                    (self.charge + CHARGE_PER_TICK * spec.charge_acceleration * dt).clamp(0.0, 1.0);
            } else if self.charge > 0.0 {
                self.charge = (self.charge - CHARGE_DECAY_PER_TICK * dt).max(0.0);
            }
            charge_active = self.charge >= CHARGE_RAM_THRESHOLD;
        } else {
            self.charge = 0.0;
        }
        if charge_active {
            speed_multiplier *= 1.0 + (spec.charge_speed_multiplier - 1.0) * self.charge;
        }

        // Flight timer and vertical flight state.
        let mut flight_drained = 0u32;
        let mut flight_recharged = 0u32;
        let mut flying = false;
        let mut hovering = false;
        let mut target_y = 0.0_f32;
        let mut has_target_y = false;
        let mut jumped = false;
        let mut floating = false;

        if spec.infinite_flight {
            self.max_flight_ticks = INFINITE_FLIGHT_TICKS;
            self.flight_ticks = INFINITE_FLIGHT_TICKS;
            self.flight_drain_accumulator = 0.0;
        } else {
            self.max_flight_ticks = spec.max_flight_ticks;
            if grounded {
                self.flight_drain_accumulator = 0.0;
                if self.flight_ticks < self.max_flight_ticks
                    && dt > 0.0
                    && spec.flight_recharge_per_tick > 0
                {
                    let before = self.flight_ticks;
                    let amount = ceil_to_u32(spec.flight_recharge_per_tick as f32 * dt);
                    self.flight_ticks = (self.flight_ticks + amount).min(self.max_flight_ticks);
                    flight_recharged = self.flight_ticks - before;
                }
            } else if self.flight_ticks > self.max_flight_ticks {
                self.flight_ticks = self.max_flight_ticks;
            }
        }

        if spec.infinite_flight {
            if !grounded {
                flying = true;
                hovering = true;
                target_y = if input.jump {
                    -spec.flight_ascent_speed
                } else if input.down {
                    spec.flight_descent_speed
                } else {
                    0.0
                };
                has_target_y = true;
            }
        } else if spec.max_flight_ticks > 0 && !grounded && input.jump && self.flight_ticks > 0 {
            flying = true;
            target_y = -spec.flight_ascent_speed;
            has_target_y = true;

            self.flight_drain_accumulator += dt;
            let whole = floor_to_i32(self.flight_drain_accumulator).max(0) as u32;
            if whole > 0 {
                let drained = whole.min(self.flight_ticks);
                self.flight_ticks -= drained;
                flight_drained = drained;
                self.flight_drain_accumulator -= drained as f32;
            }
            if self.flight_ticks == 0 && flight_drained == 0 {
                flying = false;
                has_target_y = false;
            }
        }

        // Water surface float.
        if in_water && spec.water_float && !flying {
            floating = true;
            if input.jump_pressed {
                jumped = true;
                target_y = -spec.jump_speed * WATER_JUMP_FACTOR;
                has_target_y = true;
            } else {
                target_y = 0.0;
                has_target_y = true;
            }
        }

        // Ground jump for non-flying mounts.
        if !flying && !floating && spec.kind != MountKind::Flying {
            if grounded && input.jump_pressed {
                jumped = true;
                target_y = -spec.jump_speed;
                has_target_y = true;
            } else if grounded {
                target_y = 0.0;
                has_target_y = true;
            }
        }

        // Horizontal target velocity.
        let max_speed = spec.max_run_speed * speed_multiplier;
        let target_x = move_x * max_speed;
        self.target_velocity.x = target_x;
        let accel = spec.run_accel
            * if charge_active {
                spec.charge_acceleration
            } else {
                1.0
            };
        self.velocity.x = approach(self.velocity.x, target_x, accel * dt);
        if max_speed >= 0.0 && self.velocity.x.abs() > max_speed {
            self.velocity.x = self.velocity.x.signum() * max_speed;
        }

        // Vertical velocity.
        self.target_velocity.y = if has_target_y { target_y } else { 0.0 };
        if jumped {
            self.velocity.y = target_y;
        } else if flying || hovering {
            if target_y == 0.0 {
                self.velocity.y = 0.0;
            } else {
                self.velocity.y = approach(self.velocity.y, target_y, FLIGHT_VERTICAL_ACCEL * dt);
            }
        } else if floating {
            self.velocity.y = self.velocity.y.min(0.0);
            self.velocity.y = approach(self.velocity.y, 0.0, WATER_FLOAT_ACCEL * dt);
        } else if grounded && has_target_y {
            self.velocity.y = 0.0;
        }

        let charging = charge_active;
        let ramming = charge_active;
        let ram_damage = if ramming { spec.ram_damage } else { 0 };
        let stomp_bounce = spec.stomp_bounce && !grounded;

        self.flying = flying;
        self.hovering = hovering;
        self.floating = floating;
        self.charging = charging;
        self.ramming = ramming;
        self.ram_damage = ram_damage;
        self.stomp_bounce = stomp_bounce;
        self.height_boost = spec.height_boost;
        self.damage_multiplier = damage_multiplier;
        self.speed_multiplier = speed_multiplier;

        MountStep {
            target_velocity: self.target_velocity,
            velocity: self.velocity,
            flight_remaining: self.flight_ticks,
            max_flight_ticks: self.max_flight_ticks,
            flight_drained,
            flight_recharged,
            flying,
            hovering,
            floating,
            charge: self.charge,
            charging,
            stomp_bounce,
            ramming,
            ram_damage,
            height_boost: spec.height_boost,
            speed_multiplier,
            damage_multiplier,
            lava_immune: spec.lava_immune,
            boost_active,
            jumped,
        }
    }
}

/// Result snapshot of one [`ActiveMount::step_mount`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MountStep {
    /// Desired mount velocity for this tick.
    pub target_velocity: Vec2,
    /// Integrated mount velocity for this tick.
    pub velocity: Vec2,
    /// Remaining flight ticks.
    pub flight_remaining: u32,
    /// Maximum flight ticks.
    pub max_flight_ticks: u32,
    /// Flight ticks drained this step.
    pub flight_drained: u32,
    /// Flight ticks recharged this step.
    pub flight_recharged: u32,
    /// Whether the mount is flying.
    pub flying: bool,
    /// Whether the mount is hovering.
    pub hovering: bool,
    /// Whether the mount is floating on water.
    pub floating: bool,
    /// Current charge in `0.0..=1.0`.
    pub charge: f32,
    /// Whether charge is above the ram threshold.
    pub charging: bool,
    /// Whether stomp bounce is available.
    pub stomp_bounce: bool,
    /// Whether ramming damage is active.
    pub ramming: bool,
    /// Ramming damage active this step.
    pub ram_damage: i32,
    /// Extra rider height in pixels.
    pub height_boost: f32,
    /// Horizontal speed multiplier for this step.
    pub speed_multiplier: f32,
    /// Damage multiplier for this step.
    pub damage_multiplier: f32,
    /// Whether the mount is immune to lava.
    pub lava_immune: bool,
    /// Whether the water or rain speed/damage boost is active.
    pub boost_active: bool,
    /// Whether a jump or water hop started this step.
    pub jumped: bool,
}

// ---------------------------------------------------------------------------
// Minecart track physics
// ---------------------------------------------------------------------------

/// Track piece behavior encountered by a minecart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TrackKind {
    /// Standard flat or straight track.
    #[default]
    Flat = 0,
    /// Track ascending toward the right (`+x`, `-y`).
    AscendRight = 1,
    /// Track ascending toward the left (`-x`, `-y`).
    AscendLeft = 2,
    /// Booster pushing toward the right.
    BoosterRight = 3,
    /// Booster pushing toward the left.
    BoosterLeft = 4,
    /// Bumper reversing the minecart velocity.
    Bumper = 5,
    /// Pressure plate emitting a trigger event.
    PressurePlate = 6,
}

impl TrackKind {
    /// Canonical unit tangent for this track kind when left-to-right.
    pub fn canonical_tangent(self) -> Vec2 {
        match self {
            Self::AscendRight => {
                let inv = 1.0 / sqrt_f32(2.0);
                Vec2::new(inv, -inv)
            }
            Self::AscendLeft => {
                let inv = 1.0 / sqrt_f32(2.0);
                Vec2::new(inv, inv)
            }
            _ => Vec2::new(1.0, 0.0),
        }
    }
}

/// One track sample returned by a [`TrackQuery`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackSample {
    /// Behavior of the track at the sample point.
    pub kind: TrackKind,
    /// Closest point on the track centerline.
    pub position: Vec2,
    /// Unit tangent along the track in increasing parameter direction.
    pub tangent: Vec2,
}

/// A query source for minecart track geometry.
pub trait TrackQuery {
    /// Return the nearest track sample within snapping distance.
    fn sample_track(&self, position: Vec2) -> Option<TrackSample>;
}

impl<F> TrackQuery for F
where
    F: Fn(Vec2) -> Option<TrackSample>,
{
    fn sample_track(&self, position: Vec2) -> Option<TrackSample> {
        self(position)
    }
}

/// A straight track segment between two pixel positions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackSegment {
    /// Starting point in pixels.
    pub start: Vec2,
    /// Ending point in pixels.
    pub end: Vec2,
    /// Track behavior along this segment.
    pub kind: TrackKind,
}

impl TrackSegment {
    /// Construct a segment.
    pub const fn new(start: Vec2, end: Vec2, kind: TrackKind) -> Self {
        Self { start, end, kind }
    }

    fn sample(&self, position: Vec2) -> Option<(TrackSample, f32)> {
        let delta = self.end - self.start;
        let len_sq = delta.length_squared();
        let (point, tangent) = if len_sq <= 1.0e-6 {
            let tangent = self.kind.canonical_tangent();
            (self.start, tangent)
        } else {
            let raw_t = (position - self.start).dot(delta) / len_sq;
            let seg_len = length(delta);
            let overshoot = if raw_t < 0.0 {
                -raw_t * seg_len
            } else if raw_t > 1.0 {
                (raw_t - 1.0) * seg_len
            } else {
                0.0
            };
            if overshoot > 2.0 {
                return None;
            }
            let t = raw_t.clamp(0.0, 1.0);
            let point = self.start + delta * t;
            let tangent = normalized(delta).unwrap_or_else(|| self.kind.canonical_tangent());
            (point, tangent)
        };
        let distance = length(position - point);
        Some((
            TrackSample {
                kind: self.kind,
                position: point,
                tangent,
            },
            distance,
        ))
    }
}

/// A collection of straight minecart track segments.
#[derive(Clone, Debug, PartialEq)]
pub struct MinecartTrack {
    /// Segments considered by the track query.
    pub segments: Vec<TrackSegment>,
    /// Maximum distance in pixels at which a cart can remain on track.
    pub snap_distance: f32,
}

impl Default for MinecartTrack {
    fn default() -> Self {
        Self::new()
    }
}

impl MinecartTrack {
    /// Create an empty track with a 24-pixel snap radius (1.5 tiles).
    pub fn new() -> Self {
        Self {
            segments: Vec::new(),
            snap_distance: MINECART_MAX_SNAP,
        }
    }

    /// Add a segment and return this track for chaining.
    pub fn add_segment(&mut self, start: Vec2, end: Vec2, kind: TrackKind) -> &mut Self {
        self.segments.push(TrackSegment::new(start, end, kind));
        self
    }

    /// Add a horizontal segment at `y` from `start_x` to `end_x`.
    pub fn add_flat(&mut self, start_x: f32, end_x: f32, y: f32, kind: TrackKind) -> &mut Self {
        self.add_segment(Vec2::new(start_x, y), Vec2::new(end_x, y), kind)
    }
}

impl TrackQuery for MinecartTrack {
    fn sample_track(&self, position: Vec2) -> Option<TrackSample> {
        let mut best: Option<(TrackSample, f32)> = None;
        for segment in &self.segments {
            let Some((sample, distance)) = segment.sample(position) else {
                continue;
            };
            if distance > self.snap_distance {
                continue;
            }
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((sample, distance));
            }
        }
        best.map(|(sample, _)| sample)
    }
}

/// Mutable state for one player riding a minecart.
#[derive(Clone, Debug, PartialEq)]
pub struct MinecartState {
    /// Cart position in pixels along the track.
    pub position: Vec2,
    /// Cart velocity in pixels per tick.
    pub velocity: Vec2,
    /// Whether the cart is currently snapped to track.
    pub on_track: bool,
    /// Whether the cart is airborne after a jump.
    pub jumping: bool,
    /// Remaining ticks before track snapping is allowed again.
    pub detach_ticks: u16,
    /// Remaining pressure plate cooldown ticks.
    pub pressure_plate_cooldown: u16,
    /// Remaining bumper cooldown ticks.
    pub bumper_cooldown: u16,
    /// Last non-zero facing direction.
    pub facing: i8,
    /// Maximum horizontal speed in pixels per tick.
    pub max_speed: f32,
    /// Acceleration in pixels per tick squared.
    pub acceleration: f32,
    /// Rolling friction in pixels per tick squared.
    pub friction: f32,
}

impl Default for MinecartState {
    fn default() -> Self {
        Self::new(Vec2::ZERO)
    }
}

impl MinecartState {
    /// Create an idle minecart at `position`.
    pub fn new(position: Vec2) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            on_track: false,
            jumping: false,
            detach_ticks: 0,
            pressure_plate_cooldown: 0,
            bumper_cooldown: 0,
            facing: 1,
            max_speed: 8.0,
            acceleration: MINECART_ACCEL,
            friction: MINECART_FRICTION,
        }
    }

    /// Current signed speed along `direction`.
    pub fn speed_along(&self, direction: Vec2) -> f32 {
        self.velocity.dot(direction)
    }

    /// Advance the minecart by `dt_scale` ticks against a track query.
    pub fn step_minecart<Q: TrackQuery>(
        &mut self,
        input: MoveInput,
        track: &Q,
        dt_scale: f32,
    ) -> MinecartStep {
        let dt = sanitize_dt(dt_scale);
        let move_x = input.move_x.clamp(-1.0, 1.0);
        if move_x > 0.0 {
            self.facing = 1;
        } else if move_x < 0.0 {
            self.facing = -1;
        }
        self.pressure_plate_cooldown = self.pressure_plate_cooldown.saturating_sub(1);
        self.bumper_cooldown = self.bumper_cooldown.saturating_sub(1);

        let mut events = MinecartStep {
            on_track: self.on_track,
            speed: 0.0,
            ..MinecartStep::default()
        };

        // Jump-off from an active track.
        if input.jump_pressed && self.on_track && self.detach_ticks == 0 {
            let tangent = track
                .sample_track(self.position)
                .map_or(Vec2::new(1.0, 0.0), |sample| sample.tangent);
            let along = self.velocity.dot(tangent);
            self.velocity = tangent * along + Vec2::new(0.0, -MINECART_JUMP_SPEED);
            self.on_track = false;
            self.jumping = true;
            self.detach_ticks = MINECART_DETACH_TICKS;
            self.position = self.position + self.velocity * dt;
            events.on_track = false;
            events.jumped_off = true;
            events.speed = along;
            return events;
        }

        if self.detach_ticks > 0 || self.jumping {
            self.detach_ticks = self.detach_ticks.saturating_sub(1);
            self.step_airborne(dt);
            events.on_track = self.on_track;
            events.speed = self.velocity.x;
            if self.detach_ticks == 0 && self.jumping && track.sample_track(self.position).is_some()
            {
                self.jumping = false;
            }
            return events;
        }

        let Some(sample) = track.sample_track(self.position) else {
            if self.on_track {
                events.derailed = true;
            }
            self.on_track = false;
            self.jumping = false;
            self.step_airborne(dt);
            events.on_track = false;
            events.speed = self.velocity.dot(Vec2::new(1.0, 0.0));
            return events;
        };

        self.on_track = true;
        self.jumping = false;
        let tangent = normalized(sample.tangent).unwrap_or(Vec2::new(1.0, 0.0));
        let mut along = self.velocity.dot(tangent);

        if move_x != 0.0 {
            let target = move_x * self.max_speed;
            along = approach(along, target, self.acceleration * dt);
        } else {
            along = approach(along, 0.0, self.friction * dt);
        }

        match sample.kind {
            TrackKind::BoosterRight | TrackKind::BoosterLeft => {
                let world_dir = if sample.kind == TrackKind::BoosterRight {
                    1.0
                } else {
                    -1.0
                };
                let along_sign = if tangent.x * world_dir >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let cap = self.max_speed * MINECART_BOOSTER_CAP_MULTIPLIER;
                along = (along + along_sign * MINECART_BOOSTER_IMPULSE * dt).clamp(-cap, cap);
                events.booster_activated = true;
            }
            TrackKind::Bumper => {
                if self.bumper_cooldown == 0 && along.abs() > 1.0e-4 {
                    along = -along * MINECART_BUMPER_RESTITUTION;
                    self.bumper_cooldown = MINECART_BUMPER_COOLDOWN;
                    events.bumper_hit = true;
                }
            }
            TrackKind::PressurePlate => {
                if self.pressure_plate_cooldown == 0 {
                    self.pressure_plate_cooldown = MINECART_PLATE_COOLDOWN;
                    events.pressure_plate = true;
                }
            }
            TrackKind::Flat | TrackKind::AscendRight | TrackKind::AscendLeft => {}
        }

        self.velocity = tangent * along;
        self.position = self.position + self.velocity * dt;

        // Smoothly snap to the new track sample.
        if let Some(next) = track.sample_track(self.position) {
            let snap = next.position - self.position;
            let blend = (MINECART_SNAP_RATE * dt).clamp(0.0, 1.0);
            self.position = self.position + snap * blend;
            let next_tangent = normalized(next.tangent).unwrap_or(Vec2::new(1.0, 0.0));
            let snapped_along = self.velocity.dot(next_tangent);
            self.velocity = next_tangent * snapped_along;
        } else {
            self.on_track = false;
            events.derailed = true;
        }

        events.on_track = self.on_track;
        events.speed = self.velocity.dot(tangent);
        events
    }

    fn step_airborne(&mut self, dt: f32) {
        self.velocity.y += MINECART_GRAVITY * dt;
        self.position = self.position + self.velocity * dt;
    }
}

/// Result snapshot of one [`MinecartState::step_minecart`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinecartStep {
    /// Whether the cart is on track after the step.
    pub on_track: bool,
    /// Signed speed along the current track tangent.
    pub speed: f32,
    /// Whether a booster accelerated the cart.
    pub booster_activated: bool,
    /// Whether a bumper reversed the cart velocity.
    pub bumper_hit: bool,
    /// Whether a pressure plate fired.
    pub pressure_plate: bool,
    /// Whether the player jumped off the track.
    pub jumped_off: bool,
    /// Whether the cart left the track.
    pub derailed: bool,
}

// ---------------------------------------------------------------------------
// Grappling hooks
// ---------------------------------------------------------------------------

/// Vanilla grappling hook identities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HookKind {
    /// Single Grappling Hook.
    #[default]
    GrapplingHook = 0,
    /// Diamond Hook, single long-range hook.
    DiamondHook = 1,
    /// Web Slinger, eight simultaneous arms.
    WebSlinger = 2,
    /// Dual Hook, two arms.
    DualHook = 3,
    /// Lunar Hook, four arms.
    LunarHook = 4,
    /// Static Hook.
    StaticHook = 5,
    /// Anti-Gravity Hook.
    AntiGravityHook = 6,
}

impl HookKind {
    /// Every supported hook.
    pub const ALL: [Self; 7] = [
        Self::GrapplingHook,
        Self::DiamondHook,
        Self::WebSlinger,
        Self::DualHook,
        Self::LunarHook,
        Self::StaticHook,
        Self::AntiGravityHook,
    ];

    /// Static tuning data for this hook.
    pub fn spec(self) -> HookSpec {
        match self {
            Self::GrapplingHook => HookSpec {
                kind: self,
                max_arms: 1,
                max_range: 300.0,
                launch_speed: 15.0,
                retract_speed: 14.0,
                pull_speed: 6.0,
                static_hook: false,
                anti_gravity: false,
            },
            Self::DiamondHook => HookSpec {
                kind: self,
                max_arms: 1,
                max_range: 480.0,
                launch_speed: 18.0,
                retract_speed: 16.0,
                pull_speed: 7.0,
                static_hook: false,
                anti_gravity: false,
            },
            Self::WebSlinger => HookSpec {
                kind: self,
                max_arms: 8,
                max_range: 300.0,
                launch_speed: 15.0,
                retract_speed: 14.0,
                pull_speed: 5.0,
                static_hook: false,
                anti_gravity: false,
            },
            Self::DualHook => HookSpec {
                kind: self,
                max_arms: 2,
                max_range: 360.0,
                launch_speed: 15.0,
                retract_speed: 14.0,
                pull_speed: 5.5,
                static_hook: false,
                anti_gravity: false,
            },
            Self::LunarHook => HookSpec {
                kind: self,
                max_arms: 4,
                max_range: 420.0,
                launch_speed: 17.0,
                retract_speed: 15.0,
                pull_speed: 6.5,
                static_hook: false,
                anti_gravity: false,
            },
            Self::StaticHook => HookSpec {
                kind: self,
                max_arms: 1,
                max_range: 400.0,
                launch_speed: 15.0,
                retract_speed: 14.0,
                pull_speed: 4.0,
                static_hook: true,
                anti_gravity: false,
            },
            Self::AntiGravityHook => HookSpec {
                kind: self,
                max_arms: 1,
                max_range: 400.0,
                launch_speed: 16.0,
                retract_speed: 14.0,
                pull_speed: 5.0,
                static_hook: false,
                anti_gravity: true,
            },
        }
    }
}

/// Static tuning data for one grappling hook.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HookSpec {
    /// Hook identity.
    pub kind: HookKind,
    /// Maximum simultaneous arms.
    pub max_arms: u8,
    /// Maximum reach from the player in pixels.
    pub max_range: f32,
    /// Launch speed in pixels per tick.
    pub launch_speed: f32,
    /// Retraction speed in pixels per tick.
    pub retract_speed: f32,
    /// Pull speed cap in pixels per tick.
    pub pull_speed: f32,
    /// Whether the hook anchors statically.
    pub static_hook: bool,
    /// Whether the hook ignores gravity while pulling.
    pub anti_gravity: bool,
}

impl HookSpec {
    /// Construct a custom hook specification.
    pub const fn new(kind: HookKind, max_arms: u8, max_range: f32) -> Self {
        Self {
            kind,
            max_arms,
            max_range,
            launch_speed: 15.0,
            retract_speed: 14.0,
            pull_speed: 6.0,
            static_hook: false,
            anti_gravity: false,
        }
    }
}

/// Lifecycle state of one grappling hook arm.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum HookArmState {
    /// Flying toward its aim direction.
    #[default]
    Flying,
    /// Latched onto a solid tile at a pixel point.
    Latched(Vec2),
    /// Returning to the player.
    Retracting,
}

/// One launched grappling hook arm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HookArm {
    /// Current arm lifecycle state.
    pub state: HookArmState,
    /// Current tip position in pixels.
    pub position: Vec2,
    /// Launch origin in pixels.
    pub origin: Vec2,
    /// Launch velocity in pixels per tick while flying.
    pub velocity: Vec2,
    /// Distance traveled since launch.
    pub range_used: f32,
}

impl HookArm {
    fn new(origin: Vec2, velocity: Vec2) -> Self {
        Self {
            state: HookArmState::Flying,
            position: origin,
            origin,
            velocity,
            range_used: 0.0,
        }
    }
}

/// All grappling arms and ticks for one player.
#[derive(Clone, Debug, PartialEq)]
pub struct GrappleState {
    /// Hook specification.
    pub spec: HookSpec,
    /// Active arms in launch order.
    pub arms: Vec<HookArm>,
    /// Ticks advanced since creation.
    pub ticks: u64,
}

impl Default for GrappleState {
    fn default() -> Self {
        Self::new(HookKind::GrapplingHook)
    }
}

impl GrappleState {
    /// Create a grapple state for one hook kind.
    pub fn new(kind: HookKind) -> Self {
        Self {
            spec: kind.spec(),
            arms: Vec::new(),
            ticks: 0,
        }
    }

    /// Create a grapple state from a custom specification.
    pub fn with_spec(spec: HookSpec) -> Self {
        Self {
            spec,
            arms: Vec::new(),
            ticks: 0,
        }
    }

    /// Launch a hook arm in `aim_direction` from `player_pos`.
    ///
    /// Returns the new arm index, or `None` when the direction is zero or all
    /// arm slots are occupied.
    pub fn launch_hook(&mut self, player_pos: Vec2, aim_direction: Vec2) -> Option<usize> {
        if self.arms.len() >= usize::from(self.spec.max_arms) {
            return None;
        }
        let direction = normalized(aim_direction)?;
        let arm = HookArm::new(player_pos, direction * self.spec.launch_speed);
        self.arms.push(arm);
        Some(self.arms.len() - 1)
    }

    /// Number of latched arms.
    pub fn latched_count(&self) -> usize {
        self.arms
            .iter()
            .filter(|arm| matches!(arm.state, HookArmState::Latched(_)))
            .count()
    }

    /// Centroid of every latched arm in pixel coordinates.
    pub fn latched_centroid(&self) -> Option<Vec2> {
        let mut count = 0u32;
        let mut sum = Vec2::ZERO;
        for arm in &self.arms {
            if let HookArmState::Latched(point) = arm.state {
                sum = sum + point;
                count += 1;
            }
        }
        if count == 0 {
            None
        } else {
            Some(sum * (1.0 / count as f32))
        }
    }

    /// Pull vector from `player_pos` toward the latched centroid.
    ///
    /// The vector points toward the centroid and its magnitude is capped by
    /// the hook's pull speed. It is zero when no arm is latched.
    pub fn pull_vector(&self, player_pos: Vec2) -> Vec2 {
        let Some(centroid) = self.latched_centroid() else {
            return Vec2::ZERO;
        };
        let delta = centroid - player_pos;
        let distance = length(delta);
        if distance <= 1.0e-4 {
            return Vec2::ZERO;
        }
        let magnitude = distance.min(self.spec.pull_speed);
        delta * (magnitude / distance)
    }

    /// Release all flying or latched arms into retraction.
    ///
    /// Returns whether any arm changed state.
    pub fn release_on_jump(&mut self, jump_pressed: bool) -> bool {
        if !jump_pressed {
            return false;
        }
        let mut changed = false;
        for arm in &mut self.arms {
            if !matches!(arm.state, HookArmState::Retracting) {
                arm.state = HookArmState::Retracting;
                changed = true;
            }
        }
        changed
    }

    /// Advance every hook arm by one tick.
    pub fn step_grapple<F>(&mut self, player_pos: Vec2, tile_is_solid: F) -> GrappleStep
    where
        F: Fn(IVec2) -> bool,
    {
        self.ticks = self.ticks.wrapping_add(1);
        let mut just_latched = 0usize;
        let mut retracted_arms = 0usize;
        let mut keep = Vec::with_capacity(self.arms.len());

        for arm in &mut self.arms {
            let mut finished = false;
            match arm.state {
                HookArmState::Flying => {
                    let from = arm.position;
                    let speed = length(arm.velocity);
                    let remaining_range = (self.spec.max_range - arm.range_used).max(0.0);
                    let travel = speed.min(remaining_range);
                    let direction = normalized(arm.velocity).unwrap_or(Vec2::ZERO);
                    if travel <= 0.0 {
                        arm.state = HookArmState::Retracting;
                        keep.push(*arm);
                        continue;
                    }
                    let to = from + direction * travel;
                    if let Some(contact) = first_solid_contact(from, to, direction, &tile_is_solid)
                    {
                        arm.position = contact;
                        arm.state = HookArmState::Latched(contact);
                        arm.range_used += length(contact - from);
                        just_latched += 1;
                    } else {
                        arm.position = to;
                        arm.range_used += travel;
                        if arm.range_used >= self.spec.max_range - 1.0e-3 {
                            arm.state = HookArmState::Retracting;
                        }
                    }
                    keep.push(*arm);
                }
                HookArmState::Latched(point) => {
                    arm.position = point;
                    let distance = length(point - player_pos);
                    if distance > self.spec.max_range + 1.0e-3 {
                        arm.state = HookArmState::Retracting;
                    }
                    keep.push(*arm);
                }
                HookArmState::Retracting => {
                    let delta = player_pos - arm.position;
                    let distance = length(delta);
                    if distance <= self.spec.retract_speed.max(4.0) {
                        arm.position = player_pos;
                        finished = true;
                    } else {
                        arm.position = arm.position + delta * (self.spec.retract_speed / distance);
                        keep.push(*arm);
                    }
                    if finished {
                        retracted_arms += 1;
                    }
                }
            }
        }
        self.arms = keep;

        let centroid = self.latched_centroid();
        let pull = self.pull_vector(player_pos);
        GrappleStep {
            active_arms: self.arms.len(),
            latched_arms: self.latched_count(),
            just_latched,
            retracted_arms,
            centroid,
            pull,
        }
    }
}

fn first_solid_contact<F>(from: Vec2, to: Vec2, direction: Vec2, tile_is_solid: &F) -> Option<Vec2>
where
    F: Fn(IVec2) -> bool,
{
    let delta = to - from;
    let distance = length(delta);
    if distance <= 0.0 {
        return None;
    }
    let step_dir = normalized(delta).unwrap_or(direction);
    let steps = ceil_to_u32(distance.max(1.0));
    for step in 1..=steps {
        let traveled = (step as f32).min(distance);
        let point = from + step_dir * traveled;
        if tile_is_solid(tile_of(point)) {
            let safe = (traveled - 0.5).max(0.0);
            return Some(from + step_dir * safe);
        }
    }
    None
}

/// Result snapshot of one [`GrappleState::step_grapple`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GrappleStep {
    /// Number of active arms after the step.
    pub active_arms: usize,
    /// Number of latched arms after the step.
    pub latched_arms: usize,
    /// Arms that latched during this step.
    pub just_latched: usize,
    /// Arms that finished retracting during this step.
    pub retracted_arms: usize,
    /// Latched centroid, if any.
    pub centroid: Option<Vec2>,
    /// Pull vector toward the latched centroid.
    pub pull: Vec2,
}

// ---------------------------------------------------------------------------
// Wings and rocket boots
// ---------------------------------------------------------------------------

/// Static tuning data for a pair of wings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WingSpec {
    /// Vanilla flight duration in ticks.
    pub flight_time_ticks: u32,
    /// Maximum upward speed while ascending.
    pub max_ascent_speed: f32,
    /// Horizontal speed multiplier while flying or gliding.
    pub horizontal_speed_multiplier: f32,
    /// Terminal fall speed cap during a slow-fall glide.
    pub slow_fall_speed: f32,
    /// Whether holding Down+Jump enters a fixed-altitude hover.
    pub hover_mode: bool,
    /// Horizontal speed multiplier during hover.
    pub hover_horizontal_multiplier: f32,
}

impl WingSpec {
    /// Basic wooden wings with no hover ability.
    pub const BASIC_WINGS: Self = Self {
        flight_time_ticks: 60,
        max_ascent_speed: 4.8,
        horizontal_speed_multiplier: 1.05,
        slow_fall_speed: 1.6,
        hover_mode: false,
        hover_horizontal_multiplier: 1.05,
    };

    /// Hoverboard wings: rapid horizontal hover, zero vertical drop.
    pub const HOVERBOARD: Self = Self {
        flight_time_ticks: 140,
        max_ascent_speed: 5.2,
        horizontal_speed_multiplier: 1.2,
        slow_fall_speed: 1.5,
        hover_mode: true,
        hover_horizontal_multiplier: 2.4,
    };

    /// Betsy's Wings: hover-capable with strong flight time.
    pub const BETYS_WINGS: Self = Self {
        flight_time_ticks: 150,
        max_ascent_speed: 5.4,
        horizontal_speed_multiplier: 1.25,
        slow_fall_speed: 1.4,
        hover_mode: true,
        hover_horizontal_multiplier: 2.2,
    };

    /// Celestial Starboard: long flight and fast hover.
    pub const CELESTIAL_STARBOARD: Self = Self {
        flight_time_ticks: 180,
        max_ascent_speed: 5.8,
        horizontal_speed_multiplier: 1.3,
        slow_fall_speed: 1.2,
        hover_mode: true,
        hover_horizontal_multiplier: 2.6,
    };

    /// Fallback parameters used when only rocket boots are equipped.
    pub const ROCKET_BOOTS_ONLY: Self = Self {
        flight_time_ticks: 0,
        max_ascent_speed: 4.0,
        horizontal_speed_multiplier: 1.0,
        slow_fall_speed: 1.8,
        hover_mode: false,
        hover_horizontal_multiplier: 1.0,
    };
}

/// Mutable wing and rocket-boot flight state.
#[derive(Clone, Debug, PartialEq)]
pub struct FlightState {
    /// Equipped wing definition, if any.
    pub wing: Option<WingSpec>,
    /// Remaining flight ticks.
    pub flight_ticks_remaining: u32,
    /// Maximum flight ticks including rocket-boot bonuses.
    pub max_flight_ticks: u32,
    /// Equipped rocket-boot tier; zero means none.
    pub rocket_boots: u8,
    /// Whether the player is flying this tick.
    pub flying: bool,
    /// Whether the player is hovering at fixed altitude.
    pub hovering: bool,
    /// Whether the player is slow-fall gliding at zero flight time.
    pub gliding: bool,
    /// Current vertical velocity in pixels per tick.
    pub vertical_velocity: f32,
    drain_accumulator: f32,
}

impl Default for FlightState {
    fn default() -> Self {
        Self::new(None)
    }
}

impl FlightState {
    /// Create flight state for an optional pair of wings.
    pub fn new(wing: Option<WingSpec>) -> Self {
        let mut state = Self {
            wing,
            flight_ticks_remaining: 0,
            max_flight_ticks: 0,
            rocket_boots: 0,
            flying: false,
            hovering: false,
            gliding: false,
            vertical_velocity: 0.0,
            drain_accumulator: 0.0,
        };
        state.recalculate_max(true);
        state
    }

    /// Equip rocket boots and fill the resulting flight time.
    pub fn with_rocket_boots(mut self, level: u8) -> Self {
        self.set_rocket_boots(level);
        self
    }

    /// Replace the equipped wings and refill flight time.
    pub fn set_wing(&mut self, wing: Option<WingSpec>) {
        self.wing = wing;
        self.recalculate_max(true);
    }

    /// Set the rocket-boot tier, stacking extra flight time onto the wings.
    pub fn set_rocket_boots(&mut self, level: u8) {
        let was_full = self.flight_ticks_remaining >= self.max_flight_ticks;
        let old_max = self.max_flight_ticks;
        self.rocket_boots = level;
        self.recalculate_max(false);
        if was_full {
            self.flight_ticks_remaining = self.max_flight_ticks;
        } else {
            let delta = self.max_flight_ticks.saturating_sub(old_max);
            self.flight_ticks_remaining = self
                .flight_ticks_remaining
                .saturating_add(delta)
                .min(self.max_flight_ticks);
        }
    }

    fn recalculate_max(&mut self, fill: bool) {
        let wing_ticks = self.wing.map_or(0, |wing| wing.flight_time_ticks);
        let boot_ticks =
            u32::from(self.rocket_boots).saturating_mul(ROCKET_BOOT_FLIGHT_TICKS_PER_LEVEL);
        self.max_flight_ticks = wing_ticks.saturating_add(boot_ticks);
        if fill {
            self.flight_ticks_remaining = self.max_flight_ticks;
        } else {
            self.flight_ticks_remaining = self.flight_ticks_remaining.min(self.max_flight_ticks);
        }
    }

    /// Whether any flight source is equipped.
    pub fn has_flight(&self) -> bool {
        self.wing.is_some() || self.rocket_boots > 0
    }

    /// Parameters for the active flight source.
    pub fn effective_spec(&self) -> Option<WingSpec> {
        if let Some(wing) = self.wing {
            Some(wing)
        } else if self.rocket_boots > 0 {
            Some(WingSpec::ROCKET_BOOTS_ONLY)
        } else {
            None
        }
    }

    /// Reset flight time and movement flags when grounded.
    pub fn reset_on_ground(&mut self) {
        self.flight_ticks_remaining = self.max_flight_ticks;
        self.flying = false;
        self.hovering = false;
        self.gliding = false;
        self.vertical_velocity = 0.0;
        self.drain_accumulator = 0.0;
    }

    fn drain_flight(&mut self, dt: f32) -> u32 {
        if dt <= 0.0 || self.flight_ticks_remaining == 0 {
            return 0;
        }
        self.drain_accumulator += dt;
        let whole = floor_to_i32(self.drain_accumulator).max(0) as u32;
        if whole == 0 {
            return 0;
        }
        self.drain_accumulator -= whole as f32;
        let drained = whole.min(self.flight_ticks_remaining);
        self.flight_ticks_remaining -= drained;
        drained
    }

    /// Advance flight by `dt_scale` ticks.
    pub fn step_flight(&mut self, input: MoveInput, grounded: bool, dt_scale: f32) -> FlightStep {
        let dt = sanitize_dt(dt_scale);
        if grounded {
            self.reset_on_ground();
            let spec = self.effective_spec();
            return FlightStep {
                grounded: true,
                flight_ticks_remaining: self.flight_ticks_remaining,
                max_flight_ticks: self.max_flight_ticks,
                max_ascent_speed: spec.map_or(0.0, |s| s.max_ascent_speed),
                target_vertical_speed: 0.0,
                fall_speed_cap: f32::INFINITY,
                horizontal_speed_multiplier: 1.0,
                ..FlightStep::default()
            };
        }

        let Some(spec) = self.effective_spec() else {
            self.flying = false;
            self.hovering = false;
            self.gliding = false;
            self.vertical_velocity = 0.0;
            return FlightStep {
                grounded: false,
                flight_ticks_remaining: self.flight_ticks_remaining,
                max_flight_ticks: self.max_flight_ticks,
                target_vertical_speed: 0.0,
                fall_speed_cap: f32::INFINITY,
                horizontal_speed_multiplier: 1.0,
                ..FlightStep::default()
            };
        };

        let can_use = self.flight_ticks_remaining > 0;
        let mut flying = false;
        let mut hovering = false;
        let mut gliding = false;
        let mut target_vertical = 0.0_f32;
        let mut fall_speed_cap = f32::INFINITY;
        let mut horizontal_multiplier = 1.0_f32;
        let mut drained = 0u32;

        if input.jump && can_use && spec.hover_mode && input.down {
            hovering = true;
            flying = true;
            target_vertical = 0.0;
            fall_speed_cap = 0.0;
            horizontal_multiplier = spec.hover_horizontal_multiplier;
            self.vertical_velocity = 0.0;
            drained = self.drain_flight(dt);
        } else if input.jump && can_use {
            flying = true;
            target_vertical = -spec.max_ascent_speed;
            horizontal_multiplier = spec.horizontal_speed_multiplier;
            self.vertical_velocity = approach(
                self.vertical_velocity,
                target_vertical,
                WING_VERTICAL_ACCEL * dt,
            );
            drained = self.drain_flight(dt);
        } else if input.jump {
            gliding = true;
            target_vertical = spec.slow_fall_speed;
            fall_speed_cap = spec.slow_fall_speed;
            horizontal_multiplier = spec.horizontal_speed_multiplier;
            if self.vertical_velocity < 0.0 {
                self.vertical_velocity =
                    approach(self.vertical_velocity, 0.0, WING_GLIDE_ACCEL * dt);
            }
            if self.vertical_velocity > spec.slow_fall_speed {
                self.vertical_velocity = spec.slow_fall_speed;
            }
        } else {
            self.vertical_velocity = 0.0;
        }

        self.flying = flying;
        self.hovering = hovering;
        self.gliding = gliding;

        FlightStep {
            flying,
            hovering,
            gliding,
            grounded: false,
            flight_ticks_remaining: self.flight_ticks_remaining,
            max_flight_ticks: self.max_flight_ticks,
            max_ascent_speed: spec.max_ascent_speed,
            target_vertical_speed: target_vertical,
            fall_speed_cap,
            horizontal_speed_multiplier: horizontal_multiplier,
            drained_ticks: drained,
        }
    }
}

/// Result snapshot of one [`FlightState::step_flight`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlightStep {
    /// Whether the player is flying this tick.
    pub flying: bool,
    /// Whether the player is hovering at fixed altitude.
    pub hovering: bool,
    /// Whether the player is slow-fall gliding.
    pub gliding: bool,
    /// Whether the player is grounded.
    pub grounded: bool,
    /// Remaining flight ticks.
    pub flight_ticks_remaining: u32,
    /// Maximum flight ticks including rocket boots.
    pub max_flight_ticks: u32,
    /// Maximum ascent speed for the equipped wings.
    pub max_ascent_speed: f32,
    /// Desired vertical velocity.
    pub target_vertical_speed: f32,
    /// Downward speed cap, or infinity for normal falling.
    pub fall_speed_cap: f32,
    /// Horizontal speed multiplier.
    pub horizontal_speed_multiplier: f32,
    /// Flight ticks drained by this step.
    pub drained_ticks: u32,
}

// ---------------------------------------------------------------------------
// Pets and light pets
// ---------------------------------------------------------------------------

/// Vanilla normal pet identities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PetId {
    /// Dog pet.
    #[default]
    Dog = 0,
    /// Cat pet.
    Cat = 1,
    /// Bunny pet.
    Bunny = 2,
    /// Penguin pet.
    Penguin = 3,
    /// Slime pet.
    Slime = 4,
}

impl PetId {
    /// Every normal pet.
    pub const ALL: [Self; 5] = [
        Self::Dog,
        Self::Cat,
        Self::Bunny,
        Self::Penguin,
        Self::Slime,
    ];

    /// Follower tuning data for this pet.
    pub const fn spec(self) -> PetSpec {
        match self {
            Self::Dog => PetSpec {
                shoulder_offset: Vec2::new(-26.0, 4.0),
                follow_rate: 0.12,
            },
            Self::Cat => PetSpec {
                shoulder_offset: Vec2::new(-22.0, 1.0),
                follow_rate: 0.14,
            },
            Self::Bunny => PetSpec {
                shoulder_offset: Vec2::new(-18.0, 7.0),
                follow_rate: 0.18,
            },
            Self::Penguin => PetSpec {
                shoulder_offset: Vec2::new(-24.0, 3.0),
                follow_rate: 0.1,
            },
            Self::Slime => PetSpec {
                shoulder_offset: Vec2::new(-20.0, 6.0),
                follow_rate: 0.16,
            },
        }
    }
}

/// Follower tuning data for a normal pet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetSpec {
    /// Offset from the player center at facing +1.
    pub shoulder_offset: Vec2,
    /// Fraction of the remaining distance covered per tick.
    pub follow_rate: f32,
}

/// Vanilla light pet identities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LightPetKind {
    /// Shadow Orb: violet light.
    #[default]
    ShadowOrb = 0,
    /// Crimson Heart: red light.
    CrimsonHeart = 1,
    /// Magic Lantern: warm lantern light.
    MagicLantern = 2,
    /// Fairy Bell: soft blue fairy light.
    FairyBell = 3,
    /// Wisp in a Bottle: pale cyan light.
    WispInABottle = 4,
    /// Suspicious Looking Tentacle: purple light.
    SuspiciousLookingTentacle = 5,
    /// Jewel of Light: cycling rainbow light.
    JewelOfLight = 6,
}

impl LightPetKind {
    /// Every light pet.
    pub const ALL: [Self; 7] = [
        Self::ShadowOrb,
        Self::CrimsonHeart,
        Self::MagicLantern,
        Self::FairyBell,
        Self::WispInABottle,
        Self::SuspiciousLookingTentacle,
        Self::JewelOfLight,
    ];

    /// Static tuning data for this light pet.
    pub fn spec(self) -> LightPetSpec {
        match self {
            Self::ShadowOrb => LightPetSpec {
                kind: self,
                color: RgbLight::new([0.62, 0.32, 1.0]),
                radius: 7.0,
                shoulder_offset: Vec2::new(-10.0, -28.0),
                follow_rate: 0.22,
                cycles_color: false,
            },
            Self::CrimsonHeart => LightPetSpec {
                kind: self,
                color: RgbLight::new([1.0, 0.22, 0.3]),
                radius: 7.0,
                shoulder_offset: Vec2::new(-12.0, -26.0),
                follow_rate: 0.22,
                cycles_color: false,
            },
            Self::MagicLantern => LightPetSpec {
                kind: self,
                color: RgbLight::new([1.0, 0.82, 0.42]),
                radius: 8.0,
                shoulder_offset: Vec2::new(-18.0, -20.0),
                follow_rate: 0.16,
                cycles_color: false,
            },
            Self::FairyBell => LightPetSpec {
                kind: self,
                color: RgbLight::new([0.5, 0.75, 1.0]),
                radius: 7.5,
                shoulder_offset: Vec2::new(14.0, -24.0),
                follow_rate: 0.28,
                cycles_color: false,
            },
            Self::WispInABottle => LightPetSpec {
                kind: self,
                color: RgbLight::new([0.55, 0.9, 1.0]),
                radius: 8.5,
                shoulder_offset: Vec2::new(-14.0, -30.0),
                follow_rate: 0.24,
                cycles_color: false,
            },
            Self::SuspiciousLookingTentacle => LightPetSpec {
                kind: self,
                color: RgbLight::new([0.78, 0.42, 1.0]),
                radius: 10.0,
                shoulder_offset: Vec2::new(16.0, -22.0),
                follow_rate: 0.2,
                cycles_color: false,
            },
            Self::JewelOfLight => LightPetSpec {
                kind: self,
                color: RgbLight::new([1.0, 0.92, 0.65]),
                radius: 9.0,
                shoulder_offset: Vec2::new(0.0, -32.0),
                follow_rate: 0.32,
                cycles_color: true,
            },
        }
    }
}

/// Light emission color and radius of a light pet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightEmission {
    /// RGB light color.
    pub color: RgbLight,
    /// Illumination radius in tiles.
    pub radius: f32,
}

/// Static tuning data for a light pet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightPetSpec {
    /// Light pet identity.
    pub kind: LightPetKind,
    /// Base RGB light color.
    pub color: RgbLight,
    /// Illumination radius in tiles.
    pub radius: f32,
    /// Offset from the player center at facing +1.
    pub shoulder_offset: Vec2,
    /// Fraction of the remaining distance covered per tick.
    pub follow_rate: f32,
    /// Whether the emitted color cycles through a rainbow palette.
    pub cycles_color: bool,
}

impl LightPetSpec {
    /// Look up the specification for a light pet kind.
    pub fn for_kind(kind: LightPetKind) -> Self {
        kind.spec()
    }

    /// Light color at a given tick. Cycling pets rotate through six hues
    /// every eight ticks; the first palette entry matches [`Self::color`].
    pub fn color_at(&self, tick: u64) -> RgbLight {
        if !self.cycles_color {
            return self.color;
        }
        const PALETTE: [RgbLight; 6] = [
            RgbLight::new([1.0, 0.92, 0.65]),
            RgbLight::new([1.0, 0.55, 0.35]),
            RgbLight::new([0.95, 0.4, 0.9]),
            RgbLight::new([0.45, 0.55, 1.0]),
            RgbLight::new([0.4, 0.95, 0.8]),
            RgbLight::new([0.75, 1.0, 0.45]),
        ];
        let index = ((tick / 8) as usize) % PALETTE.len();
        PALETTE[index]
    }

    /// Emission at a given tick.
    pub fn emission_at(&self, tick: u64) -> LightEmission {
        LightEmission {
            color: self.color_at(tick),
            radius: self.radius,
        }
    }

    /// Emission using the base color.
    pub fn emission(&self) -> LightEmission {
        LightEmission {
            color: self.color,
            radius: self.radius,
        }
    }
}

/// Active normal pet and light pet slots for one player.
#[derive(Clone, Debug, PartialEq)]
pub struct PetSlotState {
    /// Active normal pet.
    pub pet: Option<PetId>,
    /// Current normal pet position in pixels.
    pub pet_position: Vec2,
    /// Current normal pet velocity in pixels per tick.
    pub pet_velocity: Vec2,
    /// Active light pet.
    pub light_pet: Option<LightPetKind>,
    /// Current light pet position in pixels.
    pub light_pet_position: Vec2,
    /// Current light pet velocity in pixels per tick.
    pub light_pet_velocity: Vec2,
    /// Light emitted by the active light pet.
    pub light_emission: Option<LightEmission>,
    /// Last non-zero player facing direction.
    pub facing: i8,
    /// Ticks advanced, used for color cycling.
    pub ticks: u64,
}

impl Default for PetSlotState {
    fn default() -> Self {
        Self {
            pet: None,
            pet_position: Vec2::ZERO,
            pet_velocity: Vec2::ZERO,
            light_pet: None,
            light_pet_position: Vec2::ZERO,
            light_pet_velocity: Vec2::ZERO,
            light_emission: None,
            facing: 1,
            ticks: 0,
        }
    }
}

impl PetSlotState {
    /// Create an empty pet state.
    pub fn new() -> Self {
        Self::default()
    }

    fn update_facing(&mut self, facing: i8) {
        if facing > 0 {
            self.facing = 1;
        } else if facing < 0 {
            self.facing = -1;
        }
    }

    /// Summon a normal pet and place it at its shoulder offset.
    pub fn summon_pet(&mut self, pet: PetId, player_center: Vec2, facing: i8) {
        self.update_facing(facing);
        self.pet = Some(pet);
        self.pet_position = follower_target(player_center, self.facing, pet.spec().shoulder_offset);
        self.pet_velocity = Vec2::ZERO;
    }

    /// Dismiss the normal pet.
    pub fn dismiss_pet(&mut self) {
        self.pet = None;
        self.pet_velocity = Vec2::ZERO;
    }

    /// Summon a light pet and initialize its emission.
    pub fn summon_light_pet(&mut self, kind: LightPetKind, player_center: Vec2, facing: i8) {
        self.update_facing(facing);
        let spec = kind.spec();
        self.light_pet = Some(kind);
        self.light_pet_position = follower_target(player_center, self.facing, spec.shoulder_offset);
        self.light_pet_velocity = Vec2::ZERO;
        self.light_emission = Some(spec.emission_at(self.ticks));
    }

    /// Dismiss the light pet and clear its emission.
    pub fn dismiss_light_pet(&mut self) {
        self.light_pet = None;
        self.light_pet_velocity = Vec2::ZERO;
        self.light_emission = None;
    }

    /// Advance pet followers toward the player's shoulder offsets.
    pub fn step_pets(&mut self, player_center: Vec2, facing: i8, dt_scale: f32) -> PetStep {
        let dt = sanitize_dt(dt_scale);
        self.update_facing(facing);
        if dt > 0.0 {
            self.ticks = self.ticks.wrapping_add(1);
        }

        let mut pet_target = None;
        if let Some(pet) = self.pet {
            let spec = pet.spec();
            let target = follower_target(player_center, self.facing, spec.shoulder_offset);
            let (position, velocity) =
                step_follower(self.pet_position, target, spec.follow_rate, dt);
            self.pet_position = position;
            self.pet_velocity = velocity;
            pet_target = Some(target);
        } else {
            self.pet_velocity = Vec2::ZERO;
        }

        let mut light_pet_target = None;
        if let Some(kind) = self.light_pet {
            let spec = kind.spec();
            let target = follower_target(player_center, self.facing, spec.shoulder_offset);
            let (position, velocity) =
                step_follower(self.light_pet_position, target, spec.follow_rate, dt);
            self.light_pet_position = position;
            self.light_pet_velocity = velocity;
            self.light_emission = Some(spec.emission_at(self.ticks));
            light_pet_target = Some(target);
        } else {
            self.light_pet_velocity = Vec2::ZERO;
            self.light_emission = None;
        }

        PetStep {
            pet_target,
            light_pet_target,
            light_emission: self.light_emission,
        }
    }
}

fn follower_target(player_center: Vec2, facing: i8, offset: Vec2) -> Vec2 {
    let sign = if facing < 0 { -1.0 } else { 1.0 };
    player_center + Vec2::new(offset.x * sign, offset.y)
}

fn step_follower(current: Vec2, target: Vec2, follow_rate: f32, dt: f32) -> (Vec2, Vec2) {
    let alpha = (follow_rate * dt).clamp(0.0, 1.0);
    let next = current + (target - current) * alpha;
    let velocity = if dt > 0.0 {
        (next - current) * (1.0 / dt)
    } else {
        Vec2::ZERO
    };
    (next, velocity)
}

/// Result snapshot of one [`PetSlotState::step_pets`] call.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PetStep {
    /// Target position for the normal pet.
    pub pet_target: Option<Vec2>,
    /// Target position for the light pet.
    pub light_pet_target: Option<Vec2>,
    /// Current light emission from the light pet.
    pub light_emission: Option<LightEmission>,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.0e-3
    }

    fn jump_input(jump: bool) -> MoveInput {
        MoveInput {
            jump,
            jump_pressed: jump,
            ..MoveInput::default()
        }
    }

    fn move_right() -> MoveInput {
        MoveInput {
            move_x: 1.0,
            ..MoveInput::default()
        }
    }

    #[test]
    fn mount_specs_cover_every_archetype() {
        let mut kinds = [false; 6];
        for id in MountId::ALL {
            let spec = id.spec();
            assert_eq!(spec.id, id);
            assert_eq!(spec.kind, id.kind());
            assert!(spec.max_run_speed > 0.0);
            assert!(spec.run_accel > 0.0);
            assert!(spec.height_boost > 0.0);
            kinds[spec.kind as usize] = true;
        }
        assert!(kinds.iter().all(|present| *present));

        assert_eq!(MountId::Slime.spec().kind, MountKind::Jump);
        assert!(MountId::Slime.spec().water_float);
        assert!(MountId::Slime.spec().stomp_bounce);
        assert!(MountId::Unicorn.spec().ram_damage > 0);
        assert!(MountId::Ufo.spec().infinite_flight);
        assert!(MountId::WitchsBroom.spec().infinite_flight);
        assert!(MountId::PirateShip.spec().infinite_flight);
        assert!(!MountId::Bee.spec().infinite_flight);
        assert!(MountId::Bee.spec().max_flight_ticks > 0);
        assert!(MountId::LavaShark.spec().lava_immune);
        assert_eq!(MountId::WoodenMinecart.kind(), MountKind::Minecart);
        assert_eq!(MountId::MeowmereMinecart.kind(), MountKind::Minecart);
    }

    #[test]
    fn slime_floats_in_water_and_stomps_enemies() {
        let mut mount = ActiveMount::new(MountId::Slime);
        mount.velocity.y = 8.0;
        let step = mount.step_mount(MoveInput::default(), true, false, false, false, 1.0);
        assert!(step.floating);
        assert!(step.stomp_bounce);
        assert!(close(step.target_velocity.y, 0.0));
        assert!(mount.velocity.y <= 0.0);
        assert!(step.height_boost > 0.0);

        let bounce = mount.stomp_enemy();
        assert!(bounce > 10.0);
        assert!(mount.velocity.y < -10.0);

        // A high bounce mount jumps higher than a golf cart.
        let mut slime = ActiveMount::new(MountId::Slime);
        let mut cart = ActiveMount::new(MountId::GolfCart);
        let slime_step = slime.step_mount(
            MoveInput {
                jump_pressed: true,
                ..Default::default()
            },
            false,
            false,
            false,
            true,
            1.0,
        );
        let cart_step = cart.step_mount(
            MoveInput {
                jump_pressed: true,
                ..Default::default()
            },
            false,
            false,
            false,
            true,
            1.0,
        );
        assert!(slime_step.jumped);
        assert!(slime_step.target_velocity.y < cart_step.target_velocity.y);
    }

    #[test]
    fn unicorn_charges_and_enables_ramming_damage() {
        let mut mount = ActiveMount::new(MountId::Unicorn);
        let base_speed = mount.spec().max_run_speed;
        let mut step = MountStep::default();
        for _ in 0..10 {
            step = mount.step_mount(move_right(), false, false, false, true, 1.0);
        }
        assert!(step.charging);
        assert!(step.ramming);
        assert_eq!(step.ram_damage, mount.spec().ram_damage);
        assert!(step.target_velocity.x > base_speed);
        assert!(close(step.charge, 1.0));

        // Stopping decays the charge and clears ram damage.
        let mut stopped = step;
        for _ in 0..20 {
            stopped = mount.step_mount(MoveInput::default(), false, false, false, true, 1.0);
        }
        assert!(!stopped.charging);
        assert!(!stopped.ramming);
        assert_eq!(stopped.ram_damage, 0);
        assert!(close(stopped.charge, 0.0));
    }

    #[test]
    fn infinite_mounts_hover_forever_and_bee_is_limited() {
        for id in [MountId::Ufo, MountId::WitchsBroom, MountId::PirateShip] {
            let mut mount = ActiveMount::new(id);
            let mut step = MountStep::default();
            for _ in 0..1000 {
                step = mount.step_mount(jump_input(true), false, false, false, false, 1.0);
            }
            assert!(step.flying);
            assert!(step.hovering);
            assert_eq!(step.flight_remaining, INFINITE_FLIGHT_TICKS);
            assert_eq!(step.flight_drained, 0);
            assert!(step.target_velocity.y < 0.0);

            // Releasing jump keeps the vehicle hovering at constant altitude.
            let hover = mount.step_mount(MoveInput::default(), false, false, false, false, 1.0);
            assert!(hover.flying);
            assert!(hover.hovering);
            assert_eq!(hover.target_velocity.y, 0.0);
            assert_eq!(mount.velocity.y, 0.0);
        }

        let mut bee = ActiveMount::new(MountId::Bee);
        let max = bee.spec().max_flight_ticks;
        assert!(max > 0);
        for _ in 0..max {
            let step = bee.step_mount(jump_input(true), false, false, false, false, 1.0);
            assert!(step.flying);
            assert_eq!(step.flight_drained, 1);
        }
        assert_eq!(bee.flight_ticks, 0);
        let empty = bee.step_mount(jump_input(true), false, false, false, false, 1.0);
        assert!(!empty.flying);

        // Grounded ticks recharge the finite flight timer.
        let mut recharged = 0;
        for _ in 0..10 {
            let step = bee.step_mount(MoveInput::default(), false, false, false, true, 1.0);
            recharged += step.flight_recharged;
        }
        assert!(recharged > 0);
        assert!(bee.flight_ticks > 0);
    }

    #[test]
    fn shrimpy_truffle_water_and_rain_boost() {
        let mut mount = ActiveMount::new(MountId::ShrimpyTruffle);
        let dry = mount.step_mount(move_right(), false, false, false, false, 1.0);
        let wet = mount.step_mount(move_right(), true, false, false, false, 1.0);
        let rainy = mount.step_mount(move_right(), false, false, true, false, 1.0);
        let both = mount.step_mount(move_right(), true, false, true, false, 1.0);

        assert!(!dry.boost_active);
        assert!(close(dry.damage_multiplier, 1.0));
        assert!(close(dry.target_velocity.x, mount.spec().max_run_speed));

        assert!(wet.boost_active);
        assert!(rainy.boost_active);
        assert!(close(wet.damage_multiplier, 1.15));
        assert!(close(rainy.damage_multiplier, 1.15));
        assert!(wet.target_velocity.x > dry.target_velocity.x * 1.5);
        assert!(rainy.target_velocity.x > dry.target_velocity.x * 1.5);
        // Water and rain together do not double-apply the multiplier.
        assert!(close(both.target_velocity.x, wet.target_velocity.x));
        assert!(close(both.damage_multiplier, wet.damage_multiplier));
    }

    #[test]
    fn lava_shark_is_fast_and_lava_immune() {
        let mut shark = ActiveMount::new(MountId::LavaShark);
        let dry = shark.step_mount(move_right(), false, false, false, false, 1.0);
        let wet = shark.step_mount(move_right(), true, false, false, false, 1.0);
        let lava = shark.step_mount(move_right(), false, true, false, false, 1.0);
        assert!(wet.lava_immune);
        assert!(lava.lava_immune);
        assert!(wet.target_velocity.x > dry.target_velocity.x);
        assert!(lava.target_velocity.x > dry.target_velocity.x);

        // A non-immune mount is slowed and damaged by lava.
        let mut turtle = ActiveMount::new(MountId::Turtle);
        let land = turtle.step_mount(move_right(), false, false, false, false, 1.0);
        let hot = turtle.step_mount(move_right(), false, true, false, false, 1.0);
        assert!(!hot.lava_immune);
        assert!(hot.target_velocity.x < land.target_velocity.x);
        // The turtle is faster in water.
        let swim = turtle.step_mount(move_right(), true, false, false, false, 1.0);
        assert!(swim.target_velocity.x > land.target_velocity.x);
    }

    #[test]
    fn minecart_mount_specs_have_distinct_speeds() {
        let wooden = MountId::WoodenMinecart.spec().max_run_speed;
        let iron = MountId::IronMinecart.spec().max_run_speed;
        let mechanical = MountId::MechanicalCart.spec().max_run_speed;
        let meowmere = MountId::MeowmereMinecart.spec().max_run_speed;
        assert!(wooden < iron && iron < mechanical && mechanical <= meowmere);
    }

    #[test]
    fn minecart_accelerates_on_flat_track_and_brakes() {
        let mut track = MinecartTrack::new();
        track.add_flat(0.0, 600.0, 100.0, TrackKind::Flat);
        let mut cart = MinecartState::new(Vec2::new(20.0, 100.0));

        for _ in 0..20 {
            cart.step_minecart(move_right(), &track, 1.0);
        }
        assert!(cart.on_track);
        assert!(cart.velocity.x > 2.0);
        let top_speed = cart.velocity.x;

        for _ in 0..120 {
            cart.step_minecart(MoveInput::default(), &track, 1.0);
        }
        assert!(cart.velocity.x.abs() < top_speed);
        assert!(cart.velocity.x.abs() < 0.2);
    }

    #[test]
    fn minecart_booster_bumper_plate_and_slope() {
        // Booster impulse.
        let mut booster_track = MinecartTrack::new();
        booster_track.add_flat(100.0, 220.0, 50.0, TrackKind::BoosterRight);
        let mut cart = MinecartState::new(Vec2::new(110.0, 50.0));
        cart.velocity.x = 1.0;
        let boosted = cart.step_minecart(MoveInput::default(), &booster_track, 1.0);
        assert!(boosted.booster_activated);
        assert!(boosted.on_track);
        assert!(cart.velocity.x > 1.0);

        // Bumper reversal and cooldown.
        let mut bumper_track = MinecartTrack::new();
        bumper_track.add_flat(100.0, 140.0, 50.0, TrackKind::Bumper);
        let mut cart = MinecartState::new(Vec2::new(110.0, 50.0));
        cart.velocity.x = 4.0;
        let hit = cart.step_minecart(MoveInput::default(), &bumper_track, 1.0);
        assert!(hit.bumper_hit);
        assert!(cart.velocity.x < 0.0);
        assert!(close(
            cart.velocity.x,
            -(4.0 - MINECART_FRICTION) * MINECART_BUMPER_RESTITUTION
        ));
        let next = cart.step_minecart(MoveInput::default(), &bumper_track, 1.0);
        assert!(!next.bumper_hit);

        // Pressure plate event fires once per cooldown.
        let mut plate_track = MinecartTrack::new();
        plate_track.add_flat(100.0, 160.0, 80.0, TrackKind::PressurePlate);
        let mut cart = MinecartState::new(Vec2::new(110.0, 80.0));
        let first = cart.step_minecart(MoveInput::default(), &plate_track, 1.0);
        assert!(first.pressure_plate);
        let second = cart.step_minecart(MoveInput::default(), &plate_track, 1.0);
        assert!(!second.pressure_plate);

        // Slope following: cart climbs toward the right.
        let mut slope_track = MinecartTrack::new();
        slope_track.add_segment(
            Vec2::new(100.0, 200.0),
            Vec2::new(260.0, 120.0),
            TrackKind::AscendRight,
        );
        let mut cart = MinecartState::new(Vec2::new(100.0, 200.0));
        for _ in 0..20 {
            cart.step_minecart(move_right(), &slope_track, 1.0);
        }
        assert!(cart.on_track);
        assert!(cart.position.x > 110.0);
        assert!(cart.position.y < 195.0);
        assert!(cart.velocity.y < 0.0);
    }

    #[test]
    fn minecart_jump_off_and_derailment() {
        let mut track = MinecartTrack::new();
        track.add_flat(0.0, 120.0, 100.0, TrackKind::Flat);
        let mut cart = MinecartState::new(Vec2::new(60.0, 100.0));
        cart.velocity.x = 3.0;
        let attach = cart.step_minecart(MoveInput::default(), &track, 1.0);
        assert!(attach.on_track);
        let jump = MoveInput {
            jump_pressed: true,
            ..MoveInput::default()
        };
        let jumped = cart.step_minecart(jump, &track, 1.0);
        assert!(jumped.jumped_off);
        assert!(!jumped.on_track);
        assert!(!cart.on_track);
        assert!(cart.velocity.y < 0.0);
        assert!(cart.jumping);

        // Leaving the end of the track derails the cart.
        let mut short_track = MinecartTrack::new();
        short_track.add_flat(0.0, 60.0, 100.0, TrackKind::Flat);
        let mut cart = MinecartState::new(Vec2::new(50.0, 100.0));
        cart.velocity.x = 20.0;
        let derail = cart.step_minecart(MoveInput::default(), &short_track, 1.0);
        assert!(derail.derailed);
        assert!(!derail.on_track);
        assert!(!cart.on_track);
    }

    #[test]
    fn hook_specs_cover_multi_arm_and_special_hooks() {
        assert_eq!(HookKind::GrapplingHook.spec().max_arms, 1);
        assert_eq!(HookKind::DiamondHook.spec().max_arms, 1);
        assert_eq!(HookKind::WebSlinger.spec().max_arms, 8);
        assert_eq!(HookKind::DualHook.spec().max_arms, 2);
        assert_eq!(HookKind::LunarHook.spec().max_arms, 4);
        assert!(HookKind::StaticHook.spec().static_hook);
        assert!(HookKind::AntiGravityHook.spec().anti_gravity);
        assert!(HookKind::DiamondHook.spec().max_range > HookKind::GrapplingHook.spec().max_range);
    }

    #[test]
    fn single_hook_latches_pulls_and_releases_on_jump() {
        let mut grapple = GrappleState::new(HookKind::DiamondHook);
        let player = Vec2::new(32.0, 32.0);
        let index = grapple.launch_hook(player, Vec2::new(1.0, 0.0)).unwrap();
        assert_eq!(index, 0);
        assert_eq!(grapple.arms[0].state, HookArmState::Flying);

        // Tiles at column 5 (pixel x >= 80) are solid.
        let solid = |tile: IVec2| tile.x >= 5;
        let mut step = GrappleStep::default();
        for _ in 0..8 {
            step = grapple.step_grapple(player, solid);
            if step.latched_arms > 0 {
                break;
            }
        }
        assert_eq!(step.just_latched, 1);
        assert_eq!(step.latched_arms, 1);
        let latched_point = match grapple.arms[0].state {
            HookArmState::Latched(point) => point,
            other => panic!("expected latched arm, got {other:?}"),
        };
        assert!(latched_point.x > 75.0 && latched_point.x < 86.0);
        assert!(step.pull.x > 0.0);
        assert!(close(step.pull.y, 0.0));

        // Jumping releases the hook into retraction.
        assert!(grapple.release_on_jump(true));
        assert_eq!(grapple.arms[0].state, HookArmState::Retracting);
        assert!(!grapple.release_on_jump(true));
        for _ in 0..30 {
            step = grapple.step_grapple(player, solid);
            if step.active_arms == 0 {
                break;
            }
        }
        assert_eq!(step.active_arms, 0);
        assert!(step.retracted_arms > 0 || grapple.arms.is_empty());
    }

    #[test]
    fn hook_retracts_at_max_range_without_solid_tiles() {
        let mut grapple = GrappleState::new(HookKind::GrapplingHook);
        let player = Vec2::new(16.0, 16.0);
        let max_range = grapple.spec.max_range;
        assert!(grapple.launch_hook(player, Vec2::new(1.0, 0.0)).is_some());
        let no_solid = |_tile: IVec2| false;
        let mut saw_retracting = false;
        for _ in 0..40 {
            grapple.step_grapple(player, no_solid);
            if grapple
                .arms
                .iter()
                .any(|arm| arm.state == HookArmState::Retracting)
            {
                saw_retracting = true;
                break;
            }
        }
        assert!(saw_retracting);
        let arm = grapple.arms[0];
        assert!(length(arm.position - player) <= max_range + 1.0);
        for _ in 0..40 {
            grapple.step_grapple(player, no_solid);
        }
        assert!(grapple.arms.is_empty());
    }

    #[test]
    fn multi_hook_limits_centroid_and_pull_vector() {
        let mut dual = GrappleState::new(HookKind::DualHook);
        let player = Vec2::new(160.0, 120.0);
        assert!(dual.launch_hook(player, Vec2::new(0.0, -1.0)).is_some());
        assert!(dual.launch_hook(player, Vec2::new(-1.0, 0.0)).is_some());
        assert!(dual.launch_hook(player, Vec2::new(1.0, 0.0)).is_none());

        // Solid tiles above row 2 or left of column 4.
        let solid = |tile: IVec2| tile.y <= 1 || tile.x <= 3;
        for _ in 0..20 {
            let step = dual.step_grapple(player, solid);
            if step.latched_arms == 2 {
                break;
            }
        }
        assert_eq!(dual.latched_count(), 2);
        let centroid = dual.latched_centroid().unwrap();
        assert!(centroid.x < player.x - 10.0);
        assert!(centroid.y < player.y - 20.0);
        let step = dual.step_grapple(player, solid);
        assert_eq!(step.latched_arms, 2);
        assert_eq!(step.centroid, Some(centroid));
        assert!(step.pull.x < 0.0);
        assert!(step.pull.y < 0.0);
        assert!(length(step.pull) <= dual.spec.pull_speed + 1.0e-3);

        // Web Slinger accepts eight arms and rejects the ninth.
        let mut web = GrappleState::new(HookKind::WebSlinger);
        let directions = [
            Vec2::new(1.0, 0.0),
            Vec2::new(-1.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(-1.0, 1.0),
            Vec2::new(1.0, -1.0),
            Vec2::new(-1.0, -1.0),
        ];
        for direction in directions {
            assert!(web.launch_hook(player, direction).is_some());
        }
        assert!(web.launch_hook(player, Vec2::new(1.0, 0.0)).is_none());

        // Lunar Hook supports four arms.
        let mut lunar = GrappleState::new(HookKind::LunarHook);
        for direction in directions.into_iter().take(4) {
            assert!(lunar.launch_hook(player, direction).is_some());
        }
        assert!(lunar.launch_hook(player, Vec2::new(1.0, 0.0)).is_none());
    }

    #[test]
    fn wings_drain_flight_and_reset_on_ground() {
        let spec = WingSpec::CELESTIAL_STARBOARD;
        let mut flight = FlightState::new(Some(spec));
        assert_eq!(flight.max_flight_ticks, spec.flight_time_ticks);
        assert_eq!(flight.flight_ticks_remaining, spec.flight_time_ticks);

        for _ in 0..10 {
            let step = flight.step_flight(jump_input(true), false, 1.0);
            assert!(step.flying);
            assert_eq!(step.drained_ticks, 1);
            assert!(step.target_vertical_speed < 0.0);
            assert!(close(step.max_ascent_speed, spec.max_ascent_speed));
            assert!(close(
                step.horizontal_speed_multiplier,
                spec.horizontal_speed_multiplier
            ));
        }
        assert_eq!(flight.flight_ticks_remaining, spec.flight_time_ticks - 10);

        let grounded = flight.step_flight(jump_input(true), true, 1.0);
        assert!(grounded.grounded);
        assert!(!grounded.flying);
        assert_eq!(flight.flight_ticks_remaining, spec.flight_time_ticks);
        assert_eq!(grounded.flight_ticks_remaining, spec.flight_time_ticks);
    }

    #[test]
    fn wings_glide_at_zero_flight() {
        let spec = WingSpec::BASIC_WINGS;
        let mut flight = FlightState::new(Some(spec));
        flight.flight_ticks_remaining = 0;
        let step = flight.step_flight(jump_input(true), false, 1.0);
        assert!(step.gliding);
        assert!(!step.flying);
        assert!(!step.hovering);
        assert!(close(step.fall_speed_cap, spec.slow_fall_speed));
        assert!(close(step.target_vertical_speed, spec.slow_fall_speed));
        assert!(close(
            step.horizontal_speed_multiplier,
            spec.horizontal_speed_multiplier
        ));
        assert_eq!(step.drained_ticks, 0);
        assert_eq!(step.flight_ticks_remaining, 0);

        // Releasing jump disables the glide and restores normal falling.
        let falling = flight.step_flight(MoveInput::default(), false, 1.0);
        assert!(!falling.gliding);
        assert!(!falling.flying);
        assert!(falling.fall_speed_cap.is_infinite());
        assert!(close(falling.horizontal_speed_multiplier, 1.0));
    }

    #[test]
    fn hover_mode_requires_down_and_jump() {
        for spec in [
            WingSpec::HOVERBOARD,
            WingSpec::BETYS_WINGS,
            WingSpec::CELESTIAL_STARBOARD,
        ] {
            assert!(spec.hover_mode);
            let mut flight = FlightState::new(Some(spec));
            let input = MoveInput {
                jump: true,
                down: true,
                ..MoveInput::default()
            };
            let step = flight.step_flight(input, false, 1.0);
            assert!(step.hovering);
            assert!(step.flying);
            assert!(!step.gliding);
            assert_eq!(step.target_vertical_speed, 0.0);
            assert_eq!(step.fall_speed_cap, 0.0);
            assert_eq!(flight.vertical_velocity, 0.0);
            assert!(close(
                step.horizontal_speed_multiplier,
                spec.hover_horizontal_multiplier
            ));
            assert!(step.horizontal_speed_multiplier > spec.horizontal_speed_multiplier);
            assert_eq!(step.drained_ticks, 1);
        }

        // Non-hover wings ignore Down+Jump and ascend normally.
        let mut basic = FlightState::new(Some(WingSpec::BASIC_WINGS));
        let step = basic.step_flight(
            MoveInput {
                jump: true,
                down: true,
                ..MoveInput::default()
            },
            false,
            1.0,
        );
        assert!(!step.hovering);
        assert!(step.flying);
        assert!(step.target_vertical_speed < 0.0);
    }

    #[test]
    fn rocket_boots_stack_flight_and_can_fly_alone() {
        let base = WingSpec::BASIC_WINGS.flight_time_ticks;
        let mut flight = FlightState::new(Some(WingSpec::BASIC_WINGS));
        flight.set_rocket_boots(2);
        assert_eq!(
            flight.max_flight_ticks,
            base + 2 * ROCKET_BOOT_FLIGHT_TICKS_PER_LEVEL
        );
        assert_eq!(flight.flight_ticks_remaining, flight.max_flight_ticks);

        let mut boots_only = FlightState::new(None).with_rocket_boots(1);
        assert_eq!(
            boots_only.max_flight_ticks,
            ROCKET_BOOT_FLIGHT_TICKS_PER_LEVEL
        );
        assert!(boots_only.has_flight());
        let step = boots_only.step_flight(jump_input(true), false, 1.0);
        assert!(step.flying);
        assert!(step.drained_ticks == 1);

        // No wings and no boots cannot fly.
        let mut none = FlightState::new(None);
        let step = none.step_flight(jump_input(true), false, 1.0);
        assert!(!step.flying);
        assert!(!step.hovering);
        assert!(!step.gliding);
        assert!(step.fall_speed_cap.is_infinite());
    }

    #[test]
    fn light_pet_specs_emit_distinct_colors_and_radii() {
        let mut colors: Vec<[u8; 3]> = Vec::new();
        for kind in LightPetKind::ALL {
            let spec = kind.spec();
            assert_eq!(spec.kind, kind);
            assert!(spec.radius > 0.0);
            assert!(spec.color.max_component() > 0.5);
            assert!(spec.follow_rate > 0.0);
            let emission = spec.emission();
            assert_eq!(emission.color, spec.color);
            assert_eq!(emission.radius, spec.radius);
            assert_eq!(spec.emission_at(0), emission);
            let rgb = spec.color.to_rgb8();
            if !colors.contains(&rgb) {
                colors.push(rgb);
            }
        }
        assert_eq!(colors.len(), LightPetKind::ALL.len());

        let jewel = LightPetKind::JewelOfLight.spec();
        assert!(jewel.cycles_color);
        let first = jewel.color_at(0);
        let later = jewel.color_at(8);
        assert_eq!(first, jewel.color);
        assert_ne!(first, later);
    }

    #[test]
    fn pet_followers_interpolate_smoothly_and_flip_with_facing() {
        let mut pets = PetSlotState::new();
        let start = Vec2::new(100.0, 100.0);
        pets.summon_pet(PetId::Dog, start, 1);
        pets.summon_light_pet(LightPetKind::FairyBell, start, 1);

        let pet_target = follower_target(start, 1, PetId::Dog.spec().shoulder_offset);
        let light_target =
            follower_target(start, 1, LightPetKind::FairyBell.spec().shoulder_offset);
        assert_eq!(pets.pet_position, pet_target);
        assert_eq!(pets.light_pet_position, light_target);
        assert!(pets.light_emission.is_some());

        let moved = Vec2::new(300.0, 100.0);
        let step = pets.step_pets(moved, 1, 1.0);
        let new_pet_target = step.pet_target.unwrap();
        let new_light_target = step.light_pet_target.unwrap();
        // Followers moved toward the new target but did not teleport.
        assert!(pets.pet_position.x > pet_target.x);
        assert!(pets.pet_position.x < new_pet_target.x);
        assert!(pets.light_pet_position.x > light_target.x);
        assert!(pets.light_pet_position.x < new_light_target.x);
        assert!(pets.pet_velocity.x > 0.0);
        assert!(pets.light_pet_velocity.x > 0.0);

        // Several ticks converge close to the shoulder target.
        for _ in 0..120 {
            pets.step_pets(moved, 1, 1.0);
        }
        assert!(length(pets.pet_position - new_pet_target) < 1.0);
        assert!(length(pets.light_pet_position - new_light_target) < 1.0);

        // Turning around moves the shoulder target to the opposite side.
        pets.step_pets(moved, -1, 1.0);
        let left_pet_target = follower_target(moved, -1, PetId::Dog.spec().shoulder_offset);
        assert!(left_pet_target.x > moved.x);
        for _ in 0..120 {
            pets.step_pets(moved, -1, 1.0);
        }
        assert!(length(pets.pet_position - left_pet_target) < 1.0);
        assert!(
            length(
                pets.light_pet_position
                    - follower_target(moved, -1, LightPetKind::FairyBell.spec().shoulder_offset)
            ) < 1.0
        );
    }

    #[test]
    fn light_pet_emission_updates_and_clears() {
        let mut pets = PetSlotState::new();
        let player = Vec2::new(64.0, 96.0);
        pets.summon_light_pet(LightPetKind::ShadowOrb, player, 1);
        let orb = LightPetKind::ShadowOrb.spec();
        let initial = pets.light_emission.unwrap();
        assert_eq!(initial.color, orb.color);
        assert_eq!(initial.radius, orb.radius);
        assert!(close(initial.color.channels()[0], 0.62));
        assert!(close(initial.color.channels()[2], 1.0));

        pets.summon_light_pet(LightPetKind::JewelOfLight, player, 1);
        assert_eq!(
            pets.light_emission.unwrap().color,
            LightPetKind::JewelOfLight.spec().color
        );
        for _ in 0..12 {
            pets.step_pets(player, 1, 1.0);
        }
        assert_ne!(
            pets.light_emission.unwrap().color,
            LightPetKind::JewelOfLight.spec().color
        );
        assert_eq!(
            pets.light_emission.unwrap().radius,
            LightPetKind::JewelOfLight.spec().radius
        );

        pets.dismiss_light_pet();
        assert!(pets.light_emission.is_none());
        let step = pets.step_pets(player, 1, 1.0);
        assert!(step.light_emission.is_none());
        assert!(step.light_pet_target.is_none());

        pets.summon_pet(PetId::Cat, player, 1);
        assert!(pets.pet.is_some());
        pets.dismiss_pet();
        let step = pets.step_pets(player, 1, 1.0);
        assert!(step.pet_target.is_none());
        assert_eq!(pets.pet_velocity, Vec2::ZERO);
    }
}
