//! Deterministic vanilla-style 20-frame player animation state machine.
//!
//! The player sprite sheets use 40x56 frames stacked vertically, with frame
//! indices `0..20`:
//!
//! - `0`: idle standing
//! - `1..=4`: item use / arm swing poses (overhead through low)
//! - `5`: airborne / jumping
//! - `6`: sitting / mounted
//! - `7..=19`: walking / running cycle
//! - `10`: swimming / climbing pose (when in water or grappling)
//!
//! Angles use screen-space radians: `0` points right/forward, positive values
//! rotate downward, `-PI/2` points up, and `+PI/2` points down. Item offsets
//! are in pixels relative to the player's shoulder/center origin and already
//! include facing.

use tr_core::Vec2;

/// Number of vertical frames in each player sprite sheet.
pub const PLAYER_FRAME_COUNT: u8 = 20;
/// Width of a player sprite frame in pixels.
pub const PLAYER_FRAME_WIDTH: u32 = 40;
/// Height of a player sprite frame in pixels.
pub const PLAYER_FRAME_HEIGHT: u32 = 56;

/// Idle standing frame.
pub const FRAME_IDLE: u8 = 0;
/// First item-use/arm-swing frame.
pub const FRAME_USE_FIRST: u8 = 1;
/// Last item-use/arm-swing frame.
pub const FRAME_USE_LAST: u8 = 4;
/// Airborne/jumping frame.
pub const FRAME_JUMP: u8 = 5;
/// Sitting/mounted frame.
pub const FRAME_SIT_MOUNT: u8 = 6;
/// First walking leg frame.
pub const FRAME_WALK_FIRST: u8 = 7;
/// Last walking leg frame.
pub const FRAME_WALK_LAST: u8 = 19;
/// Swimming/climbing frame.
pub const FRAME_SWIM_CLIMB: u8 = 10;

const PI: f32 = core::f32::consts::PI;
const TAU: f32 = PI * 2.0;
const FRAC_PI_2: f32 = core::f32::consts::FRAC_PI_2;

/// Full leg-cycle phase length. The 14-frame vanilla run cycle is sampled
/// across the available walking frames `7..=19`.
const LEG_CYCLE_PHASE: f32 = 14.0;
const LEG_HALF_CYCLE_PHASE: f32 = LEG_CYCLE_PHASE * 0.5;
const WALK_FRAME_COUNT: f32 = (FRAME_WALK_LAST - FRAME_WALK_FIRST + 1) as f32;
/// Phase units advanced per tick for each pixel/tick of horizontal speed.
const LEG_CYCLE_RATE: f32 = 0.2;
const MOVING_EPSILON: f32 = 0.05;
const FACING_AIM_EPSILON: f32 = 0.01;
/// Hand/item distance from the player origin while swinging or aiming.
const ITEM_REACH: f32 = 12.0;

/// How the currently used item is held or animated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimUseStyle {
    /// No item-use animation.
    #[default]
    None,
    /// Overhead-to-low swing arc using frames `1..=4`.
    Swing,
    /// Forward thrust using the forward item pose.
    Thrust,
    /// Directional aim using `aim_angle_rad`.
    Shoot,
    /// Item held overhead (for example a rope coil or hook).
    HoldUp,
    /// Item raised to the mouth (potions/food).
    Drink,
}

/// Inputs for one simulation tick of the player animation state machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerAnimInput {
    /// Player velocity in pixels per tick.
    pub velocity: Vec2,
    /// Whether the player is standing on solid ground.
    pub on_ground: bool,
    /// Whether the player is submerged/in water.
    pub in_water: bool,
    /// Whether the player is mounted.
    pub mounted: bool,
    /// Whether the player is sitting.
    pub sitting: bool,
    /// Whether the player is grappling/hooked.
    pub grappling: bool,
    /// Item use progress in `0.0..=1.0`, if an item is being used.
    pub item_use_progress: Option<f32>,
    /// Style of the active item use animation.
    pub use_style: AnimUseStyle,
    /// Aim angle in screen-space radians (`0` right, positive down).
    pub aim_angle_rad: f32,
    /// Optional facing override: positive is right, negative is left.
    pub facing_override: Option<i8>,
}

