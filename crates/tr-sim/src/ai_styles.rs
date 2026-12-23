//! Deterministic extended vanilla enemy and weapon/projectile AI styles.

use alloc::vec::Vec;
use tr_core::{IVec2, Vec2};

use crate::tiles::{LiquidKind, TILE_SIZE_F32, TileCell, WorldTiles};

const TILE: f32 = TILE_SIZE_F32;
const GRAVITY: f32 = 0.4;
const MAX_FALL: f32 = 10.0;
const HIT_RADIUS: f32 = 16.0;

pub const MIMIC_WAKE_RADIUS: f32 = 8.0 * TILE_SIZE_F32;
pub const GOBLIN_TELEPORT_PERIOD: u32 = 180;
pub const HARPY_FEATHER_PERIOD: u32 = 90;
pub const HARPY_ALTITUDE: f32 = 6.0 * TILE_SIZE_F32;
pub const JELLY_PULSE_PERIOD: u32 = 48;
pub const JELLY_PULSE_ACTIVE: u32 = 16;
pub const JELLY_SHOCK_PERIOD: u32 = 120;
pub const JELLY_SHOCK_ACTIVE: u32 = 24;
pub const GRANITE_SHELL_TICKS: u32 = 90;
pub const UNICORN_CHARGE_SPEED: f32 = 6.4;
pub const WYVERN_PERIOD: u32 = 200;
pub const DARK_CASTER_CYCLE_TICKS: u32 = 180;
pub const DARK_CASTER_PAUSE_TICKS: u32 = 24;
pub const MAN_EATER_VINE_LENGTH: f32 = 10.0 * TILE_SIZE_F32;
pub const MAN_EATER_LUNGE_SPEED: f32 = 4.2;
pub const MAN_EATER_RETRACT_SPEED: f32 = 3.0;
pub const WALL_SPIDER_WALK_SPEED: f32 = 2.8;
pub const WALL_SPIDER_CLIMB_SPEED: f32 = 2.2;
pub const BIOME_MIMIC_LUNGE_TICKS: u32 = 42;
pub const BIOME_MIMIC_SLAM_TICKS: u32 = 46;
pub const BIOME_MIMIC_SLAM_HANG_TICKS: u32 = 14;
pub const BIOME_MIMIC_SHIELD_TICKS: u32 = 30;
pub const ANTLION_SHOOT_PERIOD: u32 = 80;
pub const ANTLION_RANGE: f32 = 40.0 * TILE_SIZE_F32;
pub const ANTLION_ARC_GRAVITY: f32 = 0.16;
pub const WRAITH_GHOST_BOB_PERIOD: u32 = 64;
pub const WRAITH_GHOST_BOB_AMPLITUDE: f32 = 1.2;
pub const FLYING_FISH_SPEED: f32 = 3.2;
pub const FLYING_FISH_BOB_PERIOD: u32 = 60;
pub const FLYING_FISH_BOB_AMPLITUDE: f32 = 36.0;

