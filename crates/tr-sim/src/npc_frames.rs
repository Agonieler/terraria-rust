//! Vanilla Terraria v1.4.6.2 NPC sprite frame tables and deterministic
//! animation stepping.
//!
//! Frame indices follow the vanilla spritesheet layout for each animation
//! family. One call to [`step_npc_anim`] advances by one simulation tick.

use tr_core::{NpcId, Vec2};

/// Animation family used to interpret an NPC's spritesheet frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcAnimKind {
    /// Slimes: grounded squish (frame 0) versus airborne hop frames.
    Slime,
    /// Ground fighters such as zombies, skeletons, and unicorns.
    Fighter,
    /// Rotating flying eyes and fishron-style swimmers.
    FlyingEye,
    /// Bats with a fast wing-flap cycle.
    Bat,
    /// Town NPCs with idle, jump, walk, talk/attack, and sit/party frames.
    TownNpc,
    /// Hopping critters such as bunnies (0 idle, 1..=6 hop).
    CritterHop,
    /// Flying critters and small flyers with a flap/glide cycle.
    CritterFly,
    /// Two-phase bosses whose sheet splits into phase 1 and phase 2 halves.
    BossTwoPhase,
    /// Mimics: frame 0 is the dormant chest, 1..=5 the hopping form.
    Mimic,
    /// Static single-frame NPCs.
    SingleFrame,
}

/// Static frame table information for one NPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NpcFrameSpec {
    /// Number of frames in the vanilla spritesheet.
    pub frame_count: u8,
    /// Animation behavior family.
    pub anim_kind: NpcAnimKind,
    /// Whether the unflipped spritesheet faces left.
    pub default_faces_left: bool,
    /// Vertical draw offset in pixels relative to the NPC position.
    pub draw_offset_y: i32,
}

/// Mutable per-NPC animation state advanced by [`step_npc_anim`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NpcAnimState {
    /// Current spritesheet frame index.
    pub frame: u8,
    /// Tick counter driving frame cycling.
    pub counter: f32,
    /// Whether the sprite currently faces right.
    pub facing_right: bool,
    /// Rotation in radians for velocity-rotating NPCs.
    pub rotation_rad: f32,
}

impl NpcAnimState {
    /// Create state with the orientation implied by `spec`.
    pub const fn new(spec: NpcFrameSpec) -> Self {
        Self {
            frame: 0,
            counter: 0.0,
            facing_right: !spec.default_faces_left,
            rotation_rad: 0.0,
        }
    }
}

impl Default for NpcAnimState {
    fn default() -> Self {
        Self {
            frame: 0,
            counter: 0.0,
            facing_right: true,
            rotation_rad: 0.0,
        }
    }
}

const fn npc_spec(
    frame_count: u8,
    anim_kind: NpcAnimKind,
    default_faces_left: bool,
) -> NpcFrameSpec {
    NpcFrameSpec {
        frame_count,
        anim_kind,
        default_faces_left,
        draw_offset_y: 0,
    }
}

const fn town_spec(frame_count: u8) -> NpcFrameSpec {
    npc_spec(frame_count, NpcAnimKind::TownNpc, true)
}