impl Default for PlayerAnimInput {
    fn default() -> Self {
        Self {
            velocity: Vec2::ZERO,
            on_ground: true,
            in_water: false,
            mounted: false,
            sitting: false,
            grappling: false,
            item_use_progress: None,
            use_style: AnimUseStyle::None,
            aim_angle_rad: 0.0,
            facing_override: None,
        }
    }
}

/// Output state of the player animation machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerAnimState {
    /// Whether the player sprite faces right.
    pub facing_right: bool,
    /// Selected head frame index (`0..20`).
    pub head_frame: u8,
    /// Selected body frame index (`0..20`).
    pub body_frame: u8,
    /// Selected leg frame index (`0..20`).
    pub leg_frame: u8,
    /// Continuous phase within the 14-frame walk cycle (`0.0..14.0`).
    pub leg_counter: f32,
    /// World-space held item rotation in radians.
    pub item_rotation_rad: f32,
    /// Held item offset in pixels relative to the player origin.
    pub item_offset: Vec2,
    /// True on ticks where a footstep sound/dust should trigger.
    pub step_triggered: bool,
    /// World-space composite front-arm rotation in radians.
    pub composite_arm_angle: f32,
}

impl Default for PlayerAnimState {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerAnimState {
    /// Creates the default idle, right-facing animation state.
    pub const fn new() -> Self {
        Self {
            facing_right: true,
            head_frame: FRAME_IDLE,
            body_frame: FRAME_IDLE,
            leg_frame: FRAME_IDLE,
            leg_counter: 0.0,
            item_rotation_rad: 0.0,
            item_offset: Vec2::ZERO,
            step_triggered: false,
            composite_arm_angle: FRAC_PI_2,
        }
    }

    /// Advances the animation state machine by one deterministic tick.
    pub fn step(&mut self, input: PlayerAnimInput) {
        self.step_triggered = false;
        self.update_facing(&input);

        let progress = input.item_use_progress.map(clamp_unit);
        let use_active = progress.is_some() && input.use_style != AnimUseStyle::None;

        // Start from neutral held-item/arm pose; active use styles overwrite it.
        self.item_rotation_rad = 0.0;
        self.item_offset = Vec2::ZERO;
        self.composite_arm_angle = FRAC_PI_2;

        if use_active {
            if let Some(progress) = progress {
                self.apply_item_use(input.use_style, progress, input.aim_angle_rad);
            }
        }

        // Mounted/sitting overrides all locomotion and use poses.
        if input.mounted || input.sitting {
            self.set_pose(FRAME_SIT_MOUNT);
            self.reset_locomotion();
            self.composite_arm_angle = FRAC_PI_2;
            self.item_rotation_rad = 0.0;
            self.item_offset = Vec2::ZERO;
            return;
        }

        // Grappling and water use the swimming/climbing frame.
        if input.grappling || input.in_water {
            self.set_pose(FRAME_SWIM_CLIMB);
            self.reset_locomotion();
            if !use_active {
                let facing_sign = if self.facing_right { 1.0 } else { -1.0 };
                self.composite_arm_angle = FRAC_PI_2 - facing_sign * 0.45;
            }
            return;
        }

        // Airborne players snap to the jump frame.
        if !input.on_ground {
            self.set_pose(FRAME_JUMP);
            self.reset_locomotion();
            if !use_active {
                self.composite_arm_angle = FRAC_PI_2;
            }
            return;
        }

        // Grounded item use selects the pose appropriate to the use style.
        if use_active {
            let frame = input
                .item_use_progress
                .map(|value| use_pose_frame(input.use_style, clamp_unit(value)))
                .unwrap_or(FRAME_IDLE);
            self.set_pose(frame);
            self.reset_locomotion();
            return;
        }

        // Grounded walking/running cycle.
        let horizontal_speed = input.velocity.x.abs();
        if horizontal_speed > MOVING_EPSILON {
            let old_phase = self.leg_counter;
            let advanced = old_phase + horizontal_speed * LEG_CYCLE_RATE;
            let old_half = (old_phase / LEG_HALF_CYCLE_PHASE) as i32;
            let new_half = (advanced / LEG_HALF_CYCLE_PHASE) as i32;
            self.step_triggered = new_half != old_half;

            let phase = advanced % LEG_CYCLE_PHASE;
            self.leg_counter = phase;
            let sample = (phase / LEG_CYCLE_PHASE) * WALK_FRAME_COUNT;
            let frame_offset = (sample as u8).min(WALK_FRAME_COUNT as u8 - 1);
            let frame = FRAME_WALK_FIRST + frame_offset;
            self.set_pose(frame);

            let facing_sign = if self.facing_right { 1.0 } else { -1.0 };
            let swing = sin_cos(phase / LEG_CYCLE_PHASE * TAU).0 * 0.55;
            self.composite_arm_angle = FRAC_PI_2 + facing_sign * swing;
        } else {
            self.set_pose(FRAME_IDLE);
            self.leg_counter = 0.0;
            self.composite_arm_angle = FRAC_PI_2;
        }
    }