pub const YOYO_MAX_REACH: f32 = 200.0;
pub const YOYO_DURATION_TICKS: u32 = 300;
pub const YOYO_RETRACT_RADIUS: f32 = 16.0;
pub const WHIP_SEGMENTS: usize = 12;
pub const WHIP_SWING_TICKS: u32 = 18;
pub const WHIP_REACH: f32 = 176.0;
pub const WHIP_TAG_DAMAGE: i32 = 4;
pub const FLAIL_LAUNCH_TICKS: u32 = 18;
pub const FLAIL_SPIN_TICKS: u32 = 45;
pub const FLAIL_CHAIN_LENGTH: f32 = 208.0;
pub const FLAIL_LAUNCH_SPEED: f32 = 9.0;
pub const HOMING_RANGE: f32 = 400.0;
pub const HOMING_SPEED: f32 = 6.0;
pub const MINION_AGGRO_RANGE: f32 = 240.0;
pub const MINION_LEASH_RANGE: f32 = 320.0;
pub const MINION_ORBIT_RADIUS: f32 = 28.0;
pub const MINION_BEHIND_DISTANCE: f32 = 44.0;
pub const MINION_DASH_SPEED: f32 = 7.0;
pub const LASER_MAX_RANGE: f32 = 640.0;
pub const BOOMERANG_OUTBOUND_TICKS: u32 = 24;
pub const BOOMERANG_SPEED: f32 = 9.0;
pub const BOOMERANG_RETURN_SPEED: f32 = 12.0;
pub const BOOMERANG_RETURN_RADIUS: f32 = 20.0;
pub const SPEAR_SWING_TICKS: u32 = 24;
pub const SPEAR_REACH: f32 = 132.0;
pub const MAGIC_MISSILE_CHANNEL_SPEED: f32 = 5.0;
pub const MAGIC_MISSILE_MAX_SPEED: f32 = 12.0;
pub const MAGIC_MISSILE_RELEASE_ACCEL: f32 = 0.8;
pub const BOUNCY_EXPLOSIVE_GRAVITY: f32 = 0.32;
pub const BOUNCY_EXPLOSIVE_THROW_SPEED: f32 = 6.5;
pub const BOUNCY_EXPLOSIVE_FUSE_TICKS: u32 = 120;
pub const BOUNCY_EXPLOSIVE_BLAST_RADIUS: f32 = 96.0;
pub const BOUNCY_EXPLOSIVE_BOUNCE_DAMPING: f32 = 0.45;
pub const SENTRY_TURRET_RANGE: f32 = 480.0;
pub const SENTRY_FIRE_PERIOD: u32 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExtendedEnemyStyle {
    Mimic,
    GoblinSorcerer,
    SpiderWallClimber,
    Swimmer,
    Jellyfish,
    Harpy,
    Wyvern,
    Wraith,
    GraniteGolem,
    Unicorn,
    DarkCaster,
    ManEaterPlant,
    WallSpider,
    BiomeMimic,
    AntlionShooter,
    WraithGhost,
    FlyingFish,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnemyBody {
    pub position: Vec2,
    pub velocity: Vec2,
    pub width: f32,
    pub height: f32,
    pub facing: i8,
    pub on_ground: bool,
    pub wet: bool,
    pub crawling: bool,
    pub life: i32,
    pub damaged_this_tick: bool,
    pub awake: bool,
    pub hidden: bool,
    pub invulnerable: bool,
    pub pulse_active: bool,
    pub shock_glow: bool,
    pub ai_timer: u32,
    pub state_timer: u32,
}

impl EnemyBody {
    pub fn new(position: Vec2, life: i32) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            width: 32.0,
            height: 32.0,
            facing: 1,
            on_ground: false,
            wet: false,
            crawling: false,
            life,
            damaged_this_tick: false,
            awake: false,
            hidden: false,
            invulnerable: false,
            pulse_active: false,
            shock_glow: false,
            ai_timer: 0,
            state_timer: 0,
        }
    }

    pub fn take_damage(&mut self, amount: i32) {
        if amount <= 0 || self.invulnerable {
            return;
        }
        self.life = (self.life - amount).max(0);
        self.damaged_this_tick = true;
    }

    pub fn is_alive(&self) -> bool {
        self.life > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnemyShotKind {
    ChaosBall,
    Feather,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnemyShot {
    pub kind: EnemyShotKind,
    pub position: Vec2,
    pub velocity: Vec2,
    pub damage: i32,
    pub ignore_tiles: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnemyStepResult {
    pub shots: Vec<EnemyShot>,
    pub teleported: bool,
    pub woke: bool,
}

pub fn step_enemy_style(
    body: &mut EnemyBody,
    style: ExtendedEnemyStyle,
    world: &WorldTiles,
    player: Vec2,
) -> EnemyStepResult {
    let mut result = EnemyStepResult::default();
    body.ai_timer = body.ai_timer.wrapping_add(1);
    match style {
        ExtendedEnemyStyle::Mimic => step_mimic(body, world, player, &mut result),
        ExtendedEnemyStyle::GoblinSorcerer => step_goblin(body, world, player, &mut result),
        ExtendedEnemyStyle::SpiderWallClimber => step_spider(body, world, player),
        ExtendedEnemyStyle::Swimmer => step_swimmer(body, world, player),
        ExtendedEnemyStyle::Jellyfish => step_jellyfish(body, world, player),
        ExtendedEnemyStyle::Harpy => step_harpy(body, world, player, &mut result),
        ExtendedEnemyStyle::Wyvern => step_wyvern(body, world, player),
        ExtendedEnemyStyle::Wraith => step_wraith(body, world, player),
        ExtendedEnemyStyle::GraniteGolem => step_granite(body, world, player),
        ExtendedEnemyStyle::Unicorn => step_unicorn(body, world, player),
        ExtendedEnemyStyle::DarkCaster => step_dark_caster(body, world, player, &mut result),
        ExtendedEnemyStyle::ManEaterPlant => step_man_eater(body, player),
        ExtendedEnemyStyle::WallSpider => step_wall_spider(body, world, player),
        ExtendedEnemyStyle::BiomeMimic => step_biome_mimic(body, world, player, &mut result),
        ExtendedEnemyStyle::AntlionShooter => step_antlion(body, world, player, &mut result),
        ExtendedEnemyStyle::WraithGhost => step_wraith_ghost(body, world, player),
        ExtendedEnemyStyle::FlyingFish => step_flying_fish(body, world, player),
    }
    body.damaged_this_tick = false;
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExtendedProjStyle {
    Yoyo,
    Whip,
    Flail,
    HomingRocket,
    SummonMinion,
    PiercingLaser,
    Boomerang,
    Spear,
    MagicMissile,
    BouncyExplosive,
    SentryTurret,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnemyTarget {
    pub position: Vec2,
    pub active: bool,
}

impl EnemyTarget {
    pub fn new(position: Vec2) -> Self {
        Self {
            position,
            active: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeaponProjState {
    pub position: Vec2,
    pub velocity: Vec2,
    pub age: u32,
    pub duration: u32,
    pub phase: u8,
    pub phase_timer: u32,
    pub finished: bool,
}

impl WeaponProjState {
    pub fn new(position: Vec2) -> Self {
        Self {
            position,
            velocity: Vec2::ZERO,
            age: 0,
            duration: YOYO_DURATION_TICKS,
            phase: 0,
            phase_timer: 0,
            finished: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeaponStepResult {
    pub hit_points: Vec<Vec2>,
    pub hit_targets: Vec<usize>,
    pub tagged: bool,
    pub tag_damage: i32,
    pub finished: bool,
}

pub fn step_weapon_proj(
    state: &mut WeaponProjState,
    style: ExtendedProjStyle,
    owner: Vec2,
    aim: Vec2,
    world: &WorldTiles,
    targets: &[EnemyTarget],
) -> WeaponStepResult {
    let mut result = WeaponStepResult::default();
    if state.finished {
        result.finished = true;
        return result;
    }
    state.age = state.age.wrapping_add(1);
    match style {
        ExtendedProjStyle::Yoyo => step_yoyo(state, owner, aim),
        ExtendedProjStyle::Whip => step_whip(state, owner, aim, targets, &mut result),
        ExtendedProjStyle::Flail => step_flail(state, owner, aim, world),
        ExtendedProjStyle::HomingRocket => {
            step_homing(state, owner, aim, world, targets, &mut result)
        }
        ExtendedProjStyle::SummonMinion => step_minion(state, owner, aim, targets, &mut result),
        ExtendedProjStyle::PiercingLaser => {
            step_laser(state, owner, aim, world, targets, &mut result)
        }
        ExtendedProjStyle::Boomerang => {
            step_boomerang(state, owner, aim, world, targets, &mut result)
        }
        ExtendedProjStyle::Spear => step_spear(state, owner, aim, targets, &mut result),
        ExtendedProjStyle::MagicMissile => {
            step_magic_missile(state, owner, aim, world, targets, &mut result)
        }
        ExtendedProjStyle::BouncyExplosive => {
            step_bouncy_explosive(state, owner, aim, world, targets, &mut result)
        }
        ExtendedProjStyle::SentryTurret => step_sentry_turret(state, world, targets, &mut result),
    }
    result.finished = state.finished;
    result
}

// --- Enemy styles -----------------------------------------------------------

fn step_mimic(b: &mut EnemyBody, w: &WorldTiles, p: Vec2, r: &mut EnemyStepResult) {
    if !b.awake {
        b.hidden = true;
        b.velocity = Vec2::ZERO;
        let reach = MIMIC_WAKE_RADIUS * MIMIC_WAKE_RADIUS;
        if b.damaged_this_tick || (p - b.position).length_squared() <= reach {
            b.awake = true;
            b.hidden = false;
            r.woke = true;
            b.velocity.y = -5.4;
        }
    }
    if b.awake {
        let dir = if p.x >= b.position.x { 1.0 } else { -1.0 };
        b.facing = if dir > 0.0 { 1 } else { -1 };
        b.velocity.x = approach_f32(b.velocity.x, dir * 4.4, 0.6);
        if b.on_ground {
            b.velocity.y = -5.4;
        }
        b.velocity.y = (b.velocity.y + 0.32).min(9.0);
        move_body(b, w, true);
    }
}

fn step_goblin(b: &mut EnemyBody, w: &WorldTiles, p: Vec2, r: &mut EnemyStepResult) {
    let dir = direction_or(b.position, p, Vec2::new(1.0, 0.0));
    b.facing = if dir.x >= 0.0 { 1 } else { -1 };
    if b.ai_timer >= GOBLIN_TELEPORT_PERIOD {
        b.ai_timer = 0;
        if let Some(pos) = open_tile_near(w, p) {
            b.position = pos;
            b.velocity = Vec2::ZERO;
            r.teleported = true;
        }
        let aim = direction_or(b.position, p, Vec2::new(1.0, 0.0));
        const COS: f32 = 0.968_912_4;
        const SIN: f32 = 0.247_404;
        for d in [rotate_vec(aim, COS, -SIN), aim, rotate_vec(aim, COS, SIN)] {
            r.shots.push(EnemyShot {
                kind: EnemyShotKind::ChaosBall,
                position: b.position,
                velocity: d * 5.5,
                damage: 22,
                ignore_tiles: true,
            });
        }
    } else {
        let delta = p - b.position;
        if delta.length_squared() > 36.0 * TILE * TILE {
            b.velocity = approach_vec(b.velocity, dir * 1.4, 0.2);
        } else {
            b.velocity = b.velocity * 0.85;
        }
        move_body(b, w, false);
    }
}

fn step_spider(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    b.crawling = overlaps_background_wall(w, b);
    let delta = p - b.position;
    b.facing = if delta.x >= 0.0 { 1 } else { -1 };
    if b.crawling {
        let desired = direction_or(b.position, p, Vec2::new(1.0, 0.0)) * 1.8;
        b.velocity = approach_vec(b.velocity, desired, 0.3);
        move_body(b, w, true);
        b.on_ground = false;
    } else {
        let vx = if delta.x >= 0.0 { 2.6 } else { -2.6 };
        b.velocity.x = approach_f32(b.velocity.x, vx, 0.25);
        b.velocity.y = (b.velocity.y + GRAVITY).min(MAX_FALL);
        move_body(b, w, true);
    }
}

fn step_swimmer(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    b.wet = overlaps_water(w, b);
    let delta = p - b.position;
    b.facing = if delta.x >= 0.0 { 1 } else { -1 };
    if b.wet {
        let desired = direction_or(b.position, p, Vec2::new(1.0, 0.0)) * 3.2;
        b.velocity = approach_vec(b.velocity, desired, 0.35);
    } else {
        let vx = if delta.x >= 0.0 { 0.55 } else { -0.55 };
        b.velocity.x = approach_f32(b.velocity.x, vx, 0.08);
        b.velocity.y = (b.velocity.y + GRAVITY).min(MAX_FALL);
        if b.on_ground && b.ai_timer % 24 == 1 {
            b.velocity.y = -2.4;
        }
    }
    move_body(b, w, true);
}

fn step_jellyfish(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    b.pulse_active = b.ai_timer % JELLY_PULSE_PERIOD < JELLY_PULSE_ACTIVE;
    b.shock_glow = b.ai_timer % JELLY_SHOCK_PERIOD < JELLY_SHOCK_ACTIVE;
    let dir = direction_or(b.position, p, Vec2::new(0.0, -1.0));
    b.facing = if dir.x >= 0.0 { 1 } else { -1 };
    if b.pulse_active {
        b.velocity = limit_length(b.velocity + dir * 0.22, 2.4);
    } else {
        b.velocity = b.velocity * 0.9;
    }
    move_body(b, w, false);
}

fn step_harpy(b: &mut EnemyBody, w: &WorldTiles, p: Vec2, r: &mut EnemyStepResult) {
    let target = Vec2::new(p.x, p.y - HARPY_ALTITUDE);
    let desired = limit_length((target - b.position) * 0.12, 3.2);
    b.velocity = approach_vec(b.velocity, desired, 0.25);
    b.facing = if p.x >= b.position.x { 1 } else { -1 };
    move_body(b, w, false);
    if b.ai_timer >= HARPY_FEATHER_PERIOD {
        b.ai_timer = 0;
        let aim = direction_or(b.position, p, Vec2::new(b.facing as f32, 0.0));
        const COS: f32 = 0.992_808_6;
        const SIN: f32 = 0.119_712_2;
        let mut d = rotate_vec(rotate_vec(aim, COS, -SIN), COS, -SIN);
        for _ in 0..5 {
            r.shots.push(EnemyShot {
                kind: EnemyShotKind::Feather,
                position: b.position,
                velocity: d * 5.0,
                damage: 12,
                ignore_tiles: false,
            });
            d = rotate_vec(d, COS, SIN);
        }
    }
}

fn step_wyvern(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    let wave = sin_lut(b.ai_timer % WYVERN_PERIOD, WYVERN_PERIOD);
    let target_y = p.y - 12.0 * TILE + wave * 4.0 * TILE;
    let vx = ((p.x - b.position.x) * 0.08).clamp(-5.0, 5.0);
    let vy = ((target_y - b.position.y) * 0.1).clamp(-4.5, 4.5);
    b.velocity.x = approach_f32(b.velocity.x, vx, 0.2);
    b.velocity.y = approach_f32(b.velocity.y, vy, 0.18);
    b.facing = if b.velocity.x >= 0.0 { 1 } else { -1 };
    move_body(b, w, false);
}

fn step_wraith(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    let dir = direction_or(b.position, p, Vec2::new(1.0, 0.0));
    b.velocity = approach_vec(b.velocity, dir * 2.2, 0.12);
    b.facing = if dir.x >= 0.0 { 1 } else { -1 };
    move_body(b, w, false);
}

fn step_granite(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    if b.invulnerable {
        b.velocity = Vec2::ZERO;
        b.state_timer = b.state_timer.saturating_sub(1);
        if b.state_timer == 0 {
            b.invulnerable = false;
        }
        return;
    }
    if b.damaged_this_tick {
        b.invulnerable = true;
        b.state_timer = GRANITE_SHELL_TICKS;
        b.velocity = Vec2::ZERO;
        return;
    }
    let dir = if p.x >= b.position.x { 1.0 } else { -1.0 };
    b.facing = if dir > 0.0 { 1 } else { -1 };
    b.velocity.x = approach_f32(b.velocity.x, dir * 1.9, 0.18);
    b.velocity.y = (b.velocity.y + GRAVITY).min(MAX_FALL);
    move_body(b, w, true);
}

fn step_unicorn(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    let dir = if p.x >= b.position.x { 1.0 } else { -1.0 };
    b.facing = if dir > 0.0 { 1 } else { -1 };
    let flat = b.on_ground && flat_ground_ahead(w, b, dir);
    let (speed, accel) = if flat {
        (UNICORN_CHARGE_SPEED, 0.22)
    } else {
        (1.8, 0.12)
    };
    b.velocity.x = approach_f32(b.velocity.x, dir * speed, accel);
    b.velocity.y = (b.velocity.y + GRAVITY).min(MAX_FALL);
    move_body(b, w, true);
}

fn step_dark_caster(b: &mut EnemyBody, w: &WorldTiles, p: Vec2, r: &mut EnemyStepResult) {
    let cycle = b.ai_timer % DARK_CASTER_CYCLE_TICKS;
    let burst_tick = 1 + DARK_CASTER_PAUSE_TICKS;
    let dir = direction_or(b.position, p, Vec2::new(1.0, 0.0));
    b.facing = if dir.x >= 0.0 { 1 } else { -1 };
    if cycle == 1 {
        if let Some(pos) = open_tile_near(w, p) {
            b.position = pos;
            b.velocity = Vec2::ZERO;
            r.teleported = true;
        }
        b.state_timer = DARK_CASTER_PAUSE_TICKS;
    }
    if cycle <= burst_tick {
        b.velocity = Vec2::ZERO;
        b.state_timer = DARK_CASTER_PAUSE_TICKS.saturating_sub(cycle.saturating_sub(1));
        if cycle == burst_tick {
            let aim = direction_or(b.position, p, Vec2::new(b.facing as f32, 0.0));
            const COS: f32 = 0.968_912_4;
            const SIN: f32 = 0.247_404;
            for shot_dir in [rotate_vec(aim, COS, -SIN), aim, rotate_vec(aim, COS, SIN)] {
                r.shots.push(EnemyShot {
                    kind: EnemyShotKind::ChaosBall,
                    position: b.position,
                    velocity: shot_dir * 5.8,
                    damage: 24,
                    ignore_tiles: true,
                });
            }
        }
    } else {
        let hover = Vec2::new(dir.x * 0.18, sin_lut(b.ai_timer % 90, 90) * 0.35);
        b.velocity = approach_vec(b.velocity, hover, 0.05);
        move_body(b, w, false);
    }
}

fn step_man_eater(b: &mut EnemyBody, p: Vec2) {
    let anchor = b.position - b.velocity;
    let delta = p - anchor;
    let dist = length(delta);
    let (desired, speed) = if dist <= MAN_EATER_VINE_LENGTH && dist > 1.0e-4 {
        (delta, MAN_EATER_LUNGE_SPEED)
    } else {
        (Vec2::ZERO, MAN_EATER_RETRACT_SPEED)
    };
    let mut extension = approach_vec(b.velocity, desired, speed);
    extension = limit_length(extension, MAN_EATER_VINE_LENGTH);
    b.position = anchor + extension;
    b.velocity = extension;
    if extension.x.abs() > 0.1 {
        b.facing = if extension.x > 0.0 { 1 } else { -1 };
    }
    b.on_ground = false;
    b.crawling = false;
}

fn step_wall_spider(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    let wall_here = overlaps_background_wall(w, b);
    let ahead_center = b.position + Vec2::new(b.facing as f32 * TILE * 0.5, 0.0);
    let wall_ahead = any_overlap(w, ahead_center, b.width, b.height, |cell| {
        cell.wall.is_some()
    });
    b.crawling = wall_here || (b.crawling && wall_ahead);
    let dir = direction_or(b.position, p, Vec2::new(b.facing as f32, 0.0));
    b.facing = if dir.x >= 0.0 { 1 } else { -1 };
    if b.crawling {
        let desired = dir * WALL_SPIDER_CLIMB_SPEED;
        b.velocity = approach_vec(b.velocity, desired, 0.22);
        move_body(b, w, true);
        b.on_ground = false;
    } else {
        let vx = if p.x >= b.position.x {
            WALL_SPIDER_WALK_SPEED
        } else {
            -WALL_SPIDER_WALK_SPEED
        };
        b.velocity.x = approach_f32(b.velocity.x, vx, 0.18);
        b.velocity.y = (b.velocity.y + GRAVITY).min(MAX_FALL);
        move_body(b, w, true);
    }
}

fn begin_biome_mimic_lunge(b: &mut EnemyBody, p: Vec2) {
    let dir_x = if p.x >= b.position.x { 1.0 } else { -1.0 };
    b.facing = if dir_x > 0.0 { 1 } else { -1 };
    b.pulse_active = true;
    b.shock_glow = false;
    b.invulnerable = false;
    b.state_timer = BIOME_MIMIC_LUNGE_TICKS;
    b.velocity = Vec2::new(dir_x * 6.4, -5.8);
}

fn step_biome_mimic(b: &mut EnemyBody, w: &WorldTiles, p: Vec2, r: &mut EnemyStepResult) {
    if !b.awake {
        b.hidden = true;
        b.velocity = Vec2::ZERO;
        b.pulse_active = false;
        b.shock_glow = false;
        b.invulnerable = false;
        let reach = MIMIC_WAKE_RADIUS * MIMIC_WAKE_RADIUS;
        if b.damaged_this_tick || (p - b.position).length_squared() <= reach {
            b.awake = true;
            b.hidden = false;
            r.woke = true;
            begin_biome_mimic_lunge(b, p);
        } else {
            return;
        }
    }
    b.state_timer = b.state_timer.saturating_sub(1);
    if b.state_timer == 0 {
        if b.invulnerable {
            begin_biome_mimic_lunge(b, p);
        } else if b.shock_glow {
            b.shock_glow = false;
            b.pulse_active = false;
            b.invulnerable = true;
            b.state_timer = BIOME_MIMIC_SHIELD_TICKS;
            b.velocity = Vec2::ZERO;
        } else if b.pulse_active {
            b.pulse_active = false;
            b.shock_glow = true;
            b.state_timer = BIOME_MIMIC_SLAM_TICKS;
            b.velocity = Vec2::new(0.0, -6.8);
        } else {
            begin_biome_mimic_lunge(b, p);
        }
    }
    if b.invulnerable {
        b.velocity = Vec2::ZERO;
        return;
    }
    let dir_x = if p.x >= b.position.x { 1.0 } else { -1.0 };
    b.facing = if dir_x > 0.0 { 1 } else { -1 };
    if b.shock_glow {
        b.velocity.x = approach_f32(b.velocity.x, 0.0, 0.4);
        if b.state_timer > BIOME_MIMIC_SLAM_HANG_TICKS {
            b.velocity.y = (b.velocity.y + 0.22).min(6.0);
        } else {
            b.velocity.y = approach_f32(b.velocity.y, 13.5, 3.0);
        }
        move_body(b, w, true);
    } else {
        b.velocity.x = approach_f32(b.velocity.x, dir_x * 6.0, 0.5);
        b.velocity.y = (b.velocity.y + 0.3).min(10.0);
        move_body(b, w, true);
    }
}

fn step_antlion(b: &mut EnemyBody, w: &WorldTiles, p: Vec2, r: &mut EnemyStepResult) {
    b.velocity.x = 0.0;
    b.velocity.y = (b.velocity.y + GRAVITY).min(MAX_FALL);
    move_body(b, w, true);
    if b.on_ground {
        b.velocity.y = 0.0;
    }
    let delta = p - b.position;
    b.facing = if delta.x >= 0.0 { 1 } else { -1 };
    if b.ai_timer >= ANTLION_SHOOT_PERIOD && delta.length_squared() <= ANTLION_RANGE * ANTLION_RANGE
    {
        b.ai_timer = 0;
        let flight = (delta.x.abs() / 6.0).clamp(24.0, 72.0);
        let vx = delta.x / flight;
        let vy = ((delta.y - 0.5 * ANTLION_ARC_GRAVITY * flight * flight) / flight).min(-1.0);
        r.shots.push(EnemyShot {
            kind: EnemyShotKind::ChaosBall,
            position: b.position,
            velocity: Vec2::new(vx, vy),
            damage: 18,
            ignore_tiles: false,
        });
    }
}

fn step_wraith_ghost(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    let bob = sin_lut(
        b.ai_timer % WRAITH_GHOST_BOB_PERIOD,
        WRAITH_GHOST_BOB_PERIOD,
    ) * WRAITH_GHOST_BOB_AMPLITUDE;
    let chase = limit_length((p - b.position) * 0.08, 2.4);
    let desired = Vec2::new(chase.x, chase.y + bob);
    b.velocity = approach_vec(b.velocity, desired, 0.08);
    b.facing = if b.velocity.x >= 0.0 { 1 } else { -1 };
    move_body(b, w, false);
    b.on_ground = false;
}

fn step_flying_fish(b: &mut EnemyBody, w: &WorldTiles, p: Vec2) {
    let dir = if p.x >= b.position.x { 1.0 } else { -1.0 };
    b.facing = if dir > 0.0 { 1 } else { -1 };
    let bob = sin_lut(b.ai_timer % FLYING_FISH_BOB_PERIOD, FLYING_FISH_BOB_PERIOD)
        * FLYING_FISH_BOB_AMPLITUDE;
    let target_y = p.y + bob;
    let vy = ((target_y - b.position.y) * 0.09).clamp(-4.0, 4.0);
    let desired = Vec2::new(dir * FLYING_FISH_SPEED, vy);
    b.velocity = approach_vec(b.velocity, desired, 0.16);
    move_body(b, w, true);
}

// --- Weapon / projectile styles --------------------------------------------

fn step_yoyo(s: &mut WeaponProjState, owner: Vec2, aim: Vec2) {
    let duration = if s.duration == 0 {
        YOYO_DURATION_TICKS
    } else {
        s.duration
    };
    if s.phase == 0 {
        if s.age >= duration {
            s.phase = 1;
            s.phase_timer = 0;
        } else {
            let target = owner + limit_length(aim - owner, YOYO_MAX_REACH);
            let accel = (target - s.position) * 0.28 - s.velocity * 0.38;
            s.velocity = limit_length(s.velocity + accel, 14.0);
            s.position = s.position + s.velocity;
            let rel = s.position - owner;
            let dist = length(rel);
            if dist > YOYO_MAX_REACH {
                s.position = owner + rel * (YOYO_MAX_REACH / dist);
                let normal = rel * (1.0 / dist);
                let outward = s.velocity.dot(normal);
                if outward > 0.0 {
                    s.velocity = s.velocity - normal * outward;
                }
            }
        }
    }
    if s.phase == 1 {
        s.phase_timer = s.phase_timer.wrapping_add(1);
        let delta = owner - s.position;
        let dist = length(delta);
        if dist <= YOYO_RETRACT_RADIUS {
            s.position = owner;
            s.velocity = Vec2::ZERO;
            s.finished = true;
        } else {
            let speed = (3.5 + s.phase_timer as f32 * 0.35).min(16.0);
            s.velocity = seek(s.velocity, delta, speed, 1.2);
            s.position = s.position + s.velocity;
        }
    }
}

fn step_whip(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let progress = (s.age as f32 / WHIP_SWING_TICKS as f32).clamp(0.0, 1.0);
    let dir = direction_or(owner, aim, Vec2::new(1.0, 0.0));
    let perp = Vec2::new(-dir.y, dir.x);
    let reach = WHIP_REACH * progress;
    let mut points = Vec::with_capacity(WHIP_SEGMENTS + 1);
    for i in 0..=WHIP_SEGMENTS {
        let t = i as f32 / WHIP_SEGMENTS as f32;
        let arch = SIN[(i * SIN_LEN / WHIP_SEGMENTS) & (SIN_LEN - 1)] * 14.0 * progress;
        let ripple = SIN[(i * 2 + s.age as usize) & (SIN_LEN - 1)] * 4.0 * progress * t * (1.0 - t);
        points.push(owner + dir * (reach * t) + perp * (arch + ripple));
    }
    s.position = *points.last().unwrap_or(&owner);
    r.hit_points = points;
    for (index, target) in targets.iter().enumerate() {
        if !target.active {
            continue;
        }
        let hit = r
            .hit_points
            .iter()
            .any(|point| (target.position - *point).length_squared() <= HIT_RADIUS * HIT_RADIUS);
        if hit {
            r.hit_targets.push(index);
            r.tagged = true;
        }
    }
    r.tag_damage = if r.tagged { WHIP_TAG_DAMAGE } else { 0 };
    if s.age >= WHIP_SWING_TICKS {
        s.finished = true;
    }
}

fn step_flail(s: &mut WeaponProjState, owner: Vec2, aim: Vec2, w: &WorldTiles) {
    if s.phase == 0 && s.age <= 1 && s.velocity.length_squared() <= 1.0e-6 {
        let dir = direction_or(owner, aim, Vec2::new(1.0, 0.0));
        s.velocity = dir * FLAIL_LAUNCH_SPEED;
    }
    match s.phase {
        0 => {
            s.velocity.y = (s.velocity.y + 0.18).min(8.0);
            let hit = move_point_with_tiles(s, w);
            s.phase_timer = s.phase_timer.wrapping_add(1);
            let far = length(s.position - owner) >= FLAIL_CHAIN_LENGTH;
            if s.phase_timer >= FLAIL_LAUNCH_TICKS || hit || far {
                s.phase = 1;
                s.phase_timer = 0;
            }
        }
        1 => {
            s.velocity.y = (s.velocity.y + 0.35).min(MAX_FALL);
            let _ = move_point_with_tiles(s, w);
            s.phase_timer = s.phase_timer.wrapping_add(1);
            if s.phase_timer >= FLAIL_SPIN_TICKS {
                s.phase = 2;
                s.phase_timer = 0;
            }
        }
        2 => {
            s.phase_timer = s.phase_timer.wrapping_add(1);
            let delta = owner - s.position;
            if length(delta) <= YOYO_RETRACT_RADIUS {
                s.position = owner;
                s.velocity = Vec2::ZERO;
                s.finished = true;
            } else {
                let speed = (4.0 + s.phase_timer as f32 * 0.4).min(16.0);
                s.velocity = seek(s.velocity, delta, speed, 1.5);
                s.position = s.position + s.velocity;
            }
        }
        _ => s.finished = true,
    }
}

fn step_homing(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    w: &WorldTiles,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let duration = if s.duration == 0 {
        YOYO_DURATION_TICKS
    } else {
        s.duration
    };
    let mut speed = length(s.velocity);
    if speed <= 1.0e-4 {
        let dir = direction_or(owner, aim, Vec2::new(1.0, 0.0));
        s.velocity = dir * HOMING_SPEED;
        speed = HOMING_SPEED;
    }
    let current = s.velocity * (1.0 / speed);
    if let Some((index, target)) = nearest_target(s.position, targets, HOMING_RANGE) {
        let desired = direction_or(s.position, target, current);
        let cross = current.x * desired.y - current.y * desired.x;
        let new_dir = if current.dot(desired) >= TURN_COS {
            desired
        } else {
            let sign = if cross >= 0.0 { 1.0 } else { -1.0 };
            rotate_vec(current, TURN_COS, TURN_SIN * sign)
        };
        s.velocity = new_dir * speed;
        if (target - s.position).length_squared() <= HIT_RADIUS * HIT_RADIUS {
            r.hit_points.push(target);
            r.hit_targets.push(index);
            s.finished = true;
        }
    } else {
        s.velocity = current * speed;
    }
    s.position = s.position + s.velocity;
    if !s.finished && overlaps_solid_rect(w, s.position, 12.0, 12.0) {
        r.hit_points.push(s.position);
        s.finished = true;
    }
    if !s.finished && s.age >= duration {
        s.finished = true;
    }
}

fn step_minion(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let forward = direction_or(owner, aim, Vec2::new(1.0, 0.0));
    let anchor = owner - forward * MINION_BEHIND_DISTANCE;
    let phase = s.age % 120;
    let orbit =
        Vec2::new(sin_lut(phase, 120), sin_lut((phase + 30) % 120, 120)) * MINION_ORBIT_RADIUS;
    let nearest = nearest_target(owner, targets, MINION_AGGRO_RANGE);
    match s.phase {
        0 => {
            if nearest.is_some() {
                s.phase = 1;
                s.phase_timer = 0;
            } else {
                let desired = limit_length((anchor + orbit - s.position) * 0.25, 4.5);
                s.velocity = approach_vec(s.velocity, desired, 0.5);
                s.position = s.position + s.velocity;
            }
        }
        1 => {
            s.phase_timer = s.phase_timer.wrapping_add(1);
            let far =
                (s.position - owner).length_squared() > MINION_LEASH_RANGE * MINION_LEASH_RANGE;
            match nearest {
                Some((index, target)) if !far => {
                    let delta = target - s.position;
                    if length(delta) <= HIT_RADIUS + 4.0 {
                        r.hit_points.push(target);
                        r.hit_targets.push(index);
                        s.phase = 2;
                        s.phase_timer = 0;
                    } else {
                        s.velocity = seek(s.velocity, delta, MINION_DASH_SPEED, 1.0);
                        s.position = s.position + s.velocity;
                        if (s.position - owner).length_squared()
                            > MINION_LEASH_RANGE * MINION_LEASH_RANGE
                        {
                            s.phase = 2;
                            s.phase_timer = 0;
                        }
                    }
                }
                _ => {
                    s.phase = 2;
                    s.phase_timer = 0;
                }
            }
        }
        _ => {
            s.phase_timer = s.phase_timer.wrapping_add(1);
            let delta = anchor - s.position;
            if length(delta) <= 24.0 {
                s.phase = 0;
                s.phase_timer = 0;
                s.velocity = s.velocity * 0.5;
            } else {
                s.velocity = seek(s.velocity, delta, MINION_DASH_SPEED * 0.8, 1.0);
                s.position = s.position + s.velocity;
            }
        }
    }
}

fn step_laser(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    w: &WorldTiles,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let dir = direction_or(owner, aim, Vec2::new(1.0, 0.0));
    let wall = raycast_solid(w, owner, dir, LASER_MAX_RANGE);
    let endpoint = owner + dir * wall;
    let mut hits = Vec::with_capacity(targets.len());
    for (index, target) in targets.iter().enumerate() {
        if !target.active {
            continue;
        }
        let rel = target.position - owner;
        let along = rel.dot(dir);
        if along >= 0.0
            && along <= wall
            && rel.length_squared() - along * along <= HIT_RADIUS * HIT_RADIUS
        {
            hits.push((along, index, owner + dir * along));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, index, point) in hits {
        r.hit_points.push(point);
        r.hit_targets.push(index);
    }
    r.hit_points.push(endpoint);
    s.position = owner;
    s.velocity = dir * LASER_MAX_RANGE;
    s.finished = true;
}

fn step_boomerang(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    w: &WorldTiles,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    if s.phase == 0 && s.age <= 1 && s.velocity.length_squared() <= 1.0e-6 {
        let dir = direction_or(owner, aim, Vec2::new(1.0, 0.0));
        s.velocity = dir * BOOMERANG_SPEED;
    }
    let outbound = if s.duration == 0 || s.duration == YOYO_DURATION_TICKS {
        BOOMERANG_OUTBOUND_TICKS
    } else {
        s.duration
    };
    match s.phase {
        0 => {
            let old_x = s.position.x;
            s.position.x += s.velocity.x;
            let mut hit = false;
            if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
                s.position.x = old_x;
                hit = true;
            }
            let old_y = s.position.y;
            s.position.y += s.velocity.y;
            if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
                s.position.y = old_y;
                hit = true;
            }
            if hit || s.age >= outbound {
                s.phase = 1;
                s.phase_timer = 0;
            }
        }
        1 => {
            s.phase_timer = s.phase_timer.wrapping_add(1);
            let delta = owner - s.position;
            if length(delta) <= BOOMERANG_RETURN_RADIUS {
                s.position = owner;
                s.velocity = Vec2::ZERO;
                s.finished = true;
            } else {
                let speed =
                    (BOOMERANG_SPEED + s.phase_timer as f32 * 0.35).min(BOOMERANG_RETURN_SPEED);
                s.velocity = seek(s.velocity, delta, speed, 1.4);
                s.position = s.position + s.velocity;
            }
        }
        _ => s.finished = true,
    }
    if !s.finished {
        for (index, target) in targets.iter().enumerate() {
            if target.active
                && (target.position - s.position).length_squared() <= HIT_RADIUS * HIT_RADIUS
            {
                r.hit_points.push(s.position);
                r.hit_targets.push(index);
            }
        }
    }
}

fn step_spear(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let swing = if s.duration == 0 || s.duration == YOYO_DURATION_TICKS {
        SPEAR_SWING_TICKS
    } else {
        s.duration
    };
    let dir = direction_or(owner, aim, Vec2::new(1.0, 0.0));
    let progress = (s.age as f32 / swing as f32).clamp(0.0, 1.0);
    let extension = if progress <= 0.5 {
        progress * 2.0
    } else {
        (1.0 - progress) * 2.0
    };
    let reach = SPEAR_REACH * extension;
    let old = s.position;
    let tip = owner + dir * reach;
    s.position = tip;
    s.velocity = tip - old;
    r.hit_points.push(tip);
    for (index, target) in targets.iter().enumerate() {
        if !target.active {
            continue;
        }
        let rel = target.position - owner;
        let along = rel.dot(dir).clamp(0.0, reach);
        let closest = owner + dir * along;
        if (target.position - closest).length_squared() <= HIT_RADIUS * HIT_RADIUS {
            r.hit_targets.push(index);
        }
    }
    if s.age >= swing {
        s.finished = true;
    }
}

fn step_magic_missile(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    w: &WorldTiles,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let mut target = aim;
    let aim_missing = (aim - owner).length_squared() <= 1.0e-4 || aim.length_squared() <= 1.0e-4;
    if aim_missing {
        if let Some((_, pos)) = nearest_target(s.position, targets, HOMING_RANGE) {
            target = pos;
        }
    }
    let custom_duration = s.duration != 0 && s.duration != YOYO_DURATION_TICKS;
    if s.phase == 0 && custom_duration && s.age >= s.duration {
        s.phase = 1;
        s.phase_timer = 0;
    }
    if s.phase == 0 {
        let speed = length(s.velocity);
        if speed <= 1.0e-4 {
            let dir = direction_or(s.position, target, Vec2::new(1.0, 0.0));
            s.velocity = dir * 2.0;
        } else {
            let current = s.velocity * (1.0 / speed);
            let desired = direction_or(s.position, target, current);
            let new_dir = if current.dot(desired) >= TURN_COS {
                desired
            } else {
                let cross = current.x * desired.y - current.y * desired.x;
                let sign = if cross >= 0.0 { 1.0 } else { -1.0 };
                rotate_vec(current, TURN_COS, TURN_SIN * sign)
            };
            let new_speed = approach_f32(speed, MAGIC_MISSILE_CHANNEL_SPEED, 0.2);
            s.velocity = new_dir * new_speed;
        }
        s.position = s.position + s.velocity;
    } else {
        s.phase_timer = s.phase_timer.wrapping_add(1);
        let speed = length(s.velocity);
        let (dir, base) = if speed <= 1.0e-4 {
            (direction_or(s.position, target, Vec2::new(1.0, 0.0)), 0.8)
        } else {
            (s.velocity * (1.0 / speed), speed)
        };
        let new_speed = (base + MAGIC_MISSILE_RELEASE_ACCEL).min(MAGIC_MISSILE_MAX_SPEED);
        s.velocity = dir * new_speed;
        s.position = s.position + s.velocity;
        if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
            r.hit_points.push(s.position);
            s.finished = true;
        }
        if !s.finished {
            for (index, target) in targets.iter().enumerate() {
                if target.active
                    && (target.position - s.position).length_squared() <= HIT_RADIUS * HIT_RADIUS
                {
                    r.hit_points.push(target.position);
                    r.hit_targets.push(index);
                    s.finished = true;
                    break;
                }
            }
        }
        let lifetime = s.duration.max(YOYO_DURATION_TICKS);
        if !s.finished && s.age >= lifetime {
            s.finished = true;
        }
    }
}

fn step_bouncy_explosive(
    s: &mut WeaponProjState,
    owner: Vec2,
    aim: Vec2,
    w: &WorldTiles,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    let fuse = if s.duration == 0 || s.duration == YOYO_DURATION_TICKS {
        BOUNCY_EXPLOSIVE_FUSE_TICKS
    } else {
        s.duration
    };
    if s.phase != 0 {
        s.finished = true;
        return;
    }
    if s.age <= 1 && s.velocity.length_squared() <= 1.0e-6 {
        let dir = direction_or(owner, aim, Vec2::new(1.0, -0.5));
        s.velocity = dir * BOUNCY_EXPLOSIVE_THROW_SPEED;
    }
    s.velocity.y = (s.velocity.y + BOUNCY_EXPLOSIVE_GRAVITY).min(MAX_FALL);
    let old_x = s.position.x;
    s.position.x += s.velocity.x;
    if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
        s.position.x = old_x;
        s.velocity.x = -s.velocity.x * BOUNCY_EXPLOSIVE_BOUNCE_DAMPING;
    }
    let old_y = s.position.y;
    s.position.y += s.velocity.y;
    if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
        s.position.y = old_y;
        if s.velocity.y > 0.0 {
            s.velocity.y = -s.velocity.y * BOUNCY_EXPLOSIVE_BOUNCE_DAMPING;
            s.velocity.x *= 0.82;
            if s.velocity.y > -0.5 {
                s.velocity.y = 0.0;
            }
        } else {
            s.velocity.y = -s.velocity.y * BOUNCY_EXPLOSIVE_BOUNCE_DAMPING;
        }
    }
    if s.age >= fuse {
        s.phase = 1;
        s.finished = true;
        r.hit_points.push(s.position);
        let blast_sq = BOUNCY_EXPLOSIVE_BLAST_RADIUS * BOUNCY_EXPLOSIVE_BLAST_RADIUS;
        for (index, target) in targets.iter().enumerate() {
            if target.active && (target.position - s.position).length_squared() <= blast_sq {
                r.hit_targets.push(index);
                r.hit_points.push(target.position);
            }
        }
    }
}

fn step_sentry_turret(
    s: &mut WeaponProjState,
    w: &WorldTiles,
    targets: &[EnemyTarget],
    r: &mut WeaponStepResult,
) {
    s.velocity.x = 0.0;
    s.velocity.y = (s.velocity.y + GRAVITY).min(MAX_FALL);
    let old_x = s.position.x;
    s.position.x += s.velocity.x;
    if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
        s.position.x = old_x;
        s.velocity.x = 0.0;
    }
    let old_y = s.position.y;
    s.position.y += s.velocity.y;
    if overlaps_solid_rect(w, s.position, 12.0, 12.0) {
        s.position.y = old_y;
        s.velocity.y = 0.0;
    }
    if s.phase_timer < SENTRY_FIRE_PERIOD {
        s.phase_timer = s.phase_timer.wrapping_add(1);
    }
    if s.phase_timer >= SENTRY_FIRE_PERIOD {
        if let Some((index, target)) = nearest_target(s.position, targets, SENTRY_TURRET_RANGE) {
            s.phase_timer = 0;
            let dir = direction_or(s.position, target, Vec2::new(1.0, 0.0));
            let wall = raycast_solid(w, s.position, dir, SENTRY_TURRET_RANGE);
            let distance = length(target - s.position);
            if distance <= wall + 1.0e-3 {
                r.hit_points.push(target);
                r.hit_targets.push(index);
            } else {
                r.hit_points.push(s.position + dir * wall);
            }
        }
    }
}

// --- Shared helpers ---------------------------------------------------------

fn floor_i32(value: f32) -> i32 {
    let truncated = value as i32;
    if value < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

fn sqrt_f32(value: f32) -> f32 {
    if value <= 0.0 {
        return 0.0;
    }
    let half = value * 0.5;
    let mut y = f32::from_bits(0x5f37_59df_u32 - (value.to_bits() >> 1));
    for _ in 0..3 {
        y *= 1.5 - half * y * y;
    }
    y * value
}

fn length(v: Vec2) -> f32 {
    sqrt_f32(v.length_squared())
}

fn limit_length(v: Vec2, max: f32) -> Vec2 {
    let len_sq = v.length_squared();
    if len_sq > max * max && len_sq > 0.0 {
        v * (max / sqrt_f32(len_sq))
    } else {
        v
    }
}

fn direction_or(from: Vec2, to: Vec2, fallback: Vec2) -> Vec2 {
    let delta = to - from;
    let dist = length(delta);
    if dist > 1.0e-4 {
        delta * (1.0 / dist)
    } else {
        fallback
    }
}

fn approach_f32(current: f32, target: f32, delta: f32) -> f32 {
    if current < target {
        (current + delta).min(target)
    } else {
        (current - delta).max(target)
    }
}

fn approach_vec(current: Vec2, target: Vec2, delta: f32) -> Vec2 {
    Vec2::new(
        approach_f32(current.x, target.x, delta),
        approach_f32(current.y, target.y, delta),
    )
}

fn seek(current: Vec2, delta: Vec2, speed: f32, accel: f32) -> Vec2 {
    let dist = length(delta);
    if dist <= 1.0e-4 {
        return Vec2::ZERO;
    }
    approach_vec(current, delta * (speed.min(dist) / dist), accel)
}

fn rotate_vec(v: Vec2, cos: f32, sin: f32) -> Vec2 {
    Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

const SIN_LEN: usize = 8;
const SIN: [f32; SIN_LEN] = [
    0.0,
    0.707_106_77,
    1.0,
    0.707_106_77,
    0.0,
    -0.707_106_77,
    -1.0,
    -0.707_106_77,
];
const TURN_COS: f32 = 0.995_004_2;
const TURN_SIN: f32 = 0.099_833_42;

fn sin_lut(phase: u32, period: u32) -> f32 {
    if period == 0 {
        return 0.0;
    }
    let scaled = (phase % period) as f32 / period as f32 * SIN_LEN as f32;
    let index = scaled as usize;
    let frac = scaled - index as f32;
    let a = SIN[index & (SIN_LEN - 1)];
    let b = SIN[(index + 1) & (SIN_LEN - 1)];
    a + (b - a) * frac
}

fn solid_cell(cell: &TileCell) -> bool {
    cell.active.is_some() && !cell.actuated
}

fn solid_tile(world: &WorldTiles, position: IVec2) -> bool {
    world.get(position).is_some_and(solid_cell)
}

fn pixel_tile(position: Vec2) -> IVec2 {
    IVec2::new(floor_i32(position.x / TILE), floor_i32(position.y / TILE))
}

fn any_overlap(
    world: &WorldTiles,
    center: Vec2,
    width: f32,
    height: f32,
    test: impl Fn(&TileCell) -> bool,
) -> bool {
    const EPS: f32 = 0.01;
    let min_x = floor_i32((center.x - width * 0.5 + EPS) / TILE);
    let max_x = floor_i32((center.x + width * 0.5 - EPS) / TILE);
    let min_y = floor_i32((center.y - height * 0.5 + EPS) / TILE);
    let max_y = floor_i32((center.y + height * 0.5 - EPS) / TILE);
    for ty in min_y..=max_y {
        for tx in min_x..=max_x {
            if world.get(IVec2::new(tx, ty)).is_some_and(&test) {
                return true;
            }
        }
    }
    false
}

fn overlaps_solid_rect(world: &WorldTiles, center: Vec2, width: f32, height: f32) -> bool {
    any_overlap(world, center, width, height, solid_cell)
}

fn overlaps_background_wall(world: &WorldTiles, body: &EnemyBody) -> bool {
    any_overlap(world, body.position, body.width, body.height, |cell| {
        cell.wall.is_some()
    })
}

fn overlaps_water(world: &WorldTiles, body: &EnemyBody) -> bool {
    any_overlap(world, body.position, body.width, body.height, |cell| {
        cell.liquid_kind == LiquidKind::Water && cell.liquid_amount > 0
    })
}

fn move_body(body: &mut EnemyBody, world: &WorldTiles, collide: bool) {
    if !collide {
        body.position = body.position + body.velocity;
        body.on_ground = false;
        return;
    }
    let old_x = body.position.x;
    body.position.x += body.velocity.x;
    if overlaps_solid_rect(world, body.position, body.width, body.height) {
        body.position.x = old_x;
        body.velocity.x = 0.0;
    }
    let old_y = body.position.y;
    body.position.y += body.velocity.y;
    if overlaps_solid_rect(world, body.position, body.width, body.height) {
        body.position.y = old_y;
        if body.velocity.y > 0.0 {
            body.on_ground = true;
        }
        body.velocity.y = 0.0;
    } else {
        body.on_ground = false;
    }
}

fn flat_ground_ahead(world: &WorldTiles, body: &EnemyBody, dir: f32) -> bool {
    let feet = body.position.y + body.height * 0.5 + 2.0;
    let center = IVec2::new(floor_i32(body.position.x / TILE), floor_i32(feet / TILE));
    let ahead_x = body.position.x + dir * (body.width * 0.5 + TILE * 0.5);
    let ahead = IVec2::new(floor_i32(ahead_x / TILE), floor_i32(feet / TILE));
    solid_tile(world, center)
        && solid_tile(world, ahead)
        && !solid_tile(world, IVec2::new(ahead.x, ahead.y - 1))
}

fn open_tile_near(world: &WorldTiles, center: Vec2) -> Option<Vec2> {
    const OFFSETS: [(i32, i32); 8] = [
        (1, 0),
        (-1, 0),
        (1, -1),
        (-1, -1),
        (1, 1),
        (-1, 1),
        (0, -1),
        (0, 1),
    ];
    let base = pixel_tile(center);
    for radius in [5, 4, 6, 3, 7, 2, 8, 1] {
        for (ox, oy) in OFFSETS {
            let tile = IVec2::new(base.x + ox * radius, base.y + oy * radius);
            if world.get(tile).is_some_and(|cell| !solid_cell(cell)) {
                return Some(Vec2::new(
                    tile.x as f32 * TILE + TILE * 0.5,
                    tile.y as f32 * TILE + TILE * 0.5,
                ));
            }
        }
    }
    None
}

fn move_point_with_tiles(s: &mut WeaponProjState, world: &WorldTiles) -> bool {
    const SIZE: f32 = 12.0;
    let old_x = s.position.x;
    s.position.x += s.velocity.x;
    if overlaps_solid_rect(world, s.position, SIZE, SIZE) {
        s.position.x = old_x;
        s.velocity.x = -s.velocity.x * 0.35;
    }
    let old_y = s.position.y;
    s.position.y += s.velocity.y;
    if overlaps_solid_rect(world, s.position, SIZE, SIZE) {
        s.position.y = old_y;
        if s.velocity.y > 0.0 {
            s.velocity.y = -s.velocity.y * 0.35;
            if s.velocity.y.abs() < 0.8 {
                s.velocity.y = 0.0;
            }
            s.velocity.x *= 0.75;
        } else {
            s.velocity.y = -s.velocity.y * 0.35;
        }
        true
    } else {
        false
    }
}

fn nearest_target(origin: Vec2, targets: &[EnemyTarget], range: f32) -> Option<(usize, Vec2)> {
    let max_sq = range * range;
    let mut best: Option<(usize, f32, Vec2)> = None;
    for (index, target) in targets.iter().enumerate() {
        if !target.active {
            continue;
        }
        let distance_sq = (target.position - origin).length_squared();
        if distance_sq > max_sq {
            continue;
        }
        if best.is_none_or(|(_, best_sq, _)| distance_sq < best_sq) {
            best = Some((index, distance_sq, target.position));
        }
    }
    best.map(|(index, _, position)| (index, position))
}

fn raycast_solid(world: &WorldTiles, origin: Vec2, dir: Vec2, max_dist: f32) -> f32 {
    if dir.length_squared() <= 1.0e-8 {
        return max_dist;
    }
    let mut tx = floor_i32(origin.x / TILE);
    let mut ty = floor_i32(origin.y / TILE);
    if solid_tile(world, IVec2::new(tx, ty)) {
        return 0.0;
    }
    let sx = if dir.x > 0.0 {
        1
    } else if dir.x < 0.0 {
        -1
    } else {
        0
    };
    let sy = if dir.y > 0.0 {
        1
    } else if dir.y < 0.0 {
        -1
    } else {
        0
    };
    let dx = if sx != 0 {
        TILE / dir.x.abs()
    } else {
        f32::INFINITY
    };
    let dy = if sy != 0 {
        TILE / dir.y.abs()
    } else {
        f32::INFINITY
    };
    let mut mx = match sx {
        1 => ((tx + 1) as f32 * TILE - origin.x) / dir.x,
        -1 => (tx as f32 * TILE - origin.x) / dir.x,
        _ => f32::INFINITY,
    };
    let mut my = match sy {
        1 => ((ty + 1) as f32 * TILE - origin.y) / dir.y,
        -1 => (ty as f32 * TILE - origin.y) / dir.y,
        _ => f32::INFINITY,
    };
    let steps = (max_dist / TILE * 2.0) as i32 + 8;
    for _ in 0..steps {
        let dist;
        if mx < my {
            dist = mx;
            if dist > max_dist {
                break;
            }
            mx += dx;
            tx += sx;
        } else {
            dist = my;
            if dist > max_dist {
                break;
            }
            my += dy;
            ty += sy;
        }
        if solid_tile(world, IVec2::new(tx, ty)) {
            return dist.min(max_dist);
        }
    }
    max_dist
}

#[cfg(test)]
mod tests {
    use super::*;
    use EnemyShotKind::*;
    use ExtendedEnemyStyle::*;
    use ExtendedProjStyle::*;
    use alloc::vec;
    use tr_core::{TileId, WallId};

    fn world_with_floor(width: usize, height: usize, floor_row: i32) -> WorldTiles {
        let mut world = WorldTiles::new(width, height);
        let tile = TileId::new(1).unwrap();
        for x in 0..width as i32 {
            world.set_tile(IVec2::new(x, floor_row), tile);
        }
        world
    }

    fn enemy_run(
        body: &mut EnemyBody,
        style: ExtendedEnemyStyle,
        world: &WorldTiles,
        player: Vec2,
        ticks: u32,
    ) -> EnemyStepResult {
        let mut last = EnemyStepResult::default();
        for _ in 0..ticks {
            last = step_enemy_style(body, style, world, player);
        }
        last
    }

    fn proj_run(
        state: &mut WeaponProjState,
        style: ExtendedProjStyle,
        owner: Vec2,
        aim: Vec2,
        world: &WorldTiles,
        targets: &[EnemyTarget],
        ticks: u32,
    ) -> WeaponStepResult {
        let mut last = WeaponStepResult::default();
        for _ in 0..ticks {
            last = step_weapon_proj(state, style, owner, aim, world, targets);
            if last.finished {
                break;
            }
        }
        last
    }

    #[test]
    fn mimic_wakes_on_proximity_or_damage() {
        let world = world_with_floor(80, 24, 20);
        let start = Vec2::new(100.0, 20.0 * TILE - 16.0);
        let far = Vec2::new(1000.0, start.y);
        let mut body = EnemyBody::new(start, 80);
        let none = enemy_run(&mut body, Mimic, &world, far, 10);
        assert!(!none.woke && body.hidden && !body.awake);
        assert_eq!(body.position, start);
        assert_eq!(body.velocity, Vec2::ZERO);

        let near = Vec2::new(start.x + 7.0 * TILE, start.y);
        let woke = step_enemy_style(&mut body, Mimic, &world, near);
        assert!(woke.woke && body.awake && !body.hidden && body.velocity.y < 0.0);

        let mut damaged = EnemyBody::new(start, 80);
        damaged.take_damage(5);
        let wake = step_enemy_style(&mut damaged, Mimic, &world, far);
        assert!(wake.woke && damaged.life == 75 && damaged.awake && damaged.velocity.y < 0.0);
    }

    #[test]
    fn goblin_sorcerer_teleports_and_casts_chaos_balls_every_180_ticks() {
        let world = world_with_floor(60, 30, 20);
        let player = Vec2::new(30.0 * TILE, 20.0 * TILE - 16.0);
        let mut body = EnemyBody::new(Vec2::new(8.0 * TILE, 20.0 * TILE - 16.0), 200);
        let quiet = enemy_run(&mut body, GoblinSorcerer, &world, player, 179);
        assert!(!quiet.teleported && quiet.shots.is_empty());

        let cast = step_enemy_style(&mut body, GoblinSorcerer, &world, player);
        assert!(cast.teleported);
        assert_eq!(cast.shots.len(), 3);
        assert!(
            cast.shots
                .iter()
                .all(|s| s.kind == ChaosBall && s.ignore_tiles)
        );
        assert!(length(body.position - player) <= 10.0 * TILE);
        assert!(!solid_tile(&world, pixel_tile(body.position)));

        let after = step_enemy_style(&mut body, GoblinSorcerer, &world, player);
        assert!(!after.teleported && after.shots.is_empty());
    }

    #[test]
    fn spider_walks_on_ground_and_crawls_omnidirectionally_over_walls() {
        let mut world = world_with_floor(60, 30, 20);
        let floor_y = 20.0 * TILE;
        let start = Vec2::new(10.0 * TILE, floor_y - 16.0);
        let mut body = EnemyBody::new(start, 120);
        let player = Vec2::new(30.0 * TILE, floor_y - 16.0);
        enemy_run(&mut body, SpiderWallClimber, &world, player, 12);
        assert!(!body.crawling && body.on_ground);
        assert!(body.position.x > start.x + 4.0);
        assert!(body.velocity.y.abs() < 0.5);

        let wall = WallId::new(1).unwrap();
        for x in 0..45i32 {
            for y in 0..=19i32 {
                world.set_wall(IVec2::new(x, y), Some(wall));
            }
        }
        let before_y = body.position.y;
        let above = Vec2::new(body.position.x, before_y - 120.0);
        enemy_run(&mut body, SpiderWallClimber, &world, above, 15);
        assert!(body.crawling && !body.on_ground);
        assert!(body.velocity.y < 0.0 && body.position.y < before_y - 15.0);
    }

    #[test]
    fn swimmer_pursues_fast_in_water_and_flops_weakly_on_land() {
        let mut water = WorldTiles::new(50, 30);
        for x in 0..40i32 {
            for y in 6..=18i32 {
                water.set_liquid(IVec2::new(x, y), LiquidKind::Water, 200);
            }
        }
        let start = Vec2::new(5.0 * TILE, 10.0 * TILE);
        let mut swimmer = EnemyBody::new(start, 100);
        let wet_player = Vec2::new(18.0 * TILE, 10.0 * TILE);
        enemy_run(&mut swimmer, Swimmer, &water, wet_player, 30);
        assert!(swimmer.wet);
        let wet_move = swimmer.position.x - start.x;
        assert!(wet_move > 2.0 * TILE);

        let land = world_with_floor(50, 30, 20);
        let land_start = Vec2::new(5.0 * TILE, 20.0 * TILE - 16.0);
        let mut flop = EnemyBody::new(land_start, 100);
        let land_player = Vec2::new(18.0 * TILE, land_start.y);
        enemy_run(&mut flop, Swimmer, &land, land_player, 30);
        assert!(!flop.wet);
        assert!(flop.position.x - land_start.x < wet_move * 0.5);
        assert!(flop.velocity.x.abs() <= 0.6);
    }

    #[test]
    fn wraith_phases_through_solid_walls() {
        let mut world = WorldTiles::new(40, 24);
        let tile = TileId::new(1).unwrap();
        for y in 0..24i32 {
            world.set_tile(IVec2::new(12, y), tile);
        }
        let start = Vec2::new(6.0 * TILE, 12.0 * TILE);
        let player = Vec2::new(18.0 * TILE, 12.0 * TILE);
        let mut body = EnemyBody::new(start, 100);
        enemy_run(&mut body, Wraith, &world, player, 100);
        assert!(body.position.x > 13.0 * TILE && body.position.x > start.x + 10.0 * TILE);
        assert!(!body.on_ground);
    }

    #[test]
    fn yoyo_reaches_limit_then_retracts_smoothly() {
        let world = WorldTiles::new(60, 30);
        let owner = Vec2::new(100.0, 100.0);
        let aim = Vec2::new(1000.0, 100.0);
        let mut state = WeaponProjState::new(owner);
        state.duration = 30;
        let out = proj_run(&mut state, Yoyo, owner, aim, &world, &[], 29);
        assert!(!out.finished && state.phase == 0);
        let reached = length(state.position - owner);
        assert!(reached <= YOYO_MAX_REACH + 1.0e-3 && reached > YOYO_MAX_REACH * 0.8);

        let retract = step_weapon_proj(&mut state, Yoyo, owner, aim, &world, &[]);
        assert_eq!(state.phase, 1);
        let before = length(state.position - owner);
        proj_run(&mut state, Yoyo, owner, aim, &world, &[], 3);
        assert!(length(state.position - owner) < before);
        let last = proj_run(&mut state, Yoyo, owner, aim, &world, &[], 200);
        assert!(last.finished && state.finished);
        assert!(length(state.position - owner) <= YOYO_RETRACT_RADIUS + 0.01);
        assert!(!retract.finished);
    }

    #[test]
    fn whip_sweeps_arc_and_tags_target() {
        let world = WorldTiles::new(60, 30);
        let owner = Vec2::new(100.0, 100.0);
        let aim = Vec2::new(500.0, 100.0);
        let target = Vec2::new(owner.x + WHIP_REACH * 0.55, owner.y);
        let targets = [EnemyTarget::new(target)];
        let mut state = WeaponProjState::new(owner);
        let mut prev_reach: f32 = 0.0;
        let mut lateral: f32 = 0.0;
        let mut tagged = false;
        let mut last = WeaponStepResult::default();
        for _ in 0..WHIP_SWING_TICKS {
            last = step_weapon_proj(&mut state, Whip, owner, aim, &world, &targets);
            assert_eq!(last.hit_points.len(), WHIP_SEGMENTS + 1);
            let tip_reach = last.hit_points.last().unwrap().x - owner.x;
            assert!(tip_reach + 1.0e-3 >= prev_reach);
            prev_reach = tip_reach;
            for point in &last.hit_points {
                lateral = lateral.max((point.y - owner.y).abs());
            }
            if last.tagged {
                assert_eq!(last.tag_damage, WHIP_TAG_DAMAGE);
                assert!(last.hit_targets.contains(&0));
                tagged = true;
            }
        }
        assert!(tagged && lateral > 1.0 && last.finished);
        assert!((prev_reach - WHIP_REACH).abs() < 0.1);
    }

    #[test]
    fn homing_rocket_steers_smoothly_to_nearest_active_target() {
        let world = WorldTiles::new(80, 60);
        let owner = Vec2::new(100.0, 100.0);
        let aim = Vec2::new(300.0, 100.0);
        let targets = [
            EnemyTarget {
                position: Vec2::new(160.0, 100.0),
                active: false,
            },
            EnemyTarget::new(Vec2::new(280.0, 200.0)),
        ];
        let mut state = WeaponProjState::new(owner);
        state.duration = 240;
        state.velocity = Vec2::new(HOMING_SPEED, 0.0);
        let first = step_weapon_proj(&mut state, HomingRocket, owner, aim, &world, &targets);
        assert!(state.velocity.x > 5.0 && state.velocity.y > 0.0 && state.velocity.y < 1.0);
        assert!((length(state.velocity) - HOMING_SPEED).abs() < 0.01);
        assert!(!first.finished);
        let last = proj_run(&mut state, HomingRocket, owner, aim, &world, &targets, 240);
        assert!(last.finished);
        assert_eq!(last.hit_targets, vec![1]);
        assert!(!last.hit_points.is_empty());
    }

    #[test]
    fn minion_orbits_dashes_and_returns_when_too_far() {
        let world = WorldTiles::new(80, 60);
        let owner = Vec2::new(300.0, 200.0);
        let aim = Vec2::new(500.0, 200.0);
        let mut state = WeaponProjState::new(owner);
        proj_run(&mut state, SummonMinion, owner, aim, &world, &[], 40);
        assert_eq!(state.phase, 0);
        assert!(state.position.x < owner.x);
        let orbit_a = state.position;
        proj_run(&mut state, SummonMinion, owner, aim, &world, &[], 20);
        assert!(length(state.position - orbit_a) > 1.0);

        let active = [EnemyTarget::new(Vec2::new(480.0, 200.0))];
        step_weapon_proj(&mut state, SummonMinion, owner, aim, &world, &active);
        assert_eq!(state.phase, 1);
        let before = state.position.x;
        proj_run(&mut state, SummonMinion, owner, aim, &world, &active, 6);
        assert_eq!(state.phase, 1);
        assert!(state.position.x > before + 5.0 && state.velocity.x > 0.0);

        state.position = owner + Vec2::new(MINION_LEASH_RANGE + 40.0, 0.0);
        step_weapon_proj(&mut state, SummonMinion, owner, aim, &world, &active);
        assert_eq!(state.phase, 2);
        let mut returned = false;
        for _ in 0..120 {
            step_weapon_proj(&mut state, SummonMinion, owner, aim, &world, &[]);
            if state.phase == 0 {
                returned = true;
                break;
            }
        }
        assert!(returned && state.position.x < owner.x);
    }

    #[test]
    fn dark_caster_teleports_pauses_and_bursts_three_shots() {
        let world = world_with_floor(60, 30, 20);
        let player = Vec2::new(30.0 * TILE, 20.0 * TILE - 16.0);
        let start = Vec2::new(6.0 * TILE, 20.0 * TILE - 16.0);
        let mut body = EnemyBody::new(start, 300);
        let mut teleport_ticks = Vec::new();
        let mut burst_ticks = Vec::new();
        let mut burst_sizes = Vec::new();
        for tick in 1..=DARK_CASTER_CYCLE_TICKS * 2 {
            let res = step_enemy_style(&mut body, DarkCaster, &world, player);
            if res.teleported {
                teleport_ticks.push(tick);
                assert_eq!(body.velocity, Vec2::ZERO);
                assert!(!solid_tile(&world, pixel_tile(body.position)));
            }
            if !res.shots.is_empty() {
                burst_ticks.push(tick);
                burst_sizes.push(res.shots.len());
                let aim = direction_or(body.position, player, Vec2::new(1.0, 0.0));
                assert!(
                    res.shots
                        .iter()
                        .all(|shot| shot.kind == ChaosBall && shot.ignore_tiles)
                );
                assert!(res.shots.iter().any(|shot| shot.velocity.dot(aim) > 4.0));
                assert!(res.shots.iter().all(|shot| shot.damage > 0));
            }
        }
        assert_eq!(teleport_ticks, vec![1, DARK_CASTER_CYCLE_TICKS + 1]);
        assert_eq!(
            burst_ticks,
            vec![
                1 + DARK_CASTER_PAUSE_TICKS,
                DARK_CASTER_CYCLE_TICKS + 1 + DARK_CASTER_PAUSE_TICKS
            ]
        );
        assert_eq!(burst_sizes, vec![3, 3]);
    }

    #[test]
    fn man_eater_tether_lunges_within_vine_length_and_retracts() {
        let world = WorldTiles::new(60, 30);
        let anchor = Vec2::new(10.0 * TILE, 14.0 * TILE);
        let mut body = EnemyBody::new(anchor, 120);
        let near_player = anchor + Vec2::new(6.0 * TILE, 0.0);
        let mut max_dist = 0.0f32;
        for _ in 0..50 {
            let _ = step_enemy_style(&mut body, ManEaterPlant, &world, near_player);
            let dist = length(body.position - anchor);
            assert!(dist <= MAN_EATER_VINE_LENGTH + 0.01);
            max_dist = max_dist.max(dist);
        }
        assert!(max_dist > 5.0 * TILE);
        assert!(length(body.position - near_player) < 2.0);

        let far_player = anchor + Vec2::new(15.0 * TILE, 0.0);
        for _ in 0..60 {
            let _ = step_enemy_style(&mut body, ManEaterPlant, &world, far_player);
            assert!(length(body.position - anchor) <= MAN_EATER_VINE_LENGTH + 0.01);
        }
        assert!(length(body.position - anchor) < 2.0);
    }

    #[test]
    fn wall_spider_switches_smoothly_between_floor_and_wall_chase() {
        let mut world = world_with_floor(60, 30, 20);
        let floor_y = 20.0 * TILE;
        let start = Vec2::new(8.0 * TILE, floor_y - 16.0);
        let mut body = EnemyBody::new(start, 120);
        let ground_player = Vec2::new(28.0 * TILE, floor_y - 16.0);
        enemy_run(&mut body, WallSpider, &world, ground_player, 18);
        assert!(!body.crawling && body.on_ground);
        assert!(body.position.x > start.x + 5.0);
        assert!(body.velocity.y.abs() < 0.5);

        let wall = WallId::new(1).unwrap();
        for x in 0..50i32 {
            for y in 0..=19i32 {
                world.set_wall(IVec2::new(x, y), Some(wall));
            }
        }
        let before_y = body.position.y;
        let above_player = Vec2::new(body.position.x, before_y - 8.0 * TILE);
        let _ = step_enemy_style(&mut body, WallSpider, &world, above_player);
        assert!(body.crawling && !body.on_ground);
        assert!(body.velocity.y < 0.0 && body.velocity.y > -1.0);
        enemy_run(&mut body, WallSpider, &world, above_player, 20);
        assert!(body.crawling && !body.on_ground);
        assert!(body.position.y < before_y - 15.0);

        for x in 0..60i32 {
            for y in 0..=29i32 {
                world.set_wall(IVec2::new(x, y), None);
            }
        }
        let right_player = Vec2::new(body.position.x + 6.0 * TILE, floor_y - 16.0);
        enemy_run(&mut body, WallSpider, &world, right_player, 120);
        assert!(!body.crawling && body.on_ground);
        assert!(body.velocity.y.abs() < 0.5);
    }

    #[test]
    fn biome_mimic_wakes_lunges_slams_and_shields() {
        let world = world_with_floor(80, 32, 22);
        let floor_y = 22.0 * TILE;
        let start = Vec2::new(10.0 * TILE, floor_y - 16.0);
        let far = Vec2::new(70.0 * TILE, floor_y - 16.0);
        let mut body = EnemyBody::new(start, 180);
        let dormant = enemy_run(&mut body, BiomeMimic, &world, far, 6);
        assert!(!dormant.woke && !body.awake && body.hidden);
        assert_eq!(body.position, start);
        assert_eq!(body.velocity, Vec2::ZERO);

        let player = Vec2::new(start.x + 6.0 * TILE, start.y);
        let wake = step_enemy_style(&mut body, BiomeMimic, &world, player);
        assert!(wake.woke && body.awake && !body.hidden);
        assert!(body.pulse_active && !body.shock_glow && !body.invulnerable);
        assert!(body.velocity.x > 1.0 && body.velocity.y < 0.0);

        let mut saw_slam = false;
        let mut saw_shield = false;
        let mut max_slam_down = 0.0f32;
        let total = BIOME_MIMIC_LUNGE_TICKS + BIOME_MIMIC_SLAM_TICKS + 10;
        for _ in 0..total {
            let _ = step_enemy_style(&mut body, BiomeMimic, &world, player);
            if body.shock_glow {
                saw_slam = true;
                assert!(!body.invulnerable);
                max_slam_down = max_slam_down.max(body.velocity.y);
            }
            if body.invulnerable {
                saw_shield = true;
                let life_before = body.life;
                body.take_damage(25);
                assert_eq!(body.life, life_before);
                break;
            }
        }
        assert!(saw_slam && saw_shield);
        assert!(max_slam_down > 8.0);
        assert_eq!(body.velocity, Vec2::ZERO);

        let life_before_resume = body.life;
        let mut resumed = false;
        for _ in 0..(BIOME_MIMIC_SHIELD_TICKS + 4) {
            let _ = step_enemy_style(&mut body, BiomeMimic, &world, player);
            if body.pulse_active && !body.invulnerable {
                resumed = true;
                break;
            }
        }
        assert!(resumed && body.awake && body.life == life_before_resume);

        let mut damaged = EnemyBody::new(start, 180);
        damaged.take_damage(12);
        let wake_by_damage = step_enemy_style(&mut damaged, BiomeMimic, &world, far);
        assert!(wake_by_damage.woke && damaged.awake && damaged.life == 168);
        assert!(damaged.pulse_active);
    }

    #[test]
    fn antlion_stays_stationary_and_fires_upward_arc() {
        let world = world_with_floor(80, 32, 22);
        let floor_y = 22.0 * TILE;
        let start = Vec2::new(10.0 * TILE, floor_y - 16.0);
        let player = Vec2::new(30.0 * TILE, floor_y - 16.0);
        let mut body = EnemyBody::new(start, 90);
        let mut shots = Vec::new();
        for _ in 0..ANTLION_SHOOT_PERIOD {
            let res = step_enemy_style(&mut body, AntlionShooter, &world, player);
            assert!((body.position.x - start.x).abs() < 1.0e-3);
            shots.extend(res.shots);
        }
        assert_eq!(shots.len(), 1);
        let shot = &shots[0];
        assert_eq!(shot.kind, ChaosBall);
        assert!(!shot.ignore_tiles && shot.damage > 0);
        assert!(shot.velocity.x > 0.0 && shot.velocity.y < 0.0);
        assert!(body.on_ground && (body.position.y - start.y).abs() < 0.5);

        let far_player = Vec2::new(70.0 * TILE, floor_y - 16.0);
        let mut idle = EnemyBody::new(start, 90);
        let mut idle_shots = 0usize;
        for _ in 0..ANTLION_SHOOT_PERIOD * 2 {
            let res = step_enemy_style(&mut idle, AntlionShooter, &world, far_player);
            idle_shots += res.shots.len();
        }
        assert_eq!(idle_shots, 0);
    }

    #[test]
    fn wraith_ghost_phases_tiles_with_bobbing_and_inertia() {
        let mut world = WorldTiles::new(50, 30);
        let tile = TileId::new(1).unwrap();
        for y in 0..30i32 {
            world.set_tile(IVec2::new(15, y), tile);
        }
        let start = Vec2::new(5.0 * TILE, 15.0 * TILE);
        let player = Vec2::new(25.0 * TILE, 15.0 * TILE);
        let mut body = EnemyBody::new(start, 100);
        let mut min_y = start.y;
        let mut max_y = start.y;
        let mut min_vy = 0.0f32;
        let mut max_vy = 0.0f32;
        let mut first_speed = 0.0f32;
        for tick in 0..140 {
            let _ = step_enemy_style(&mut body, WraithGhost, &world, player);
            if tick == 0 {
                first_speed = length(body.velocity);
            }
            assert!(!body.on_ground);
            min_y = min_y.min(body.position.y);
            max_y = max_y.max(body.position.y);
            min_vy = min_vy.min(body.velocity.y);
            max_vy = max_vy.max(body.velocity.y);
        }
        assert!(body.position.x > 16.0 * TILE);
        assert!(first_speed > 0.0 && first_speed < 0.5);
        assert!(max_vy > 0.4 && min_vy < -0.4);
        assert!(max_y - min_y > 4.0);
    }

    #[test]
    fn flying_fish_chases_smoothly_with_sine_bob() {
        let world = WorldTiles::new(80, 40);
        let start = Vec2::new(8.0 * TILE, 18.0 * TILE);
        let player = Vec2::new(45.0 * TILE, 18.0 * TILE);
        let mut body = EnemyBody::new(start, 80);
        let mut min_y = start.y;
        let mut max_y = start.y;
        let mut first_vx = 0.0f32;
        for tick in 0..120 {
            let _ = step_enemy_style(&mut body, FlyingFish, &world, player);
            if tick == 0 {
                first_vx = body.velocity.x;
            }
            assert_eq!(body.facing, 1);
            min_y = min_y.min(body.position.y);
            max_y = max_y.max(body.position.y);
        }
        assert!(body.position.x > start.x + 10.0 * TILE);
        assert!(body.velocity.x > 2.0 && body.velocity.x <= FLYING_FISH_SPEED + 0.01);
        assert!(first_vx > 0.0 && first_vx < FLYING_FISH_SPEED * 0.5);
        assert!(max_y - min_y > 4.0);
    }

    #[test]
    fn boomerang_flies_out_then_retracts_after_timeout_or_tile() {
        let world = WorldTiles::new(80, 40);
        let owner = Vec2::new(100.0, 100.0);
        let aim = Vec2::new(400.0, 100.0);
        let mut state = WeaponProjState::new(owner);
        state.duration = 18;
        let first = step_weapon_proj(&mut state, Boomerang, owner, aim, &world, &[]);
        assert!(!first.finished && state.phase == 0 && state.velocity.x > 1.0);
        let mut max_dist = 0.0f32;
        let mut finish_tick = 0u32;
        for tick in 2..=120 {
            let res = step_weapon_proj(&mut state, Boomerang, owner, aim, &world, &[]);
            max_dist = max_dist.max(length(state.position - owner));
            if res.finished {
                finish_tick = tick;
                break;
            }
        }
        assert!(max_dist > 5.0 * TILE);
        assert!(finish_tick > 18);
        assert!(state.finished && length(state.position - owner) <= BOOMERANG_RETURN_RADIUS + 0.01);

        let mut walled = WorldTiles::new(80, 40);
        let tile = TileId::new(1).unwrap();
        for y in 0..40i32 {
            walled.set_tile(IVec2::new(10, y), tile);
        }
        let mut blocked = WeaponProjState::new(owner);
        blocked.duration = 200;
        let mut turned_back_tick = None;
        for tick in 1..=80u32 {
            let res = step_weapon_proj(&mut blocked, Boomerang, owner, aim, &walled, &[]);
            if blocked.phase == 1 && turned_back_tick.is_none() {
                turned_back_tick = Some(tick);
            }
            if res.finished {
                break;
            }
        }
        assert!(blocked.finished);
        assert!(turned_back_tick.is_some_and(|tick| tick < 40));
    }

    #[test]
    fn spear_extends_during_first_half_and_retracts_during_second() {
        let world = WorldTiles::new(60, 30);
        let owner = Vec2::new(100.0, 100.0);
        let aim = Vec2::new(500.0, 100.0);
        let targets = [EnemyTarget::new(Vec2::new(
            owner.x + SPEAR_REACH * 0.8,
            owner.y,
        ))];
        let mut state = WeaponProjState::new(owner);
        let mut prev_reach = 0.0f32;
        let mut max_reach = 0.0f32;
        let mut hit = false;
        for tick in 1..=SPEAR_SWING_TICKS {
            let res = step_weapon_proj(&mut state, Spear, owner, aim, &world, &targets);
            let reach = length(state.position - owner);
            max_reach = max_reach.max(reach);
            if tick <= SPEAR_SWING_TICKS / 2 {
                assert!(reach + 1.0e-3 >= prev_reach);
            } else {
                assert!(reach <= prev_reach + 1.0e-3);
            }
            if tick == SPEAR_SWING_TICKS / 2 {
                assert!((reach - SPEAR_REACH).abs() < 0.1);
            }
            if res.hit_targets.contains(&0) {
                hit = true;
            }
            prev_reach = reach;
            if tick < SPEAR_SWING_TICKS {
                assert!(!res.finished);
            } else {
                assert!(res.finished);
            }
        }
        assert!(hit);
        assert!((max_reach - SPEAR_REACH).abs() < 0.1);
        assert!(state.finished && length(state.position - owner) < 0.1);
    }

    #[test]
    fn magic_missile_steers_to_cursor_then_accelerates_on_release() {
        let world = WorldTiles::new(80, 60);
        let owner = Vec2::new(100.0, 100.0);
        let cursor = Vec2::new(300.0, 100.0);
        let targets = [EnemyTarget::new(Vec2::new(500.0, 100.0))];
        let mut state = WeaponProjState::new(owner);
        for _ in 0..8 {
            let res = step_weapon_proj(&mut state, MagicMissile, owner, cursor, &world, &targets);
            assert!(!res.finished && state.phase == 0);
        }
        assert!(state.velocity.x > 3.0 && state.velocity.y.abs() < 0.5);
        let below_cursor = Vec2::new(state.position.x, state.position.y + 200.0);
        let speed_before = length(state.velocity);
        let _ = step_weapon_proj(
            &mut state,
            MagicMissile,
            owner,
            below_cursor,
            &world,
            &targets,
        );
        let speed_after = length(state.velocity);
        assert!(state.velocity.x > 0.0 && state.velocity.y > 0.0);
        assert!(state.velocity.x > state.velocity.y * 2.0);
        assert!(speed_after >= speed_before - 0.01);
        assert!(speed_after <= MAGIC_MISSILE_CHANNEL_SPEED + 0.01);

        state.position = Vec2::new(200.0, 100.0);
        state.velocity = Vec2::new(5.0, 0.0);
        state.phase = 1;
        let release_targets = [EnemyTarget::new(Vec2::new(400.0, 100.0))];
        let mut last = WeaponStepResult::default();
        let mut prev_speed = length(state.velocity);
        let mut accelerated = false;
        for _ in 0..60 {
            last = step_weapon_proj(
                &mut state,
                MagicMissile,
                owner,
                Vec2::new(400.0, 100.0),
                &world,
                &release_targets,
            );
            let speed = length(state.velocity);
            if speed > prev_speed + 0.1 {
                accelerated = true;
            }
            prev_speed = speed;
            if last.finished {
                break;
            }
        }
        assert!(accelerated);
        assert!(last.finished && state.finished);
        assert_eq!(last.hit_targets, vec![0]);
        assert!(length(state.velocity) > MAGIC_MISSILE_CHANNEL_SPEED);
    }

    #[test]
    fn bouncy_explosive_bounces_with_damping_and_detonates_on_fuse() {
        let world = world_with_floor(80, 40, 20);
        let owner = Vec2::new(100.0, 100.0);
        let aim = Vec2::new(300.0, 100.0);
        let mut grenade = WeaponProjState::new(Vec2::new(100.0, 180.0));
        grenade.duration = 60;
        grenade.velocity = Vec2::new(2.0, 0.0);
        let mut saw_bounce = false;
        let mut max_fall_speed = 0.0f32;
        let mut prev_vy = 0.0f32;
        for _ in 0..40 {
            let res = step_weapon_proj(&mut grenade, BouncyExplosive, owner, aim, &world, &[]);
            assert!(!res.finished);
            max_fall_speed = max_fall_speed.max(grenade.velocity.y);
            if prev_vy > 0.5 && grenade.velocity.y < -0.5 {
                assert!(grenade.velocity.y.abs() < prev_vy * 0.6);
                saw_bounce = true;
                break;
            }
            prev_vy = grenade.velocity.y;
        }
        assert!(saw_bounce && max_fall_speed > 1.0);

        let targets = [
            EnemyTarget::new(Vec2::new(160.0, 280.0)),
            EnemyTarget::new(Vec2::new(400.0, 280.0)),
        ];
        let mut bomb = WeaponProjState::new(Vec2::new(100.0, 280.0));
        bomb.duration = 12;
        bomb.velocity = Vec2::new(2.0, -2.0);
        for _ in 0..11 {
            let res = step_weapon_proj(&mut bomb, BouncyExplosive, owner, aim, &world, &targets);
            assert!(!res.finished && res.hit_targets.is_empty() && res.hit_points.is_empty());
        }
        let blast = step_weapon_proj(&mut bomb, BouncyExplosive, owner, aim, &world, &targets);
        assert!(blast.finished && bomb.finished);
        assert_eq!(blast.hit_targets, vec![0]);
        assert_eq!(blast.hit_points.first(), Some(&bomb.position));
    }

    #[test]
    fn sentry_turret_settles_and_fires_periodically_at_nearest_target() {
        let world = world_with_floor(80, 40, 20);
        let floor_y = 20.0 * TILE;
        let start = Vec2::new(10.0 * TILE, 18.0 * TILE);
        let targets = [
            EnemyTarget {
                position: Vec2::new(10.0 * TILE, floor_y - 16.0),
                active: false,
            },
            EnemyTarget::new(Vec2::new(20.0 * TILE, floor_y - 40.0)),
            EnemyTarget::new(Vec2::new(35.0 * TILE, floor_y - 40.0)),
        ];
        let mut state = WeaponProjState::new(start);
        let mut fired = Vec::new();
        let total = SENTRY_FIRE_PERIOD * 2;
        for tick in 1..=total {
            let res = step_weapon_proj(&mut state, SentryTurret, start, start, &world, &targets);
            assert!((state.position.x - start.x).abs() < 1.0e-3);
            if !res.hit_targets.is_empty() || !res.hit_points.is_empty() {
                assert!(!res.hit_points.is_empty());
                fired.push((tick, res.hit_targets.clone()));
            }
        }
        assert_eq!(fired.len(), 2);
        assert_eq!(fired[0].0, SENTRY_FIRE_PERIOD);
        assert_eq!(fired[1].0, SENTRY_FIRE_PERIOD * 2);
        assert_eq!(fired[0].1, vec![1]);
        assert_eq!(fired[1].1, vec![1]);
        assert!(state.position.y > start.y + 10.0);
        assert_eq!(state.velocity, Vec2::ZERO);

        let far_targets = [EnemyTarget::new(Vec2::new(70.0 * TILE, floor_y - 16.0))];
        let mut idle = WeaponProjState::new(start);
        let mut idle_fired = false;
        for _ in 0..SENTRY_FIRE_PERIOD * 2 {
            let res = step_weapon_proj(&mut idle, SentryTurret, start, start, &world, &far_targets);
            if !res.hit_targets.is_empty() || !res.hit_points.is_empty() {
                idle_fired = true;
            }
        }
        assert!(!idle_fired);
    }
}
