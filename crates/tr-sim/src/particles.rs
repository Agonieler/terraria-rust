//! Deterministic Dust, Gore, and Floating Combat Text simulation pools.
//!
//! These pools mirror the observable particle state transitions of Terraria
//! 1.4.6.2 without depending on rendering or platform time. All randomness is
//! supplied explicitly through [`ParticleRng`], and the caller advances every
//! pool with its `step` method.

use alloc::vec;
use alloc::vec::Vec;
use tr_core::{Color, DustId, Vec2};

/// Default maximum number of simultaneously allocated dust particles.
pub const MAX_DUST: usize = 6000;
/// Default maximum number of simultaneously allocated gore pieces.
pub const MAX_GORE: usize = 600;
/// Default maximum number of simultaneously active floating combat texts.
pub const MAX_COMBAT_TEXT: usize = 100;

/// Gravity applied to non-floating dust each tick.
pub const DUST_GRAVITY: f32 = 0.12;
/// Per-tick air drag multiplier for dust velocity.
pub const DUST_DRAG: f32 = 0.985;
/// Amount subtracted from dust scale each tick.
pub const DUST_SCALE_DECAY: f32 = 0.01;
/// Dust deactivates once its scale falls below this threshold.
pub const DUST_MIN_SCALE: f32 = 0.1;
/// Amount subtracted from a dust particle's fade-in timer each tick.
pub const DUST_FADE_IN_STEP: f32 = 0.05;
/// Rotational response of dust to horizontal velocity.
pub const DUST_ROTATION_FACTOR: f32 = 0.08;

/// Gravity applied to gore each tick while airborne.
pub const GORE_GRAVITY: f32 = 0.15;
/// Per-tick horizontal air drag multiplier for gore.
pub const GORE_AIR_DRAG: f32 = 0.995;
/// Fraction of vertical speed retained after bouncing off a solid tile.
pub const GORE_BOUNCE: f32 = 0.45;
/// Horizontal speed retained when gore contacts a solid tile.
pub const GORE_GROUND_FRICTION: f32 = 0.7;
/// Bounces slower than this are clamped to rest.
pub const GORE_BOUNCE_MIN_SPEED: f32 = 0.75;
/// Angular spin applied per unit of horizontal gore velocity.
pub const GORE_SPIN_FACTOR: f32 = 0.15;
/// Number of final ticks over which gore fades out.
pub const GORE_FADE_TICKS: u16 = 60;

/// Initial vertical pop velocity for normal combat text.
pub const COMBAT_TEXT_VELOCITY_Y: f32 = -7.0;
/// Initial vertical pop velocity for critical combat text.
pub const COMBAT_TEXT_CRIT_VELOCITY_Y: f32 = -9.0;
/// Per-tick exponential vertical deceleration factor for combat text.
pub const COMBAT_TEXT_DECELERATION: f32 = 0.9;
/// Number of final ticks over which combat text fades out.
pub const COMBAT_TEXT_FADE_TICKS: u16 = 20;
/// Horizontal separation below which combat texts count as overlapping.
pub const COMBAT_TEXT_OVERLAP_X: f32 = 40.0;
/// Vertical separation below which combat texts count as overlapping.
pub const COMBAT_TEXT_OVERLAP_Y: f32 = 20.0;
/// Upward offset applied per anti-overlap nudge.
pub const COMBAT_TEXT_OVERLAP_NUDGE: f32 = 22.0;
/// Number of torch sparks emitted by [`DustPool::spawn_torch_sparks`].
pub const TORCH_SPARK_COUNT: usize = 3;

const SPLITMIX_INCREMENT: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_MULTIPLIER_1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_MULTIPLIER_2: u64 = 0x94D0_49BB_1331_11EB;
const XORSHIFT_MULTIPLIER: u64 = 0x2545_F491_4F6C_DD1D;

/// Deterministic splitmix64-seeded xorshift64* pseudo-random generator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParticleRng {
    state: u64,
}

impl ParticleRng {
    /// Construct a generator from a caller-supplied seed.
    ///
    /// The seed is expanded with splitmix64 so nearby seeds produce unrelated
    /// streams, and the internal xorshift state is guaranteed non-zero.
    pub const fn new(seed: u64) -> Self {
        let mut x = seed.wrapping_add(SPLITMIX_INCREMENT);
        x = (x ^ (x >> 30)).wrapping_mul(SPLITMIX_MULTIPLIER_1);
        x = (x ^ (x >> 27)).wrapping_mul(SPLITMIX_MULTIPLIER_2);
        x ^= x >> 31;
        let state = if x == 0 { SPLITMIX_INCREMENT } else { x };
        Self { state }
    }

    /// Produce the next 64-bit random value.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(XORSHIFT_MULTIPLIER)
    }

    /// Produce the next 32-bit random value.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Produce a uniformly distributed float in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / 16_777_216.0)
    }

    /// Produce a uniformly distributed float in `[min, max)`.
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        lo + (hi - lo) * self.next_f32()
    }

    /// Produce a uniformly distributed float in `[-1.0, 1.0)`.
    pub fn signed_f32(&mut self) -> f32 {
        self.range_f32(-1.0, 1.0)
    }

    /// Produce a uniformly distributed index in `[0, end)`.
    pub fn range_usize(&mut self, end: usize) -> usize {
        if end == 0 {
            return 0;
        }
        (self.next_u64() % end as u64) as usize
    }
}

impl Default for ParticleRng {
    fn default() -> Self {
        Self::new(0)
    }
}