/// Return the verified vanilla frame specification for an NPC ID.
///
/// Unknown IDs fall back to a static single-frame sprite.
pub fn npc_frame_spec(npc_id: NpcId) -> NpcFrameSpec {
    match npc_id.get() {
        // Slimes: Blue, Lava, Dungeon, Ice, Jungle.
        1 | 59 | 141 | 147 | 153 => npc_spec(2, NpcAnimKind::Slime, false),
        // Demon Eye, Wandering Eye.
        2 | 133 => npc_spec(2, NpcAnimKind::FlyingEye, true),
        // Zombie, Blood Zombie, Possessed Armor.
        3 | 140 | 489 => npc_spec(3, NpcAnimKind::Fighter, true),
        // Eye of Cthulhu.
        4 => npc_spec(6, NpcAnimKind::BossTwoPhase, true),
        // Eater of Souls, Corruptor, Crimera.
        6 | 94 | 173 => npc_spec(2, NpcAnimKind::CritterFly, true),
        // Skeleton, Angry Bones.
        21 | 31 => npc_spec(15, NpcAnimKind::Fighter, true),
        // Town NPCs with 26 frames.
        17 | 18 | 19 | 20 | 22 | 54 | 107 | 108 | 124 | 369 => town_spec(26),
        // Demolitionist has a 25-frame sheet.
        38 => town_spec(25),
        // Dark Caster.
        32 => npc_spec(3, NpcAnimKind::Fighter, true),
        // Skeletron Head.
        35 => npc_spec(1, NpcAnimKind::SingleFrame, true),
        // Hornet.
        42 => npc_spec(3, NpcAnimKind::CritterFly, true),
        // Bunny: idle plus six hop frames.
        46 => npc_spec(7, NpcAnimKind::CritterHop, true),
        // Bats: Cave, Hellbat, Giant Bat, Ice Bat, Jungle Bat.
        49 | 60 | 93 | 150 | 151 => npc_spec(4, NpcAnimKind::Bat, true),
        // King Slime.
        50 => npc_spec(6, NpcAnimKind::Slime, false),
        // Demon, Red Devil.
        62 => npc_spec(2, NpcAnimKind::CritterFly, true),
        156 => npc_spec(5, NpcAnimKind::CritterFly, true),
        // Bird, Pixie.
        74 => npc_spec(5, NpcAnimKind::CritterFly, true),
        75 => npc_spec(4, NpcAnimKind::CritterFly, true),
        // Mimic.
        85 => npc_spec(6, NpcAnimKind::Mimic, true),
        // Unicorn.
        86 => npc_spec(16, NpcAnimKind::Fighter, true),
        // Wall of Flesh.
        113 => npc_spec(2, NpcAnimKind::BossTwoPhase, true),
        // Queen Bee.
        222 => npc_spec(12, NpcAnimKind::CritterFly, true),
        // Plantera.
        262 => npc_spec(8, NpcAnimKind::Fighter, true),
        // Duke Fishron.
        370 => npc_spec(8, NpcAnimKind::FlyingEye, true),
        // Moon Lord Core.
        398 => npc_spec(1, NpcAnimKind::SingleFrame, true),
        // Unknown NPCs use a safe static default.
        _ => npc_spec(1, NpcAnimKind::SingleFrame, true),
    }
}

const COUNTER_WRAP: f32 = 100_000.0;
const EPSILON: f32 = 0.1;

fn abs_f32(value: f32) -> f32 {
    if value < 0.0 { -value } else { value }
}

/// Deterministic `atan2(y, x)` approximation for `no_std` rotation updates.
fn atan2_f32(y: f32, x: f32) -> f32 {
    const PI: f32 = 3.141_592_8;
    const HALF_PI: f32 = 1.570_796_4;

    if !x.is_finite() || !y.is_finite() {
        return 0.0;
    }
    if x == 0.0 && y == 0.0 {
        return 0.0;
    }
    let abs_y = abs_f32(y);
    let abs_x = abs_f32(x);
    let (ratio, swapped) = if abs_y <= abs_x {
        (abs_y / abs_x, false)
    } else {
        (abs_x / abs_y, true)
    };
    let squared = ratio * ratio;
    let mut angle =
        (((-0.046_496_475 * squared + 0.159_314_22) * squared - 0.327_622_76) * squared + 1.0)
            * ratio;
    if swapped {
        angle = HALF_PI - angle;
    }
    if x < 0.0 {
        angle = PI - angle;
    }
    if y < 0.0 {
        angle = -angle;
    }
    angle
}