    fn set_pose(&mut self, frame: u8) {
        let frame = frame.min(PLAYER_FRAME_COUNT - 1);
        self.head_frame = frame;
        self.body_frame = frame;
        self.leg_frame = frame;
    }

    fn reset_locomotion(&mut self) {
        self.leg_counter = 0.0;
        self.step_triggered = false;
    }

    fn update_facing(&mut self, input: &PlayerAnimInput) {
        if let Some(override_dir) = input.facing_override {
            if override_dir > 0 {
                self.facing_right = true;
                return;
            }
            if override_dir < 0 {
                self.facing_right = false;
                return;
            }
        }

        let use_active = input.item_use_progress.is_some() && input.use_style != AnimUseStyle::None;

        if use_active && input.use_style != AnimUseStyle::Drink {
            let cosine = if input.aim_angle_rad.is_finite() {
                sin_cos(input.aim_angle_rad).1
            } else {
                0.0
            };
            if cosine > FACING_AIM_EPSILON {
                self.facing_right = true;
                return;
            }
            if cosine < -FACING_AIM_EPSILON {
                self.facing_right = false;
                return;
            }
            if input.use_style == AnimUseStyle::Shoot {
                // Aiming straight up or down preserves the current facing.
                return;
            }
        }

        if input.velocity.x.abs() > MOVING_EPSILON {
            self.facing_right = input.velocity.x > 0.0;
        }
    }