/// One simulated dust particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dust {
    /// Whether this slot currently contains a live particle.
    pub active: bool,
    /// Dust type identifier.
    pub dust_id: DustId,
    /// World position in pixels.
    pub position: Vec2,
    /// Velocity in pixels per tick.
    pub velocity: Vec2,
    /// Visual scale; decays each tick until the particle deactivates.
    pub scale: f32,
    /// Visual rotation in radians.
    pub rotation: f32,
    /// Opacity byte, where 255 is fully opaque.
    pub alpha: u8,
    /// Tint applied when rendering the dust.
    pub color: Color,
    /// When true, gravity does not affect this particle.
    pub no_gravity: bool,
    /// When true, this particle emits no dynamic light.
    pub no_light: bool,
    /// Remaining fade-in timer; decreases to zero in [`DUST_FADE_IN_STEP`] steps.
    pub fade_in: f32,
    /// Linear RGB emissive light color; all zero means non-emissive.
    pub emissive_rgb: [f32; 3],
}

impl Dust {
    /// Construct an inactive dust slot.
    pub const fn inactive() -> Self {
        Self {
            active: false,
            dust_id: DustId::MIN,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            scale: 0.0,
            rotation: 0.0,
            alpha: 0,
            color: Color::TRANSPARENT,
            no_gravity: false,
            no_light: false,
            fade_in: 0.0,
            emissive_rgb: [0.0; 3],
        }
    }

    /// Whether this dust carries a non-zero emissive RGB color.
    pub fn is_emissive(&self) -> bool {
        self.emissive_rgb[0] > 0.0 || self.emissive_rgb[1] > 0.0 || self.emissive_rgb[2] > 0.0
    }
}

/// A dynamic light point emitted by an active emissive dust particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightPoint {
    /// World position of the light.
    pub position: Vec2,
    /// Linear RGB light color.
    pub color: [f32; 3],
    /// Current particle scale.
    pub scale: f32,
    /// Combined scale and opacity intensity multiplier.
    pub intensity: f32,
    /// Dust type that produced this light.
    pub dust_id: DustId,
}

/// Fixed-capacity pool of dust particles with vanilla-style slot recycling.
#[derive(Clone, Debug, PartialEq)]
pub struct DustPool {
    dust: Vec<Dust>,
}

impl DustPool {
    /// Create a dust pool using the default [`MAX_DUST`] capacity.
    pub fn new() -> Self {
        Self::with_capacity(MAX_DUST)
    }