fn advance_counter(state: &mut NpcAnimState) -> u32 {
    state.counter += 1.0;
    if !state.counter.is_finite() || state.counter < 0.0 || state.counter >= COUNTER_WRAP {
        state.counter = 0.0;
    }
    state.counter as u32
}

fn max_frame(spec: NpcFrameSpec) -> u8 {
    spec.frame_count.saturating_sub(1)
}

fn clamp_frame(frame: u8, spec: NpcFrameSpec) -> u8 {
    let max = max_frame(spec);
    if frame > max { max } else { frame }
}

fn cycle_frame(base: u8, count: u8, cadence: u32, tick: u32) -> u8 {
    if count <= 1 {
        return base;
    }
    let cadence = if cadence == 0 { 1 } else { cadence };
    let offset = ((tick / cadence) % u32::from(count)) as u8;
    base.saturating_add(offset)
}

/// Advance one NPC animation tick.
///
/// Frame selection is deterministic for a given state and inputs. Rotation is
/// derived from velocity for Demon Eyes, Eye of Cthulhu, and Duke Fishron.
#[allow(clippy::too_many_arguments)]
pub fn step_npc_anim(
    state: &mut NpcAnimState,
    spec: NpcFrameSpec,
    velocity: Vec2,
    on_ground: bool,
    phase2: bool,
    dormant: bool,
    talking: bool,
) {
    let was_fresh = state.counter == 0.0;
    let tick = advance_counter(state);
    let max = max_frame(spec);

    // Facing follows horizontal velocity; preserve it while nearly idle and
    // apply the spritesheet's natural orientation on a fresh state.
    if velocity.x.is_finite() && velocity.x > EPSILON {
        state.facing_right = true;
    } else if velocity.x.is_finite() && velocity.x < -EPSILON {
        state.facing_right = false;
    } else if was_fresh {
        state.facing_right = !spec.default_faces_left;
    }

    // Rotation: flying eyes (Demon Eye, Fishron) and Eye of Cthulhu rotate
    // with velocity. Other families keep rotation at zero.
    let rotates_with_velocity = match spec.anim_kind {
        NpcAnimKind::FlyingEye => true,
        NpcAnimKind::BossTwoPhase => spec.frame_count == 6,
        _ => false,
    };
    state.rotation_rad = if rotates_with_velocity {
        atan2_f32(velocity.y, velocity.x)
    } else {
        0.0
    };

    state.frame = match spec.anim_kind {
        NpcAnimKind::Slime => {
            if on_ground && abs_f32(velocity.y) <= EPSILON {
                0
            } else if spec.frame_count <= 2 {
                clamp_frame(1, spec)
            } else {
                let base = spec.frame_count / 2;
                clamp_frame(cycle_frame(base, spec.frame_count - base, 4, tick), spec)
            }
        }
        NpcAnimKind::Fighter => {
            if !on_ground {
                clamp_frame(1, spec)
            } else if velocity.x.is_finite() && abs_f32(velocity.x) > EPSILON {
                clamp_frame(cycle_frame(0, spec.frame_count, 4, tick), spec)
            } else {
                0
            }
        }
        NpcAnimKind::FlyingEye => clamp_frame(cycle_frame(0, spec.frame_count, 4, tick), spec),
        NpcAnimKind::Bat => clamp_frame(cycle_frame(0, spec.frame_count, 3, tick), spec),
        NpcAnimKind::TownNpc => {
            if talking {
                clamp_frame(16 + ((tick / 6) % 5) as u8, spec)
            } else if !on_ground {
                clamp_frame(1, spec)
            } else if velocity.x.is_finite() && abs_f32(velocity.x) > EPSILON {
                clamp_frame(2 + ((tick / 4) % 14) as u8, spec)
            } else {
                0
            }
        }
        NpcAnimKind::CritterHop => {
            if !on_ground && max >= 1 {
                1 + ((tick / 3) % u32::from(max)) as u8
            } else {
                0
            }
        }
        NpcAnimKind::CritterFly => clamp_frame(cycle_frame(0, spec.frame_count, 4, tick), spec),
        NpcAnimKind::BossTwoPhase => {
            if spec.frame_count <= 1 {
                0
            } else {
                let split = (spec.frame_count / 2).max(1);
                let (base, count) = if phase2 {
                    (split, spec.frame_count - split)
                } else {
                    (0, split)
                };
                clamp_frame(cycle_frame(base, count, 8, tick), spec)
            }
        }
        NpcAnimKind::Mimic => {
            if dormant || max == 0 {
                0
            } else {
                1 + ((tick / 4) % u32::from(max)) as u8
            }
        }
        NpcAnimKind::SingleFrame => 0,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: u16) -> NpcId {
        NpcId::new(raw).expect("valid NPC ID")
    }

    fn approx(a: f32, b: f32) -> bool {
        abs_f32(a - b) < 1e-3
    }

    #[test]
    fn verified_frame_counts_and_kinds() {
        use NpcAnimKind::*;
        let cases: &[(u16, u8, NpcAnimKind)] = &[
            (1, 2, Slime),
            (59, 2, Slime),
            (141, 2, Slime),
            (147, 2, Slime),
            (153, 2, Slime),
            (2, 2, FlyingEye),
            (133, 2, FlyingEye),
            (3, 3, Fighter),
            (140, 3, Fighter),
            (489, 3, Fighter),
            (4, 6, BossTwoPhase),
            (6, 2, CritterFly),
            (94, 2, CritterFly),
            (173, 2, CritterFly),
            (21, 15, Fighter),
            (31, 15, Fighter),
            (17, 26, TownNpc),
            (18, 26, TownNpc),
            (19, 26, TownNpc),
            (20, 26, TownNpc),
            (22, 26, TownNpc),
            (38, 25, TownNpc),
            (54, 26, TownNpc),
            (107, 26, TownNpc),
            (108, 26, TownNpc),
            (124, 26, TownNpc),
            (369, 26, TownNpc),
            (32, 3, Fighter),
            (35, 1, SingleFrame),
            (42, 3, CritterFly),
            (46, 7, CritterHop),
            (49, 4, Bat),
            (50, 6, Slime),
            (60, 4, Bat),
            (62, 2, CritterFly),
            (74, 5, CritterFly),
            (75, 4, CritterFly),
            (85, 6, Mimic),
            (86, 16, Fighter),
            (93, 4, Bat),
            (113, 2, BossTwoPhase),
            (150, 4, Bat),
            (151, 4, Bat),
            (156, 5, CritterFly),
            (222, 12, CritterFly),
            (262, 8, Fighter),
            (370, 8, FlyingEye),
            (398, 1, SingleFrame),
        ];
        for &(raw, frame_count, kind) in cases {
            let spec = npc_frame_spec(id(raw));
            assert_eq!(spec.frame_count, frame_count, "NPC {raw} frame count");
            assert_eq!(spec.anim_kind, kind, "NPC {raw} anim kind");
        }
    }

    #[test]
    fn slime_squishes_on_ground_and_hops_in_air() {
        let spec = npc_frame_spec(id(1));
        assert_eq!(spec.anim_kind, NpcAnimKind::Slime);
        assert_eq!(spec.frame_count, 2);

        let mut state = NpcAnimState::new(spec);
        step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, false, false);
        assert_eq!(state.frame, 0);

        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(2.0, -4.0),
            false,
            false,
            false,
            false,
        );
        assert_eq!(state.frame, 1);
        assert!(state.facing_right);

        // King Slime exposes six frames and cycles upper frames while airborne.
        let king = npc_frame_spec(id(50));
        assert_eq!(king.anim_kind, NpcAnimKind::Slime);
        let mut king_state = NpcAnimState::new(king);
        let mut saw_upper = false;
        for _ in 0..40 {
            step_npc_anim(
                &mut king_state,
                king,
                Vec2::new(2.0, -5.0),
                false,
                false,
                false,
                false,
            );
            assert!(king_state.frame >= 3 && king_state.frame <= 5);
            if king_state.frame == 5 {
                saw_upper = true;
            }
        }
        assert!(saw_upper);

        step_npc_anim(&mut king_state, king, Vec2::ZERO, true, false, false, false);
        assert_eq!(king_state.frame, 0);
    }

    #[test]
    fn zombie_fighter_walk_cycle_and_facing() {
        let spec = npc_frame_spec(id(3));
        assert_eq!(spec.anim_kind, NpcAnimKind::Fighter);
        assert_eq!(spec.frame_count, 3);

        let mut state = NpcAnimState::new(spec);
        step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, false, false);
        assert_eq!(state.frame, 0);

        let mut seen = [false; 3];
        for _ in 0..40 {
            step_npc_anim(
                &mut state,
                spec,
                Vec2::new(1.5, 0.0),
                true,
                false,
                false,
                false,
            );
            assert!(state.frame <= 2);
            seen[state.frame as usize] = true;
        }
        assert!(seen[0] && seen[1] && seen[2]);
        assert!(state.facing_right);

        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(-1.5, 0.0),
            true,
            false,
            false,
            false,
        );
        assert!(!state.facing_right);

        // Airborne fighter uses the jump frame.
        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(1.5, -3.0),
            false,
            false,
            false,
            false,
        );
        assert_eq!(state.frame, 1);
    }

    #[test]
    fn demon_eye_rotation_follows_velocity() {
        let spec = npc_frame_spec(id(2));
        assert_eq!(spec.anim_kind, NpcAnimKind::FlyingEye);
        let mut state = NpcAnimState::new(spec);

        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(3.0, 3.0),
            false,
            false,
            false,
            false,
        );
        assert!(approx(state.rotation_rad, 3.141_592_8 / 4.0));
        assert!(state.facing_right);

        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(-3.0, 3.0),
            false,
            false,
            false,
            false,
        );
        assert!(approx(state.rotation_rad, 3.0 * 3.141_592_8 / 4.0));
        assert!(!state.facing_right);

        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(0.0, -2.0),
            false,
            false,
            false,
            false,
        );
        assert!(approx(state.rotation_rad, -1.570_796_4));

        // Zero velocity yields zero rotation.
        step_npc_anim(&mut state, spec, Vec2::ZERO, false, false, false, false);
        assert!(approx(state.rotation_rad, 0.0));
    }

    #[test]
    fn eye_of_cthulhu_phase_frames_and_rotation() {
        let spec = npc_frame_spec(id(4));
        assert_eq!(spec.anim_kind, NpcAnimKind::BossTwoPhase);
        assert_eq!(spec.frame_count, 6);

        let mut state = NpcAnimState::new(spec);
        let mut saw_phase1_end = false;
        for _ in 0..80 {
            step_npc_anim(
                &mut state,
                spec,
                Vec2::new(2.0, -2.0),
                false,
                false,
                false,
                false,
            );
            assert!(state.frame <= 2);
            if state.frame == 2 {
                saw_phase1_end = true;
            }
        }
        assert!(saw_phase1_end);
        assert!(approx(state.rotation_rad, -3.141_592_8 / 4.0));

        let mut phase2_state = NpcAnimState::new(spec);
        let mut saw_phase2_end = false;
        for _ in 0..80 {
            step_npc_anim(
                &mut phase2_state,
                spec,
                Vec2::new(0.0, 0.0),
                false,
                true,
                false,
                false,
            );
            assert!(phase2_state.frame >= 3 && phase2_state.frame <= 5);
            if phase2_state.frame == 5 {
                saw_phase2_end = true;
            }
        }
        assert!(saw_phase2_end);
    }

    #[test]
    fn guide_town_idle_jump_walk_and_talk() {
        let spec = npc_frame_spec(id(22));
        assert_eq!(spec.anim_kind, NpcAnimKind::TownNpc);
        assert_eq!(spec.frame_count, 26);

        let mut state = NpcAnimState::new(spec);
        step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, false, false);
        assert_eq!(state.frame, 0);

        // Jump frame.
        step_npc_anim(
            &mut state,
            spec,
            Vec2::new(0.0, -4.0),
            false,
            false,
            false,
            false,
        );
        assert_eq!(state.frame, 1);

        // Walk cycle 2..=15.
        let mut walk_state = NpcAnimState::new(spec);
        let mut saw_walk_end = false;
        for _ in 0..120 {
            step_npc_anim(
                &mut walk_state,
                spec,
                Vec2::new(2.0, 0.0),
                true,
                false,
                false,
                false,
            );
            assert!(walk_state.frame >= 2 && walk_state.frame <= 15);
            if walk_state.frame == 15 {
                saw_walk_end = true;
            }
        }
        assert!(saw_walk_end);

        // Talk/attack cycle 16..=20.
        let mut talk_state = NpcAnimState::new(spec);
        let mut saw_talk_end = false;
        for _ in 0..80 {
            step_npc_anim(&mut talk_state, spec, Vec2::ZERO, true, false, false, true);
            assert!(talk_state.frame >= 16 && talk_state.frame <= 20);
            if talk_state.frame == 20 {
                saw_talk_end = true;
            }
        }
        assert!(saw_talk_end);

        // The 25-frame Demolitionist sheet stays in bounds when talking.
        let demo = npc_frame_spec(id(38));
        let mut demo_state = NpcAnimState::new(demo);
        for _ in 0..30 {
            step_npc_anim(&mut demo_state, demo, Vec2::ZERO, true, false, false, true);
            assert!(demo_state.frame >= 16 && demo_state.frame <= 20);
        }
    }

    #[test]
    fn bunny_hop_cycle() {
        let spec = npc_frame_spec(id(46));
        assert_eq!(spec.anim_kind, NpcAnimKind::CritterHop);
        assert_eq!(spec.frame_count, 7);

        let mut state = NpcAnimState::new(spec);
        step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, false, false);
        assert_eq!(state.frame, 0);

        let mut seen = [false; 7];
        for _ in 0..80 {
            step_npc_anim(
                &mut state,
                spec,
                Vec2::new(1.0, -3.0),
                false,
                false,
                false,
                false,
            );
            assert!(state.frame >= 1 && state.frame <= 6);
            seen[state.frame as usize] = true;
        }
        for flag in &seen[1..] {
            assert!(*flag);
        }
        assert!(!seen[0]);

        step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, false, false);
        assert_eq!(state.frame, 0);
    }

    #[test]
    fn mimic_dormant_and_active_frames() {
        let spec = npc_frame_spec(id(85));
        assert_eq!(spec.anim_kind, NpcAnimKind::Mimic);
        assert_eq!(spec.frame_count, 6);

        let mut state = NpcAnimState::new(spec);
        for _ in 0..30 {
            step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, true, false);
            assert_eq!(state.frame, 0);
        }

        let mut seen = [false; 6];
        for _ in 0..80 {
            step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, false, false);
            assert!(state.frame >= 1 && state.frame <= 5);
            seen[state.frame as usize] = true;
        }
        for flag in &seen[1..] {
            assert!(*flag);
        }
        assert!(!seen[0]);

        // Dormancy immediately returns to the chest frame.
        step_npc_anim(&mut state, spec, Vec2::ZERO, true, false, true, false);
        assert_eq!(state.frame, 0);
    }

    #[test]
    fn bat_wing_flap_cycles() {
        let spec = npc_frame_spec(id(49));
        assert_eq!(spec.anim_kind, NpcAnimKind::Bat);
        assert_eq!(spec.frame_count, 4);

        let mut state = NpcAnimState::new(spec);
        let mut seen = [false; 4];
        for _ in 0..40 {
            step_npc_anim(
                &mut state,
                spec,
                Vec2::new(-2.0, 0.0),
                false,
                false,
                false,
                false,
            );
            assert!(state.frame <= 3);
            seen[state.frame as usize] = true;
        }
        assert!(seen.iter().all(|flag| *flag));
        assert!(!state.facing_right);
    }

    #[test]
    fn critter_fly_cycles_and_fishron_rotation() {
        let bird = npc_frame_spec(id(74));
        assert_eq!(bird.anim_kind, NpcAnimKind::CritterFly);
        assert_eq!(bird.frame_count, 5);
        let mut bird_state = NpcAnimState::new(bird);
        let mut seen = [false; 5];
        for _ in 0..60 {
            step_npc_anim(
                &mut bird_state,
                bird,
                Vec2::new(1.0, 0.0),
                false,
                false,
                false,
                false,
            );
            assert!(bird_state.frame <= 4);
            seen[bird_state.frame as usize] = true;
        }
        assert!(seen.iter().all(|flag| *flag));

        // Duke Fishron uses the rotating flying-eye animation.
        let fishron = npc_frame_spec(id(370));
        assert_eq!(fishron.anim_kind, NpcAnimKind::FlyingEye);
        assert_eq!(fishron.frame_count, 8);
        let mut fishron_state = NpcAnimState::new(fishron);
        step_npc_anim(
            &mut fishron_state,
            fishron,
            Vec2::new(-4.0, -4.0),
            false,
            false,
            false,
            false,
        );
        assert!(approx(fishron_state.rotation_rad, -3.0 * 3.141_592_8 / 4.0));
        assert!(fishron_state.frame <= 7);
    }

    #[test]
    fn single_frame_bosses_and_default_fallback() {
        for raw in [35, 398] {
            let spec = npc_frame_spec(id(raw));
            assert_eq!(spec.anim_kind, NpcAnimKind::SingleFrame);
            assert_eq!(spec.frame_count, 1);
            let mut state = NpcAnimState::new(spec);
            for _ in 0..10 {
                step_npc_anim(
                    &mut state,
                    spec,
                    Vec2::new(3.0, -2.0),
                    false,
                    true,
                    false,
                    true,
                );
                assert_eq!(state.frame, 0);
                assert!(approx(state.rotation_rad, 0.0));
            }
        }

        let fallback = npc_frame_spec(id(600));
        assert_eq!(fallback.frame_count, 1);
        assert_eq!(fallback.anim_kind, NpcAnimKind::SingleFrame);
        let mut state = NpcAnimState::default();
        step_npc_anim(&mut state, fallback, Vec2::ZERO, true, false, false, false);
        assert_eq!(state.frame, 0);
        assert_eq!(state.rotation_rad, 0.0);
    }

    #[test]
    fn wall_of_flesh_and_plantera_specs() {
        let wof = npc_frame_spec(id(113));
        assert_eq!(wof.anim_kind, NpcAnimKind::BossTwoPhase);
        assert_eq!(wof.frame_count, 2);
        let mut state = NpcAnimState::new(wof);
        step_npc_anim(&mut state, wof, Vec2::ZERO, false, false, false, false);
        assert_eq!(state.frame, 0);
        step_npc_anim(&mut state, wof, Vec2::ZERO, false, true, false, false);
        assert_eq!(state.frame, 1);

        let plantera = npc_frame_spec(id(262));
        assert_eq!(plantera.anim_kind, NpcAnimKind::Fighter);
        assert_eq!(plantera.frame_count, 8);
        let mut plantera_state = NpcAnimState::new(plantera);
        for _ in 0..60 {
            step_npc_anim(
                &mut plantera_state,
                plantera,
                Vec2::new(2.0, 0.0),
                true,
                false,
                false,
                false,
            );
            assert!(plantera_state.frame <= 7);
        }
    }
}