    fn apply_item_use(&mut self, style: AnimUseStyle, progress: f32, aim_angle_rad: f32) {
        let facing_sign = if self.facing_right { 1.0 } else { -1.0 };
        match style {
            AnimUseStyle::None => {}
            AnimUseStyle::Swing => {
                // Right-facing swings rotate clockwise from overhead to low;
                // left-facing arcs mirror the world-space rotation.
                let angle = -FRAC_PI_2 + facing_sign * progress * PI;
                self.item_rotation_rad = angle;
                self.composite_arm_angle = angle;
                let (sin, cos) = sin_cos(angle);
                self.item_offset = Vec2::new(cos * ITEM_REACH, sin * ITEM_REACH);
            }
            AnimUseStyle::Thrust => {
                let angle = if self.facing_right { 0.0 } else { PI };
                self.item_rotation_rad = angle;
                self.composite_arm_angle = angle;
                self.item_offset = Vec2::new(facing_sign * ITEM_REACH, 0.0);
            }
            AnimUseStyle::Shoot => {
                let angle = if aim_angle_rad.is_finite() {
                    wrap_angle(aim_angle_rad)
                } else {
                    0.0
                };
                self.item_rotation_rad = angle;
                self.composite_arm_angle = angle;
                let (sin, cos) = sin_cos(angle);
                self.item_offset = Vec2::new(cos * ITEM_REACH, sin * ITEM_REACH);
            }
            AnimUseStyle::HoldUp => {
                self.item_rotation_rad = -FRAC_PI_2;
                self.composite_arm_angle = -FRAC_PI_2;
                self.item_offset = Vec2::new(facing_sign * 2.0, -ITEM_REACH);
            }
            AnimUseStyle::Drink => {
                let mouth_offset = Vec2::new(facing_sign * 4.0, -9.0);
                let arm_angle = if self.facing_right {
                    -1.152_572
                } else {
                    -1.989_021
                };
                self.item_offset = mouth_offset;
                self.item_rotation_rad = arm_angle;
                self.composite_arm_angle = arm_angle;
            }
        }
    }
}

/// Vertical head/hair bob offset in pixels for a walking leg frame.
///
/// Terraria bobs the head and hair down by 2 pixels on alternating stride
/// frames of the walking cycle. Non-walking frames do not bob.
pub fn hair_bob_offset_y(leg_frame: u8) -> i32 {
    if (FRAME_WALK_FIRST..=FRAME_WALK_LAST).contains(&leg_frame) && leg_frame % 2 == 0 {
        2
    } else {
        0
    }
}

fn use_pose_frame(style: AnimUseStyle, progress: f32) -> u8 {
    match style {
        AnimUseStyle::None => FRAME_IDLE,
        AnimUseStyle::Swing => {
            let slot = ((progress * 4.0) as u8).min(3);
            FRAME_USE_FIRST + slot
        }
        AnimUseStyle::Thrust | AnimUseStyle::Shoot | AnimUseStyle::Drink => 2,
        AnimUseStyle::HoldUp => FRAME_USE_FIRST,
    }
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn wrap_angle(mut angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    angle %= TAU;
    if angle > PI {
        angle -= TAU;
    } else if angle < -PI {
        angle += TAU;
    }
    angle
}

/// Small no-std sine/cosine approximation with range reduction.
fn sin_cos(angle: f32) -> (f32, f32) {
    let wrapped = wrap_angle(angle);
    if wrapped > FRAC_PI_2 {
        let (sin, cos) = sin_cos_unit(PI - wrapped);
        (sin, -cos)
    } else if wrapped < -FRAC_PI_2 {
        let (sin, cos) = sin_cos_unit(-PI - wrapped);
        (sin, -cos)
    } else {
        sin_cos_unit(wrapped)
    }
}

fn sin_cos_unit(x: f32) -> (f32, f32) {
    let x2 = x * x;
    let sin = x
        * (1.0
            + x2 * (-1.0 / 6.0
                + x2 * (1.0 / 120.0 + x2 * (-1.0 / 5_040.0 + x2 * (1.0 / 362_880.0)))));
    let cos = 1.0
        + x2 * (-0.5
            + x2 * (1.0 / 24.0
                + x2 * (-1.0 / 720.0 + x2 * (1.0 / 40_320.0 - x2 * (1.0 / 3_628_800.0)))));
    (sin, cos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.002,
            "expected {expected}, got {actual}"
        );
    }

    fn grounded_input() -> PlayerAnimInput {
        PlayerAnimInput {
            on_ground: true,
            ..PlayerAnimInput::default()
        }
    }

    #[test]
    fn idle_selects_frame_zero() {
        let mut state = PlayerAnimState::default();
        state.step(grounded_input());
        assert_eq!(state.head_frame, 0);
        assert_eq!(state.body_frame, 0);
        assert_eq!(state.leg_frame, 0);
        assert_eq!(state.leg_counter, 0.0);
        assert!(!state.step_triggered);
        assert_close(state.composite_arm_angle, FRAC_PI_2);
    }

    #[test]
    fn airborne_snaps_to_jump_frame_five() {
        let mut state = PlayerAnimState::default();
        let input = PlayerAnimInput {
            velocity: Vec2::new(3.0, -6.0),
            on_ground: false,
            ..PlayerAnimInput::default()
        };
        state.step(input);
        assert_eq!(state.head_frame, FRAME_JUMP);
        assert_eq!(state.body_frame, FRAME_JUMP);
        assert_eq!(state.leg_frame, FRAME_JUMP);
        assert!(!state.step_triggered);
    }

    #[test]
    fn walk_cycle_progresses_and_triggers_two_steps_per_cycle() {
        let mut state = PlayerAnimState::default();
        // 2.5 px/tick * 0.2 = 0.5 phase/tick -> 28 ticks per full cycle.
        let input = PlayerAnimInput {
            velocity: Vec2::new(2.5, 0.0),
            on_ground: true,
            ..PlayerAnimInput::default()
        };
        let mut steps = 0;
        let mut saw_walk_frame = false;
        for _ in 0..28 {
            state.step(input);
            if state.step_triggered {
                steps += 1;
            }
            assert!((FRAME_WALK_FIRST..=FRAME_WALK_LAST).contains(&state.leg_frame));
            if state.leg_frame != FRAME_WALK_FIRST {
                saw_walk_frame = true;
            }
        }
        assert_eq!(steps, 2);
        assert!(saw_walk_frame);
        assert!(state.leg_counter < LEG_CYCLE_PHASE);
    }

    #[test]
    fn leg_counter_speed_is_proportional_to_horizontal_speed() {
        let mut slow = PlayerAnimState::default();
        let mut fast = PlayerAnimState::default();
        slow.step(PlayerAnimInput {
            velocity: Vec2::new(1.0, 0.0),
            on_ground: true,
            ..PlayerAnimInput::default()
        });
        fast.step(PlayerAnimInput {
            velocity: Vec2::new(4.0, 0.0),
            on_ground: true,
            ..PlayerAnimInput::default()
        });
        assert!(slow.leg_counter > 0.0);
        assert_close(fast.leg_counter, slow.leg_counter * 4.0);
    }

    #[test]
    fn swing_arc_progresses_through_frames_one_to_four() {
        let mut state = PlayerAnimState::default();
        let mut previous_rotation = f32::NEG_INFINITY;
        let mut seen_frames = [false; 5];

        for progress in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let input = PlayerAnimInput {
                velocity: Vec2::ZERO,
                on_ground: true,
                item_use_progress: Some(progress),
                use_style: AnimUseStyle::Swing,
                ..PlayerAnimInput::default()
            };
            state.step(input);
            assert!((FRAME_USE_FIRST..=FRAME_USE_LAST).contains(&state.body_frame));
            assert!(state.item_rotation_rad >= previous_rotation);
            previous_rotation = state.item_rotation_rad;
            seen_frames[state.body_frame as usize] = true;
        }

        // Every swing pose is visited, with the final sample at pose 4.
        assert!(seen_frames[1] && seen_frames[2] && seen_frames[3] && seen_frames[4]);
        assert_close(state.item_rotation_rad, FRAC_PI_2);
        assert_close(state.item_offset.x, 0.0);
        assert_close(state.item_offset.y, ITEM_REACH);
    }