    /// Create a dust pool with an explicit capacity (clamped to at least one slot).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            dust: vec![Dust::inactive(); cap],
        }
    }

    /// Maximum number of dust slots in this pool.
    pub fn capacity(&self) -> usize {
        self.dust.len()
    }

    /// Number of currently active dust particles.
    pub fn active_count(&self) -> usize {
        self.dust.iter().filter(|d| d.active).count()
    }

    /// Whether no dust particles are currently active.
    pub fn is_empty(&self) -> bool {
        self.active_count() == 0
    }

    /// Borrow all slots, including inactive ones.
    pub fn dust(&self) -> &[Dust] {
        &self.dust
    }

    /// Mutably borrow all slots, including inactive ones.
    pub fn dust_mut(&mut self) -> &mut [Dust] {
        &mut self.dust
    }

    fn find_spawn_slot(&self) -> usize {
        if let Some(index) = self.dust.iter().position(|d| !d.active) {
            return index;
        }

        // Prefer recycling the smallest-scale non-emissive dust.
        let mut best: Option<usize> = None;
        let mut best_scale = f32::MAX;
        for (index, dust) in self.dust.iter().enumerate() {
            if !dust.is_emissive() && dust.scale < best_scale {
                best_scale = dust.scale;
                best = Some(index);
            }
        }
        if let Some(index) = best {
            return index;
        }

        // All slots are emissive: fall back to the smallest-scale particle.
        let mut fallback = 0;
        let mut fallback_scale = f32::MAX;
        for (index, dust) in self.dust.iter().enumerate() {
            if dust.scale < fallback_scale {
                fallback_scale = dust.scale;
                fallback = index;
            }
        }
        fallback
    }

    /// Place a dust particle into the pool and return its slot index.
    ///
    /// If the pool is full, the smallest-scale non-emissive dust is recycled.
    pub fn spawn(&mut self, mut dust: Dust) -> usize {
        dust.active = true;
        let slot = self.find_spawn_slot();
        self.dust[slot] = dust;
        slot
    }

    /// Spawn a burst of tile-digging debris around `pos`.
    pub fn spawn_tile_dig_burst(
        &mut self,
        pos: Vec2,
        tile_dust_id: DustId,
        count: usize,
        rng: &mut ParticleRng,
    ) -> usize {
        let color = dust_base_color(tile_dust_id);
        for _ in 0..count {
            let jitter = Vec2::new(rng.range_f32(-2.0, 2.0), rng.range_f32(-2.0, 2.0));
            let velocity = Vec2::new(rng.range_f32(-2.2, 2.2), rng.range_f32(-3.2, -0.6));
            let dust = Dust {
                active: true,
                dust_id: tile_dust_id,
                position: pos + jitter,
                velocity,
                scale: rng.range_f32(0.75, 1.15),
                rotation: rng.range_f32(0.0, core::f32::consts::TAU),
                alpha: 255,
                color,
                no_gravity: false,
                no_light: false,
                fade_in: 0.0,
                emissive_rgb: [0.0; 3],
            };
            self.spawn(dust);
        }
        count
    }

    /// Spawn warm, emissive torch sparks rising from `pos`.
    pub fn spawn_torch_sparks(&mut self, pos: Vec2, rng: &mut ParticleRng) -> usize {
        let dust_id = DustId::new(6).unwrap_or(DustId::MIN);
        for _ in 0..TORCH_SPARK_COUNT {
            let offset = Vec2::new(rng.range_f32(-3.0, 3.0), rng.range_f32(-6.0, 0.0));
            let velocity = Vec2::new(rng.range_f32(-0.8, 0.8), rng.range_f32(-1.8, -0.6));
            let dust = Dust {
                active: true,
                dust_id,
                position: pos + offset,
                velocity,
                scale: rng.range_f32(0.8, 1.1),
                rotation: rng.range_f32(0.0, core::f32::consts::TAU),
                alpha: 0,
                color: Color::rgb(255, 184, 64),
                no_gravity: true,
                no_light: false,
                fade_in: 0.2,
                emissive_rgb: [1.0, 0.72, 0.28],
            };
            self.spawn(dust);
        }
        TORCH_SPARK_COUNT
    }

    /// Spawn a directional blood splatter influenced by `hit_dir`.
    pub fn spawn_blood_splatter(
        &mut self,
        pos: Vec2,
        hit_dir: Vec2,
        count: usize,
        rng: &mut ParticleRng,
    ) -> usize {
        let len_sq = hit_dir.length_squared();
        let dir = if len_sq > 1.0e-6 {
            hit_dir * (1.0 / sqrt_f32(len_sq))
        } else {
            Vec2::new(0.0, -1.0)
        };
        let tangent = Vec2::new(-dir.y, dir.x);
        let dust_id = DustId::new(5).unwrap_or(DustId::MIN);
        for _ in 0..count {
            let speed = rng.range_f32(1.2, 4.0);
            let spread = rng.signed_f32() * 1.5;
            let velocity =
                dir * speed + tangent * spread + Vec2::new(0.0, rng.range_f32(-1.0, 0.5));
            let shade = rng.range_usize(24) as u8;
            let dust = Dust {
                active: true,
                dust_id,
                position: pos + Vec2::new(rng.range_f32(-1.5, 1.5), rng.range_f32(-1.5, 1.5)),
                velocity,
                scale: rng.range_f32(0.65, 1.05),
                rotation: rng.range_f32(0.0, core::f32::consts::TAU),
                alpha: 255,
                color: Color::rgb(176u8.saturating_add(shade), 24, 28),
                no_gravity: false,
                no_light: false,
                fade_in: 0.0,
                emissive_rgb: [0.0; 3],
            };
            self.spawn(dust);
        }
        count
    }

    /// Spawn non-gravitating, emissive shimmer sparkles around `pos`.
    pub fn spawn_shimmer_sparkles(
        &mut self,
        pos: Vec2,
        count: usize,
        rng: &mut ParticleRng,
    ) -> usize {
        let dust_id = DustId::new(43).unwrap_or(DustId::MIN);
        for _ in 0..count {
            let offset = Vec2::new(rng.range_f32(-5.0, 5.0), rng.range_f32(-5.0, 5.0));
            let velocity = Vec2::new(rng.range_f32(-1.2, 1.2), rng.range_f32(-1.8, 0.2));
            let dust = Dust {
                active: true,
                dust_id,
                position: pos + offset,
                velocity,
                scale: rng.range_f32(0.8, 1.2),
                rotation: rng.range_f32(0.0, core::f32::consts::TAU),
                alpha: 0,
                color: Color::rgb(190, 150, 255),
                no_gravity: true,
                no_light: false,
                fade_in: 0.25,
                emissive_rgb: [0.75, 0.55, 1.0],
            };
            self.spawn(dust);
        }
        count
    }

    /// Advance every active dust particle and return emissive light points.
    pub fn step(&mut self) -> Vec<LightPoint> {
        let mut lights = Vec::new();
        for dust in &mut self.dust {
            if !dust.active {
                continue;
            }

            if !dust.no_gravity {
                dust.velocity.y += DUST_GRAVITY;
            }
            dust.velocity = dust.velocity * DUST_DRAG;
            dust.position = dust.position + dust.velocity;
            dust.rotation += dust.velocity.x * DUST_ROTATION_FACTOR;

            if dust.fade_in > 0.0 {
                dust.fade_in = (dust.fade_in - DUST_FADE_IN_STEP).max(0.0);
                let alpha = ((1.0 - dust.fade_in) * 255.0).clamp(0.0, 255.0);
                dust.alpha = (alpha + 0.5) as u8;
            }

            dust.scale -= DUST_SCALE_DECAY;
            if dust.scale < DUST_MIN_SCALE {
                dust.active = false;
                dust.scale = 0.0;
                dust.alpha = 0;
                dust.velocity = Vec2::ZERO;
                dust.emissive_rgb = [0.0; 3];
                continue;
            }

            if !dust.no_light && dust.is_emissive() {
                let opacity = f32::from(dust.alpha) / 255.0;
                lights.push(LightPoint {
                    position: dust.position,
                    color: dust.emissive_rgb,
                    scale: dust.scale,
                    intensity: dust.scale * opacity,
                    dust_id: dust.dust_id,
                });
            }
        }
        lights
    }
}

impl Default for DustPool {
    fn default() -> Self {
        Self::new()
    }
}

fn sqrt_f32(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut guess = f32::from_bits((x.to_bits() >> 1) + 0x1FC0_0000);
    for _ in 0..6 {
        guess = 0.5 * (guess + x / guess);
    }
    guess
}

/// Deterministic palette approximation for tile dust colors.
pub fn dust_base_color(dust_id: DustId) -> Color {
    match dust_id.get() {
        1 => Color::rgb(128, 110, 96),
        2 => Color::rgb(92, 148, 72),
        3 => Color::rgb(132, 104, 76),
        5 => Color::rgb(176, 24, 28),
        6 => Color::rgb(120, 120, 124),
        7 => Color::rgb(160, 140, 110),
        43 => Color::rgb(190, 150, 255),
        _ => Color::rgb(150, 150, 150),
    }
}

/// One simulated gore piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gore {
    /// Whether this slot currently contains a live gore piece.
    pub active: bool,
    /// Gore sprite identifier.
    pub gore_id: u16,
    /// World position in pixels.
    pub position: Vec2,
    /// Velocity in pixels per tick.
    pub velocity: Vec2,
    /// Visual rotation in radians.
    pub rotation: f32,
    /// Visual scale multiplier.
    pub scale: f32,
    /// Opacity byte, where 255 is fully opaque.
    pub alpha: u8,
    /// Remaining lifetime in ticks.
    pub time_left: u16,
    /// When true, the gore sticks to the first solid surface it touches.
    pub sticky: bool,
}

impl Gore {
    /// Construct an inactive gore slot.
    pub const fn inactive() -> Self {
        Self {
            active: false,
            gore_id: 0,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            rotation: 0.0,
            scale: 0.0,
            alpha: 0,
            time_left: 0,
            sticky: false,
        }
    }
}

/// Fixed-capacity pool of gore pieces.
#[derive(Clone, Debug, PartialEq)]
pub struct GorePool {
    gore: Vec<Gore>,
}

impl GorePool {
    /// Create a gore pool using the default [`MAX_GORE`] capacity.
    pub fn new() -> Self {
        Self::with_capacity(MAX_GORE)
    }

    /// Create a gore pool with an explicit capacity (clamped to at least one slot).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            gore: vec![Gore::inactive(); cap],
        }
    }

    /// Maximum number of gore slots in this pool.
    pub fn capacity(&self) -> usize {
        self.gore.len()
    }

    /// Number of currently active gore pieces.
    pub fn active_count(&self) -> usize {
        self.gore.iter().filter(|g| g.active).count()
    }

    /// Whether no gore pieces are currently active.
    pub fn is_empty(&self) -> bool {
        self.active_count() == 0
    }

    /// Borrow all slots, including inactive ones.
    pub fn gore(&self) -> &[Gore] {
        &self.gore
    }

    /// Mutably borrow all slots, including inactive ones.
    pub fn gore_mut(&mut self) -> &mut [Gore] {
        &mut self.gore
    }

    fn find_spawn_slot(&self) -> usize {
        if let Some(index) = self.gore.iter().position(|g| !g.active) {
            return index;
        }
        let mut best = 0;
        let mut best_time = u16::MAX;
        for (index, gore) in self.gore.iter().enumerate() {
            if gore.time_left < best_time {
                best_time = gore.time_left;
                best = index;
            }
        }
        best
    }

    /// Place a gore piece into the pool and return its slot index.
    ///
    /// If the pool is full, the piece closest to expiring is recycled.
    pub fn spawn(&mut self, mut gore: Gore) -> usize {
        gore.active = true;
        let slot = self.find_spawn_slot();
        self.gore[slot] = gore;
        slot
    }

    /// Spawn a gore piece with the standard initial opacity and lifetime.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_gore(
        &mut self,
        gore_id: u16,
        position: Vec2,
        velocity: Vec2,
        scale: f32,
        time_left: u16,
        sticky: bool,
    ) -> usize {
        self.spawn(Gore {
            active: true,
            gore_id,
            position,
            velocity,
            rotation: 0.0,
            scale,
            alpha: 255,
            time_left,
            sticky,
        })
    }

    /// Advance every active gore piece, using `tile_is_solid` for collisions.
    pub fn step<F>(&mut self, tile_is_solid: F)
    where
        F: Fn(Vec2) -> bool,
    {
        for gore in &mut self.gore {
            if !gore.active {
                continue;
            }

            gore.time_left = gore.time_left.saturating_sub(1);
            if gore.time_left == 0 {
                gore.active = false;
                gore.alpha = 0;
                gore.velocity = Vec2::ZERO;
                continue;
            }

            let stuck = gore.sticky && tile_is_solid(gore.position);
            if !stuck {
                gore.velocity.y += GORE_GRAVITY;
                gore.velocity.x *= GORE_AIR_DRAG;
                let next = gore.position + gore.velocity;
                if tile_is_solid(next) {
                    if gore.sticky {
                        gore.velocity = Vec2::ZERO;
                    } else {
                        if gore.velocity.y > 0.0 {
                            let bounced = -gore.velocity.y * GORE_BOUNCE;
                            gore.velocity.y = if bounced.abs() < GORE_BOUNCE_MIN_SPEED {
                                0.0
                            } else {
                                bounced
                            };
                        } else {
                            gore.velocity.y = 0.0;
                        }
                        gore.velocity.x *= GORE_GROUND_FRICTION;
                    }
                } else {
                    gore.position = next;
                }
                gore.rotation += gore.velocity.x * GORE_SPIN_FACTOR;
            }

            gore.alpha = if gore.time_left <= GORE_FADE_TICKS {
                ((f32::from(gore.time_left) / f32::from(GORE_FADE_TICKS)) * 255.0).clamp(0.0, 255.0)
                    as u8
            } else {
                255
            };
        }
    }
}

impl Default for GorePool {
    fn default() -> Self {
        Self::new()
    }
}

/// Category of a floating combat text popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatTextKind {
    /// Damage dealt to an enemy.
    DamageEnemy,
    /// Critical damage dealt to an enemy.
    CritEnemy,
    /// Damage taken by the player.
    DamagePlayer,
    /// Life restored to the player.
    HealLife,
    /// Mana restored to the player.
    HealMana,
    /// Non-numeric status message such as a debuff notice.
    StatusNotice,
}