    #[test]
    fn swing_arc_starts_overhead_and_mirrors_left() {
        let mut state = PlayerAnimState::default();
        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.0),
            use_style: AnimUseStyle::Swing,
            facing_override: Some(-1),
            ..PlayerAnimInput::default()
        });
        assert!(!state.facing_right);
        assert_close(state.item_rotation_rad, -FRAC_PI_2);
        assert!(state.item_offset.y < 0.0);

        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.5),
            use_style: AnimUseStyle::Swing,
            facing_override: Some(-1),
            ..PlayerAnimInput::default()
        });
        assert!(state.item_offset.x < 0.0);
        assert_close(state.item_offset.x, -ITEM_REACH);

        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(1.0),
            use_style: AnimUseStyle::Swing,
            facing_override: Some(-1),
            ..PlayerAnimInput::default()
        });
        assert!(state.item_offset.y > 0.0);
        assert_close(state.item_offset.y, ITEM_REACH);
    }

    #[test]
    fn shoot_tracks_aim_angle_and_updates_facing() {
        let mut state = PlayerAnimState::default();

        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.5),
            use_style: AnimUseStyle::Shoot,
            aim_angle_rad: 0.7,
            ..PlayerAnimInput::default()
        });
        assert!(state.facing_right);
        assert_close(state.composite_arm_angle, 0.7);
        assert_close(state.item_rotation_rad, 0.7);
        assert!(state.item_offset.x > 0.0);

        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.5),
            use_style: AnimUseStyle::Shoot,
            aim_angle_rad: PI * 0.75,
            ..PlayerAnimInput::default()
        });
        assert!(!state.facing_right);
        assert_close(state.composite_arm_angle, PI * 0.75);
        assert!(state.item_offset.x < 0.0);
        assert!(state.item_offset.y > 0.0);

        // Straight-up aim keeps the previous facing while aligning the arm.
        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.5),
            use_style: AnimUseStyle::Shoot,
            aim_angle_rad: -FRAC_PI_2,
            ..PlayerAnimInput::default()
        });
        assert!(!state.facing_right);
        assert_close(state.composite_arm_angle, -FRAC_PI_2);
        assert!(state.item_offset.y < 0.0);
    }

    #[test]
    fn hold_up_and_drink_use_overhead_and_mouth_poses() {
        let mut state = PlayerAnimState::default();
        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.4),
            use_style: AnimUseStyle::HoldUp,
            ..PlayerAnimInput::default()
        });
        assert_eq!(state.body_frame, FRAME_USE_FIRST);
        assert_close(state.composite_arm_angle, -FRAC_PI_2);
        assert!(state.item_offset.y < 0.0);

        state.step(PlayerAnimInput {
            on_ground: true,
            item_use_progress: Some(0.8),
            use_style: AnimUseStyle::Drink,
            ..PlayerAnimInput::default()
        });
        assert!((FRAME_USE_FIRST..=FRAME_USE_LAST).contains(&state.body_frame));
        assert!(state.item_offset.y < 0.0);
        assert!(state.item_offset.x > 0.0);
        assert!(state.composite_arm_angle < 0.0);
    }

    #[test]
    fn mount_sit_and_swim_poses_override_locomotion() {
        let mut state = PlayerAnimState::default();

        state.step(PlayerAnimInput {
            velocity: Vec2::new(4.0, 0.0),
            mounted: true,
            ..PlayerAnimInput::default()
        });
        assert_eq!(state.head_frame, FRAME_SIT_MOUNT);
        assert_eq!(state.body_frame, FRAME_SIT_MOUNT);
        assert_eq!(state.leg_frame, FRAME_SIT_MOUNT);
        assert!(!state.step_triggered);
        assert_eq!(state.leg_counter, 0.0);

        state.step(PlayerAnimInput {
            sitting: true,
            on_ground: false,
            ..PlayerAnimInput::default()
        });
        assert_eq!(state.body_frame, FRAME_SIT_MOUNT);
        assert_eq!(state.leg_frame, FRAME_SIT_MOUNT);

        state.step(PlayerAnimInput {
            in_water: true,
            on_ground: false,
            velocity: Vec2::new(2.0, 0.0),
            ..PlayerAnimInput::default()
        });
        assert_eq!(state.head_frame, FRAME_SWIM_CLIMB);
        assert_eq!(state.body_frame, FRAME_SWIM_CLIMB);
        assert_eq!(state.leg_frame, FRAME_SWIM_CLIMB);

        state.step(PlayerAnimInput {
            grappling: true,
            on_ground: false,
            ..PlayerAnimInput::default()
        });
        assert_eq!(state.body_frame, FRAME_SWIM_CLIMB);
        assert_eq!(state.leg_frame, FRAME_SWIM_CLIMB);
    }

    #[test]
    fn facing_tracks_motion_and_honors_override() {
        let mut state = PlayerAnimState::default();
        state.step(PlayerAnimInput {
            velocity: Vec2::new(-3.0, 0.0),
            on_ground: true,
            ..PlayerAnimInput::default()
        });
        assert!(!state.facing_right);

        state.step(PlayerAnimInput {
            velocity: Vec2::ZERO,
            on_ground: true,
            facing_override: Some(1),
            ..PlayerAnimInput::default()
        });
        assert!(state.facing_right);
    }

    #[test]
    fn hair_bob_offsets_walking_stride_frames() {
        for frame in 0..20 {
            let expected = if (8..=18).contains(&frame) && frame % 2 == 0 {
                2
            } else {
                0
            };
            assert_eq!(hair_bob_offset_y(frame), expected, "frame {frame}");
        }
    }
}