impl CombatTextKind {
    /// Initial vertical pop velocity for this combat text kind.
    pub const fn initial_velocity_y(self) -> f32 {
        match self {
            Self::CritEnemy => COMBAT_TEXT_CRIT_VELOCITY_Y,
            _ => COMBAT_TEXT_VELOCITY_Y,
        }
    }

    /// Total lifetime in ticks before the text disappears.
    pub const fn lifetime(self) -> u16 {
        match self {
            Self::CritEnemy => 120,
            _ => 60,
        }
    }

    /// Base visual scale.
    pub const fn base_scale(self) -> f32 {
        match self {
            Self::CritEnemy => 1.35,
            Self::StatusNotice => 0.9,
            _ => 1.0,
        }
    }

    /// Display color for this combat text kind.
    pub const fn color(self) -> Color {
        match self {
            Self::DamageEnemy => Color::rgb(255, 220, 110),
            Self::CritEnemy => Color::rgb(255, 72, 24),
            Self::DamagePlayer => Color::rgb(255, 90, 90),
            Self::HealLife => Color::rgb(80, 255, 100),
            Self::HealMana => Color::rgb(80, 160, 255),
            Self::StatusNotice => Color::rgb(225, 225, 255),
        }
    }
}

/// One simulated floating combat text popup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombatText {
    /// Whether this slot currently displays an active popup.
    pub active: bool,
    /// Category of the popup.
    pub kind: CombatTextKind,
    /// Numeric value displayed, or zero for a status notice.
    pub value: i32,
    /// World position in pixels.
    pub position: Vec2,
    /// Velocity in pixels per tick.
    pub velocity: Vec2,
    /// Display color.
    pub color: Color,
    /// Visual scale.
    pub scale: f32,
    /// Opacity byte, where 255 is fully opaque.
    pub alpha: u8,
    /// Remaining lifetime in ticks.
    pub life: u16,
    /// Lifetime assigned when spawned.
    pub max_life: u16,
}

impl CombatText {
    /// Construct an inactive combat text slot.
    pub const fn inactive() -> Self {
        Self {
            active: false,
            kind: CombatTextKind::StatusNotice,
            value: 0,
            position: Vec2::ZERO,
            velocity: Vec2::ZERO,
            color: Color::TRANSPARENT,
            scale: 0.0,
            alpha: 0,
            life: 0,
            max_life: 0,
        }
    }
}

/// Fixed-capacity pool of floating combat text popups.
#[derive(Clone, Debug, PartialEq)]
pub struct CombatTextPool {
    texts: Vec<CombatText>,
}

impl CombatTextPool {
    /// Create a combat text pool using the default [`MAX_COMBAT_TEXT`] capacity.
    pub fn new() -> Self {
        Self::with_capacity(MAX_COMBAT_TEXT)
    }

    /// Create a pool with an explicit capacity (clamped to at least one slot).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            texts: vec![CombatText::inactive(); cap],
        }
    }

    /// Maximum number of combat text slots in this pool.
    pub fn capacity(&self) -> usize {
        self.texts.len()
    }

    /// Number of currently active combat texts.
    pub fn active_count(&self) -> usize {
        self.texts.iter().filter(|t| t.active).count()
    }

    /// Whether no combat texts are currently active.
    pub fn is_empty(&self) -> bool {
        self.active_count() == 0
    }

    /// Borrow all slots, including inactive ones.
    pub fn texts(&self) -> &[CombatText] {
        &self.texts
    }

    /// Mutably borrow all slots, including inactive ones.
    pub fn texts_mut(&mut self) -> &mut [CombatText] {
        &mut self.texts
    }

    fn find_spawn_slot(&self) -> usize {
        if let Some(index) = self.texts.iter().position(|t| !t.active) {
            return index;
        }
        let mut best = 0;
        let mut best_life = u16::MAX;
        for (index, text) in self.texts.iter().enumerate() {
            if text.life < best_life {
                best_life = text.life;
                best = index;
            }
        }
        best
    }

    fn has_overlap(&self, position: Vec2) -> bool {
        self.texts.iter().any(|text| {
            text.active
                && (text.position.x - position.x).abs() < COMBAT_TEXT_OVERLAP_X
                && (text.position.y - position.y).abs() < COMBAT_TEXT_OVERLAP_Y
        })
    }

    /// Spawn a combat text popup, nudging it upward to avoid overlapping
    /// already-active nearby text.
    pub fn spawn(&mut self, kind: CombatTextKind, value: i32, mut position: Vec2) -> usize {
        for _ in 0..self.texts.len() {
            if !self.has_overlap(position) {
                break;
            }
            position.y -= COMBAT_TEXT_OVERLAP_NUDGE;
        }

        let life = kind.lifetime();
        let text = CombatText {
            active: true,
            kind,
            value,
            position,
            velocity: Vec2::new(0.0, kind.initial_velocity_y()),
            color: kind.color(),
            scale: kind.base_scale(),
            alpha: 255,
            life,
            max_life: life,
        };
        let slot = self.find_spawn_slot();
        self.texts[slot] = text;
        slot
    }

    /// Advance every active combat text popup.
    pub fn step(&mut self) {
        for text in &mut self.texts {
            if !text.active {
                continue;
            }

            text.life = text.life.saturating_sub(1);
            if text.life == 0 {
                text.active = false;
                text.alpha = 0;
                text.velocity = Vec2::ZERO;
                continue;
            }

            text.velocity.y *= COMBAT_TEXT_DECELERATION;
            text.position = text.position + text.velocity;
            text.alpha = if text.life <= COMBAT_TEXT_FADE_TICKS {
                ((f32::from(text.life) / f32::from(COMBAT_TEXT_FADE_TICKS)) * 255.0)
                    .clamp(0.0, 255.0) as u8
            } else {
                255
            };
        }
    }
}

impl Default for CombatTextPool {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_dust(
        pos: Vec2,
        velocity: Vec2,
        scale: f32,
        no_gravity: bool,
        emissive_rgb: [f32; 3],
    ) -> Dust {
        Dust {
            active: true,
            dust_id: DustId::new(1).unwrap_or(DustId::MIN),
            position: pos,
            velocity,
            scale,
            rotation: 0.0,
            alpha: 255,
            color: Color::rgb(128, 110, 96),
            no_gravity,
            no_light: false,
            fade_in: 0.0,
            emissive_rgb,
        }
    }

    #[test]
    fn dust_gravity_vs_no_gravity() {
        let mut pool = DustPool::with_capacity(4);
        let grav = pool.spawn(simple_dust(
            Vec2::ZERO,
            Vec2::new(0.0, -2.0),
            1.0,
            false,
            [0.0; 3],
        ));
        let float = pool.spawn(simple_dust(
            Vec2::ZERO,
            Vec2::new(0.0, -2.0),
            1.0,
            true,
            [0.0; 3],
        ));

        let lights = pool.step();
        assert!(lights.is_empty());
        let grav_dust = pool.dust()[grav];
        let float_dust = pool.dust()[float];
        assert!(grav_dust.active);
        assert!(float_dust.active);
        assert!(grav_dust.velocity.y > float_dust.velocity.y);
        assert!(float_dust.position.y < grav_dust.position.y);
        assert!(grav_dust.velocity.y > -2.0);
    }

    #[test]
    fn dust_scale_decay_and_deactivation() {
        let mut pool = DustPool::with_capacity(4);
        let short = pool.spawn(simple_dust(Vec2::ZERO, Vec2::ZERO, 0.105, false, [0.0; 3]));
        pool.step();
        assert!(!pool.dust()[short].active);
        assert_eq!(pool.dust()[short].scale, 0.0);
        assert_eq!(pool.dust()[short].alpha, 0);
        assert_eq!(pool.active_count(), 0);

        let long = pool.spawn(simple_dust(
            Vec2::ZERO,
            Vec2::new(0.0, -1.0),
            1.0,
            true,
            [1.0, 0.5, 0.25],
        ));
        let lights = pool.step();
        assert_eq!(lights.len(), 1);
        assert!(pool.dust()[long].active);
        assert!(pool.dust()[long].scale < 1.0);
        for _ in 0..200 {
            pool.step();
        }
        assert!(!pool.dust()[long].active);
        assert_eq!(pool.active_count(), 0);
        assert!(pool.step().is_empty());
    }

    #[test]
    fn dust_full_pool_evicts_smallest_non_emissive() {
        let mut pool = DustPool::with_capacity(3);
        pool.spawn(simple_dust(
            Vec2::new(1.0, 0.0),
            Vec2::ZERO,
            0.6,
            true,
            [0.0; 3],
        ));
        pool.spawn(simple_dust(
            Vec2::new(2.0, 0.0),
            Vec2::ZERO,
            0.7,
            true,
            [0.0; 3],
        ));
        pool.spawn(simple_dust(
            Vec2::new(3.0, 0.0),
            Vec2::ZERO,
            0.8,
            true,
            [1.0, 0.0, 0.0],
        ));

        let new_slot = pool.spawn(simple_dust(
            Vec2::new(4.0, 0.0),
            Vec2::ZERO,
            1.0,
            true,
            [0.0; 3],
        ));
        assert_eq!(pool.active_count(), 3);
        assert_eq!(pool.dust()[new_slot].position.x, 4.0);

        let mut has_1 = false;
        let mut has_2 = false;
        let mut has_3 = false;
        let mut has_4 = false;
        for dust in pool.dust() {
            assert!(dust.active);
            if dust.position.x == 1.0 {
                has_1 = true;
            }
            if dust.position.x == 2.0 {
                has_2 = true;
            }
            if dust.position.x == 3.0 {
                has_3 = true;
            }
            if dust.position.x == 4.0 {
                has_4 = true;
            }
        }
        assert!(!has_1);
        assert!(has_2);
        assert!(has_3);
        assert!(has_4);
    }

    #[test]
    fn dust_full_pool_falls_back_to_smallest_emissive() {
        let mut pool = DustPool::with_capacity(2);
        pool.spawn(simple_dust(
            Vec2::new(1.0, 0.0),
            Vec2::ZERO,
            1.2,
            true,
            [1.0, 0.0, 0.0],
        ));
        pool.spawn(simple_dust(
            Vec2::new(2.0, 0.0),
            Vec2::ZERO,
            0.5,
            true,
            [0.0, 1.0, 0.0],
        ));
        pool.spawn(simple_dust(
            Vec2::new(3.0, 0.0),
            Vec2::ZERO,
            0.9,
            true,
            [0.0; 3],
        ));
        assert_eq!(pool.active_count(), 2);
        let xs: Vec<f32> = pool
            .dust()
            .iter()
            .filter(|d| d.active)
            .map(|d| d.position.x)
            .collect();
        assert!(xs.contains(&1.0));
        assert!(!xs.contains(&2.0));
        assert!(xs.contains(&3.0));
    }

    #[test]
    fn emissive_torch_and_shimmer_light_output() {
        let mut rng = ParticleRng::new(7);

        let mut torch_pool = DustPool::with_capacity(16);
        let spawned = torch_pool.spawn_torch_sparks(Vec2::new(100.0, 50.0), &mut rng);
        assert_eq!(spawned, TORCH_SPARK_COUNT);
        assert_eq!(torch_pool.active_count(), TORCH_SPARK_COUNT);
        let lights = torch_pool.step();
        assert_eq!(lights.len(), TORCH_SPARK_COUNT);
        for light in &lights {
            assert!(light.color[0] > light.color[2]);
            assert!(light.intensity > 0.0);
            assert!((light.position.x - 100.0).abs() < 12.0);
        }

        let mut shimmer_pool = DustPool::with_capacity(16);
        let spawned = shimmer_pool.spawn_shimmer_sparkles(Vec2::new(20.0, 30.0), 6, &mut rng);
        assert_eq!(spawned, 6);
        let lights = shimmer_pool.step();
        assert_eq!(lights.len(), 6);
        for light in &lights {
            assert!(light.color[2] > light.color[0]);
            assert!(light.intensity > 0.0);
        }

        let mut dig_pool = DustPool::with_capacity(16);
        dig_pool.spawn_tile_dig_burst(
            Vec2::new(5.0, 5.0),
            DustId::new(1).unwrap_or(DustId::MIN),
            5,
            &mut rng,
        );
        assert!(dig_pool.step().is_empty());

        let mut dark = simple_dust(Vec2::new(1.0, 1.0), Vec2::ZERO, 1.0, true, [1.0, 1.0, 1.0]);
        dark.no_light = true;
        let mut dark_pool = DustPool::with_capacity(2);
        dark_pool.spawn(dark);
        assert!(dark_pool.step().is_empty());
    }

    #[test]
    fn gore_bounce_friction_and_spin() {
        let mut pool = GorePool::with_capacity(4);
        let slot = pool.spawn_gore(
            3,
            Vec2::new(20.0, 97.0),
            Vec2::new(4.0, 4.0),
            1.0,
            200,
            false,
        );
        pool.step(|p| p.y >= 100.0);
        let gore = pool.gore()[slot];
        assert!(gore.active);
        assert!(gore.velocity.y < 0.0);
        assert!(gore.velocity.x < 4.0 * 0.8);
        assert_eq!(gore.position, Vec2::new(20.0, 97.0));
        assert!(gore.rotation > 0.0);

        let mut air = GorePool::with_capacity(4);
        let slow = air.spawn_gore(1, Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 1.0, 100, false);
        let fast = air.spawn_gore(1, Vec2::new(0.0, 0.0), Vec2::new(3.0, 0.0), 1.0, 100, false);
        air.step(|_| false);
        let slow_rot = air.gore()[slow].rotation;
        let fast_rot = air.gore()[fast].rotation;
        assert!(slow_rot > 0.0);
        assert!((fast_rot - slow_rot * 3.0).abs() < 1.0e-4);
    }

    #[test]
    fn gore_sticky_stops_on_solid_floor() {
        let mut pool = GorePool::with_capacity(2);
        let slot = pool.spawn_gore(
            1,
            Vec2::new(10.0, 97.0),
            Vec2::new(2.0, 4.0),
            1.0,
            100,
            true,
        );
        pool.step(|p| p.y >= 100.0);
        let gore = pool.gore()[slot];
        assert!(gore.active);
        assert_eq!(gore.velocity, Vec2::ZERO);
        assert_eq!(gore.position, Vec2::new(10.0, 97.0));
    }

    #[test]
    fn gore_fade_out_lifecycle() {
        let mut pool = GorePool::with_capacity(2);
        let slot = pool.spawn_gore(2, Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 1.0, 90, false);
        for _ in 0..30 {
            pool.step(|_| false);
        }
        let gore = pool.gore()[slot];
        assert!(gore.active);
        assert_eq!(gore.time_left, 60);
        assert_eq!(gore.alpha, 255);

        pool.step(|_| false);
        let gore = pool.gore()[slot];
        assert!(gore.active);
        assert_eq!(gore.time_left, 59);
        assert!(gore.alpha < 255);
        assert!(gore.alpha > 0);

        for _ in 0..100 {
            if !pool.gore()[slot].active {
                break;
            }
            pool.step(|_| false);
        }
        let gore = pool.gore()[slot];
        assert!(!gore.active);
        assert_eq!(gore.time_left, 0);
        assert_eq!(gore.alpha, 0);
    }

    #[test]
    fn combat_text_crit_vs_normal() {
        let mut pool = CombatTextPool::with_capacity(8);
        let normal = pool.spawn(CombatTextKind::DamageEnemy, 42, Vec2::ZERO);
        let crit = pool.spawn(CombatTextKind::CritEnemy, 99, Vec2::new(100.0, 0.0));

        let normal_text = pool.texts()[normal];
        let crit_text = pool.texts()[crit];
        assert_eq!(normal_text.value, 42);
        assert_eq!(crit_text.value, 99);
        assert_eq!(normal_text.velocity.y, COMBAT_TEXT_VELOCITY_Y);
        assert_eq!(crit_text.velocity.y, COMBAT_TEXT_CRIT_VELOCITY_Y);
        assert_eq!(normal_text.life, 60);
        assert_eq!(crit_text.life, 120);
        assert_eq!(normal_text.max_life, 60);
        assert_eq!(crit_text.max_life, 120);
        assert!(crit_text.scale > normal_text.scale);
        assert!(crit_text.color.r > 200);
        assert!(crit_text.color.r > crit_text.color.g);
        assert!(crit_text.color.g > crit_text.color.b);
        assert_eq!(normal_text.alpha, 255);

        pool.step();
        let normal_text = pool.texts()[normal];
        let crit_text = pool.texts()[crit];
        assert!(normal_text.velocity.y > COMBAT_TEXT_VELOCITY_Y);
        assert!(crit_text.velocity.y > COMBAT_TEXT_CRIT_VELOCITY_Y);
        assert!(normal_text.position.y < 0.0);
        assert!(crit_text.position.y < 0.0);
        assert_eq!(normal_text.color, CombatTextKind::DamageEnemy.color());
    }

    #[test]
    fn combat_text_heal_colors() {
        let life = CombatTextKind::HealLife.color();
        assert!(life.g > life.r);
        assert!(life.g > life.b);
        let mana = CombatTextKind::HealMana.color();
        assert!(mana.b > mana.r);
        assert!(mana.b > mana.g);
    }

    #[test]
    fn combat_text_anti_overlap_nudging() {
        let mut pool = CombatTextPool::with_capacity(8);
        let first = pool.spawn(CombatTextKind::DamageEnemy, 10, Vec2::new(50.0, 100.0));
        let second = pool.spawn(CombatTextKind::DamageEnemy, 11, Vec2::new(50.0, 100.0));
        let third = pool.spawn(CombatTextKind::DamageEnemy, 12, Vec2::new(50.0, 100.0));
        let far = pool.spawn(CombatTextKind::DamageEnemy, 13, Vec2::new(200.0, 100.0));

        assert_eq!(pool.texts()[first].position.y, 100.0);
        assert_eq!(pool.texts()[second].position.y, 78.0);
        assert_eq!(pool.texts()[third].position.y, 56.0);
        assert_eq!(pool.texts()[far].position.y, 100.0);
        assert!(pool.texts()[second].position.y < pool.texts()[first].position.y);
    }

    #[test]
    fn combat_text_fade_out_lifecycle() {
        let mut pool = CombatTextPool::with_capacity(2);
        let slot = pool.spawn(CombatTextKind::DamagePlayer, 5, Vec2::new(200.0, 200.0));
        for _ in 0..50 {
            pool.step();
        }
        let text = pool.texts()[slot];
        assert!(text.active);
        assert_eq!(text.life, 10);
        assert!(text.alpha < 255);
        assert!(text.alpha > 0);

        for _ in 0..9 {
            pool.step();
        }
        let text = pool.texts()[slot];
        assert!(text.active);
        assert_eq!(text.life, 1);
        pool.step();
        let text = pool.texts()[slot];
        assert!(!text.active);
        assert_eq!(text.life, 0);
        assert_eq!(text.alpha, 0);
        assert_eq!(pool.active_count(), 0);
    }

    #[test]
    fn deterministic_reproducibility() {
        let seed = 0x1234_5678_9ABC_DEF0;
        let mut rng_a = ParticleRng::new(seed);
        let mut rng_b = ParticleRng::new(seed);
        assert_eq!(rng_a, rng_b);
        assert_eq!(rng_a.next_u64(), rng_b.next_u64());
        assert_ne!(
            ParticleRng::new(1).next_u64(),
            ParticleRng::new(2).next_u64()
        );

        let mut pool_a = DustPool::with_capacity(64);
        let mut pool_b = DustPool::with_capacity(64);
        let dirt = DustId::new(1).unwrap_or(DustId::MIN);
        for _ in 0..3 {
            let pos = Vec2::new(12.0, 34.0);
            pool_a.spawn_tile_dig_burst(pos, dirt, 8, &mut rng_a);
            pool_b.spawn_tile_dig_burst(pos, dirt, 8, &mut rng_b);
            pool_a.spawn_torch_sparks(pos, &mut rng_a);
            pool_b.spawn_torch_sparks(pos, &mut rng_b);
            pool_a.spawn_blood_splatter(pos, Vec2::new(1.0, 0.25), 5, &mut rng_a);
            pool_b.spawn_blood_splatter(pos, Vec2::new(1.0, 0.25), 5, &mut rng_b);
            pool_a.spawn_shimmer_sparkles(pos, 6, &mut rng_a);
            pool_b.spawn_shimmer_sparkles(pos, 6, &mut rng_b);
        }
        assert_eq!(rng_a, rng_b);
        assert_eq!(pool_a, pool_b);

        for _ in 0..10 {
            let lights_a = pool_a.step();
            let lights_b = pool_b.step();
            assert_eq!(lights_a, lights_b);
        }
        assert_eq!(pool_a, pool_b);

        let mut gore_a = GorePool::with_capacity(8);
        let mut gore_b = GorePool::with_capacity(8);
        let slot_a = gore_a.spawn_gore(
            4,
            Vec2::new(5.0, 6.0),
            Vec2::new(2.0, -3.0),
            1.0,
            120,
            false,
        );
        let slot_b = gore_b.spawn_gore(
            4,
            Vec2::new(5.0, 6.0),
            Vec2::new(2.0, -3.0),
            1.0,
            120,
            false,
        );
        assert_eq!(slot_a, slot_b);
        for _ in 0..20 {
            gore_a.step(|p| p.y >= 100.0);
            gore_b.step(|p| p.y >= 100.0);
        }
        assert_eq!(gore_a, gore_b);

        let mut text_a = CombatTextPool::with_capacity(4);
        let mut text_b = CombatTextPool::with_capacity(4);
        let ta = text_a.spawn(CombatTextKind::CritEnemy, 123, Vec2::new(7.0, 8.0));
        let tb = text_b.spawn(CombatTextKind::CritEnemy, 123, Vec2::new(7.0, 8.0));
        assert_eq!(ta, tb);
        for _ in 0..30 {
            text_a.step();
            text_b.step();
        }
        assert_eq!(text_a, text_b);
    }
}
