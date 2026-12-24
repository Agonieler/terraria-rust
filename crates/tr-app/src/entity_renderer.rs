//! Draw a world-space entity snapshot followed by the classic screen-space HUD.

use crate::font_renderer::VanillaFont;
use crate::texture_cache::TextureCache;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use std::io;
use tr_core::{Color, Rect, Vec2};
use tr_render::{
    Camera2D,
    software::{RgbaImage, Sprite},
};
use tr_sim::{
    bosses::{BossKind, BossPart, BossPhase, ExtraBossKind, ExtraBossPhase},
    mounts_pets::{LightPetKind, MountId, PetId, PetSlotState},
    npc_frames::{NpcAnimState, npc_frame_spec, step_npc_anim},
    particles::{CombatText, CombatTextKind, Dust, Gore},
    projectile::ProjAiStyle,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerVisual {
    /// Top left of the 20 × 42 physics body, in world pixels.
    pub position: Vec2,
    pub facing_right: bool,
    pub body_frame: u8,
    pub leg_frame: u8,
    /// One-based file number.
    pub hair_style: u16,
    pub skin_color: Color,
    pub hair_color: Color,
    pub eye_color: Color,
    pub shirt_color: Color,
    pub undershirt_color: Color,
    pub pants_color: Color,
    pub shoe_color: Color,
    pub held_item: Option<u16>,
    pub light: [f32; 3],
}

impl Default for PlayerVisual {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            facing_right: true,
            body_frame: 0,
            leg_frame: 0,
            hair_style: 1,
            skin_color: Color::rgb(255, 125, 90),
            hair_color: Color::rgb(215, 90, 55),
            eye_color: Color::rgb(105, 90, 75),
            shirt_color: Color::rgb(175, 165, 140),
            undershirt_color: Color::rgb(160, 180, 215),
            pants_color: Color::rgb(255, 230, 175),
            shoe_color: Color::rgb(160, 105, 60),
            held_item: None,
            light: [1.; 3],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NpcVisual {
    pub npc_id: u16,
    /// Top left and dimensions of the hitbox, in world pixels.
    pub position: Vec2,
    pub size: Vec2,
    pub facing_right: bool,
    pub frame: u8,
    pub frame_count: u8,
    pub tint: Color,
    pub hp_ratio: Option<f32>,
    pub light: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DroppedItemVisual {
    pub item_id: u16,
    /// Sprite center in world pixels.
    pub position: Vec2,
    pub light: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileVisual {
    pub projectile_id: u16,
    /// Sprite center in world pixels.
    pub position: Vec2,
    pub light: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VanillaHudState {
    pub life: i32,
    pub max_life: i32,
    pub mana: i32,
    pub max_mana: i32,
    /// Item ID and stack size per slot.
    pub hotbar: [Option<(u16, u16)>; 10],
    pub selected_slot: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityScene {
    pub players: Vec<PlayerVisual>,
    pub npcs: Vec<NpcVisual>,
    pub dropped_items: Vec<DroppedItemVisual>,
    pub projectiles: Vec<ProjectileVisual>,
    pub hud: Option<VanillaHudState>,
    pub live: LiveVisuals,
}

/// Session-only presentation state. Hand-built scenes can leave this at its
/// default. The local player is first, followed by any network players.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveVisuals {
    pub tick: u64,
    pub armor: [Option<u16>; 3],
    pub wings: Option<u16>,
    pub flying: bool,
    pub mount: Option<MountId>,
    pub hooks: Vec<Vec2>,
    pub pets: PetSlotState,
    pub item_pose: Option<(u8, f32)>,
    /// Parallel to the snapshot's active projectile and NPC lists.
    pub projectile_angles: Vec<f32>,
    pub npc_angles: Vec<f32>,
    pub dust: Vec<Dust>,
    pub gore: Vec<Gore>,
    pub combat_text: Vec<CombatText>,
}

// Inventory IDs and worn sheet numbers are separate namespaces. Entries
// are ordered helmet, breastplate, greaves, including the alternate heads.
fn armor_sheet(slot: usize, item: u16) -> Option<u16> {
    const SETS: &[([u16; 3], [u16; 3])] = &[
        ([89, 80, 76], [1; 3]),
        ([90, 81, 77], [2; 3]),
        ([91, 82, 78], [3; 3]),
        ([92, 83, 79], [4; 3]),
        ([102, 101, 100], [5; 3]),
        ([123, 124, 125], [6; 3]),
        ([151, 152, 153], [7; 3]),
        ([228, 229, 230], [8; 3]),
        ([231, 232, 233], [9; 3]),
        ([553, 551, 552], [41, 24, 23]),
        ([727, 728, 729], [52, 32, 31]),
        ([792, 793, 794], [57, 37, 35]),
        ([1001, 1004, 1005], [78, 51, 47]),
        ([1503, 1504, 1505], [101, 66, 55]),
        ([1546, 1549, 1550], [103, 67, 56]),
        ([2199, 2200, 2202], [157, 105, 98]),
        ([2757, 2758, 2759], [169, 175, 110]),
        ([2760, 2761, 2762], [170, 176, 111]),
        ([2763, 2764, 2765], [173, 177, 112]),
        ([3381, 3382, 3383], [189, 190, 130]),
    ];
    match (slot, item) {
        (0, 558) => Some(42),
        (0, 559) => Some(43),
        (0, 4873) => Some(254),
        (0, 1002) => Some(79),
        (0, 1003) => Some(80),
        (0, 2189) => Some(156),
        (0, 1547) => Some(104),
        (0, 1548) => Some(105),
        (1, 2201) => Some(106),
        _ => SETS
            .iter()
            .find(|(items, _)| items[slot] == item)
            .map(|(_, sheets)| sheets[slot]),
    }
}

fn wing_sheet(item: u16) -> Option<u16> {
    Some(match item {
        492 => 1,
        493 => 2,
        665 => 3,
        749 => 5,
        761 => 6,
        785 => 7,
        786 => 8,
        821..=823 => item - 812,
        948 => 12,
        1162 => 13,
        1165 => 14,
        1515 => 15,
        1583 => 16,
        1584 => 17,
        1797 => 20,
        1830 => 21,
        1866 => 22,
        1871 => 23,
        2280 => 24,
        2494 => 25,
        2609 => 26,
        2770 => 27,
        3468..=3471 => item - 3439,
        4978 => 46,
        _ => return None,
    })
}

fn boss_sheet(kind: BossKind, part: u16) -> u16 {
    use BossKind::*;
    match (kind, part) {
        (KingSlime, _) => 50,
        (EyeOfCthulhu, _) => 4,
        (EaterOfWorlds, 1..=3) => 12 + part,
        (BrainOfCthulhu, 0) => 266,
        (BrainOfCthulhu, _) => 267,
        (QueenBee, _) => 222,
        (Skeletron, 0) => 35,
        (Skeletron, _) => 36,
        (WallOfFlesh, 0) => 113,
        (WallOfFlesh, _) => 114,
        (TheTwins, 0) => 125,
        (TheTwins, _) => 126,
        (TheDestroyer, 1..=3) => 133 + part,
        (SkeletronPrime, 0) => 127,
        (SkeletronPrime, 1) => 130,
        (SkeletronPrime, 2) => 129,
        (SkeletronPrime, 3) => 128,
        (SkeletronPrime, 4) => 131,
        (Plantera, 0) => 262,
        (Plantera, _) => 263,
        (Golem, 0) => 245,
        (Golem, 1) => 246,
        (Golem, 2) => 247,
        (Golem, 3) => 248,
        (LunaticCultist, 0) => 439,
        (LunaticCultist, _) => 440,
        (CelestialPillars, _) => 517,
        (MoonLord, 0) => 398,
        (MoonLord, 1) => 396,
        (MoonLord, 2 | 3) => 397,
        // Released probes and true eyes already use catalog IDs.
        _ => part,
    }
}

fn boss_frames(id: u16) -> Option<u8> {
    Some(match id {
        13..=15 | 128 | 131 | 134 | 136 | 139 | 247 | 248 | 267 | 517 => 1,
        35 | 36 | 113 | 114 | 129 | 130 | 135 | 371 | 636 | 658 | 659 => 2,
        263 | 397 | 400 | 660 => 4,
        398 => 5,
        4 | 50 | 125..=127 | 246 => 6,
        245 => 7,
        262 | 266 | 370 => 8,
        396 => 9,
        222 => 12,
        439 | 440 => 16,
        657 => 32,
        668 => 25,
        _ => return None,
    })
}

fn boss_frame(id: u16, tick: u64, second: bool) -> u8 {
    let count = boss_frames(id).unwrap_or(1);
    let (start, len) = match id {
        4 | 125..=127 | 262 | 266 | 370 | 657 => (if second { count / 2 } else { 0 }, count / 2),
        668 => (0, 5),
        135 => (0, 1),
        _ => (0, count),
    };
    start + ((tick / 6) % u64::from(len)) as u8
}

fn projectile_light(id: u16) -> Option<[f32; 3]> {
    Some(match id {
        2 | 15 | 34 | 41 | 85 | 100 | 101 | 188 | 189 | 191 | 687 => [1., 0.52, 0.18],
        4 | 16 | 27 | 76 | 79 | 83 | 84 | 88 | 104 | 118 | 132 | 156 => [0.32, 0.58, 1.],
        9 | 12 | 92 | 94 | 503 => [1., 0.84, 0.42],
        14 | 20 | 82 | 96 | 1000 => [1., 0.16, 0.12],
        50 | 53 | 54 | 95 | 102 | 103 | 119 => [0.28, 1., 0.46],
        18 | 72 | 86 | 87 | 211 | 492 | 500 | 650 | 895 => [0.68, 0.42, 1.],
        _ => return None,
    })
}

pub(crate) fn torch_color(style: i16) -> [f32; 3] {
    match style {
        1 | 9 | 17 => [0.28, 0.48, 1.],
        2 | 19 => [1., 0.16, 0.12],
        3 | 7 | 15 | 21 => [0.18, 1., 0.32],
        4 | 13 | 18 | 23 => [0.67, 0.32, 1.],
        5 => [1., 1., 1.],
        6 | 12 | 16 => [1., 0.92, 0.24],
        8 | 20 => [0.38, 0.86, 1.],
        11 | 14 | 22 => [1., 0.35, 0.64],
        _ => [1., 0.85, 0.55],
    }
}

fn held_light(item: u16) -> Option<[f32; 3]> {
    let style = match item {
        8 => 0,
        427..=433 => item - 426,
        523 => 8,
        974 => 9,
        1245 => 10,
        1333 => 11,
        2274 => 12,
        3004 => 13,
        3045 => 14,
        3114 => 15,
        4383..=4388 => item - 4367,
        5293 => 22,
        5353 => 23,
        282 | 286 | 3002 => return Some([0.25, 1., 0.52]),
        _ => return None,
    };
    Some(torch_color(style as i16))
}

impl EntityScene {
    /// Snapshot the session without holding simulation borrows during drawing.
    pub fn from_session(session: &tr_sim::session::GameSession) -> Self {
        let player = &session.player;
        let inventory = &player.inventory;
        let light = |pos: Vec2| {
            session
                .light
                .sample(crate::game_driver::world_to_tile(pos))
                .channels()
        };
        let anim = session.player_anim;
        let live = LiveVisuals {
            tick: session.tick,
            armor: std::array::from_fn(|i| {
                inventory.vanity_armor[i]
                    .or(inventory.armor[i])
                    .and_then(|s| armor_sheet(i, s.item_id.get()))
            }),
            wings: inventory
                .vanity_accessories
                .iter()
                .chain(&inventory.accessories)
                .flatten()
                .find_map(|s| wing_sheet(s.item_id.get()))
                .or_else(|| {
                    session
                        .flight
                        .wing
                        .map(|w| if w.hover_mode { 22 } else { 1 })
                }),
            flying: session.flight.flying || session.flight.gliding || session.flight.hovering,
            mount: session.active_mount.as_ref().map(|m| m.id),
            hooks: session
                .grapple
                .iter()
                .flat_map(|g| g.arms.iter().map(|a| a.position))
                .collect(),
            pets: session.pets.clone(),
            item_pose: (anim.item_offset != Vec2::ZERO)
                .then_some((anim.body_frame, anim.item_rotation_rad)),
            dust: session
                .dust
                .dust()
                .iter()
                .filter(|d| d.active)
                .copied()
                .collect(),
            gore: session
                .gore
                .gore()
                .iter()
                .filter(|g| g.active)
                .copied()
                .collect(),
            combat_text: session
                .combat_text
                .texts()
                .iter()
                .filter(|t| t.active)
                .copied()
                .collect(),
            ..Default::default()
        };
        let mut scene = EntityScene {
            live,
            players: vec![PlayerVisual {
                position: player.body.position,
                facing_right: anim.facing_right,
                body_frame: anim.body_frame,
                leg_frame: anim.leg_frame,
                held_item: inventory.selected_item().map(|s| s.item_id.get()),
                light: light(crate::game_driver::player_center(session)),
                ..PlayerVisual::default()
            }],
            hud: Some(VanillaHudState {
                life: player.vitals.life,
                max_life: player.vitals.max_life,
                mana: player.vitals.mana,
                max_mana: player.vitals.max_mana,
                hotbar: std::array::from_fn(|i| {
                    inventory.slots[i].map(|s| (s.item_id.get(), s.stack))
                }),
                selected_slot: inventory.selected_hotbar,
            }),
            ..EntityScene::default()
        };
        for npc in session.npcs.slots.iter().filter(|n| n.active) {
            let id = npc.npc_id.get();
            let spec = npc_frame_spec(npc.npc_id);
            let mut state = NpcAnimState::new(spec);
            state.counter = (session.tick % 60000) as f32;
            let second = npc.life <= npc.max_life / 2;
            step_npc_anim(
                &mut state,
                spec,
                npc.velocity,
                npc.on_ground,
                second,
                npc.ai[0] == 0.,
                false,
            );
            let (frame_count, frame) = boss_frames(id)
                .map_or((spec.frame_count, state.frame), |count| {
                    (count, boss_frame(id, session.tick, second))
                });
            scene.live.npc_angles.push(state.rotation_rad);
            scene.npcs.push(NpcVisual {
                npc_id: id,
                position: npc.position,
                size: Vec2::new(npc.width, npc.height),
                facing_right: npc.direction > 0,
                frame,
                frame_count,
                tint: if id == 1 {
                    Color::rgba(0, 80, 255, 200)
                } else {
                    Color::WHITE
                },
                hp_ratio: Some(npc.life as f32 / npc.max_life.max(1) as f32),
                light: light(npc.center()),
            });
        }
        let mut add_part =
            |part: &BossPart, id: u16, second: bool, right: bool, angle: f32, tint: Color| {
                scene.live.npc_angles.push(angle);
                scene.npcs.push(NpcVisual {
                    npc_id: id,
                    position: part.position,
                    size: Vec2::new(part.width, part.height),
                    facing_right: right,
                    frame: boss_frame(id, session.tick, second),
                    frame_count: boss_frames(id).unwrap_or(1),
                    tint,
                    hp_ratio: None,
                    light: light(part.center()).map(|c| c.max(0.42)),
                });
            };
        if let Some(boss) = session
            .active_boss
            .as_ref()
            .filter(|b| !b.phase.is_terminal())
        {
            // Draw the tail first, with each segment facing its predecessor.
            for (i, part) in boss
                .parts
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, p)| p.is_alive())
            {
                let id = boss_sheet(boss.kind, part.part_id);
                let mut right = if part.velocity.x.abs() > 0.01 {
                    part.velocity.x > 0.
                } else {
                    boss.direction > 0
                };
                let mut angle = 0.;
                if matches!(id,13..=15|134..=136) {
                    let dir = if matches!(id, 13 | 134) || i == 0 {
                        part.velocity
                    } else {
                        boss.parts[i - 1].center() - part.center()
                    };
                    angle = dir.y.atan2(dir.x) + FRAC_PI_2;
                    right = false;
                } else if matches!(id, 36 | 397) {
                    right = part.part_id == 2 && id == 36 || part.part_id == 3;
                }
                let tint = if boss.kind == BossKind::CelestialPillars && part.part_id == 1 {
                    Color::rgba(140, 185, 255, 95)
                } else {
                    Color::WHITE
                };
                add_part(
                    part,
                    id,
                    boss.phase == BossPhase::Phase2,
                    right,
                    angle,
                    tint,
                );
            }
        }
        if let Some(boss) = session
            .active_extra_boss
            .as_ref()
            .filter(|b| !b.phase.is_terminal() && !b.invisible)
        {
            for part in boss.parts.iter().filter(|p| p.is_alive()) {
                let id = if part.part_id != 0 {
                    part.part_id
                } else {
                    match boss.kind {
                        ExtraBossKind::QueenSlime => 657,
                        ExtraBossKind::EmpressOfLight => 636,
                        ExtraBossKind::DukeFishron => 370,
                        ExtraBossKind::Deerclops => 668,
                    }
                };
                let right = if part.velocity.x.abs() > 0.01 {
                    part.velocity.x > 0.
                } else {
                    player.body.position.x > part.position.x
                };
                add_part(
                    part,
                    id,
                    boss.phase != ExtraBossPhase::Phase1,
                    right,
                    0.,
                    Color::WHITE,
                );
            }
        }
        for item in session.dropped_items.items.iter().filter(|s| s.active) {
            let position = item.position + Vec2::new(6., 6.);
            scene.dropped_items.push(DroppedItemVisual {
                item_id: item.stack.item_id.get(),
                position,
                light: light(position),
            });
        }
        for projectile in session.projectiles.slots.iter().filter(|p| p.active) {
            let position =
                projectile.position + Vec2::new(projectile.width, projectile.height) * 0.5;
            let v = projectile.velocity;
            let angle = if v == Vec2::ZERO
                || matches!(
                    projectile.ai_style,
                    ProjAiStyle::Thrown
                        | ProjAiStyle::Boomerang
                        | ProjAiStyle::Explosive
                        | ProjAiStyle::Minion
                ) {
                projectile.rotation
            } else {
                v.y.atan2(v.x)
                    + if matches!(
                        projectile.ai_style,
                        ProjAiStyle::SwordBeam | ProjAiStyle::Spear
                    ) {
                        FRAC_PI_4
                    } else {
                        FRAC_PI_2
                    }
            };
            scene.live.projectile_angles.push(angle);
            scene.projectiles.push(ProjectileVisual {
                projectile_id: projectile.proj_id.get(),
                position,
                light: light(position),
            });
        }
        scene
    }

    pub(crate) fn emit_lights(&self, mut emit: impl FnMut(Vec2, [f32; 3])) {
        for player in &self.players {
            if let Some(rgb) = player.held_item.and_then(held_light) {
                emit(
                    player.position + Vec2::new(if player.facing_right { 20. } else { 0. }, 12.),
                    rgb,
                );
            }
        }
        for p in &self.projectiles {
            if let Some(rgb) = projectile_light(p.projectile_id) {
                emit(p.position, rgb);
            }
        }
        let pets = &self.live.pets;
        if let Some(pet) = pets.light_pet {
            let color = pets
                .light_emission
                .map_or_else(|| pet.spec().color_at(pets.ticks), |e| e.color);
            emit(pets.light_pet_position, color.channels());
        }
        for d in &self.live.dust {
            if d.active && !d.no_light && d.is_emissive() && d.alpha != 0 {
                let intensity = d.scale * f32::from(d.alpha) / 255.;
                emit(
                    d.position,
                    d.emissive_rgb.map(|c| (c * intensity).clamp(0., 1.)),
                );
            }
        }
    }
}

// Use the same clipped, straight-alpha pixel sampler as terrain. Mirroring
// operates within the selected cell, including when only part is on screen.
fn blit(
    image: &mut RgbaImage,
    tex: &RgbaImage,
    src: Rect,
    dst: Rect,
    flip_x: bool,
    tint: Color,
    light: [f32; 3],
) {
    image.blit_sprite_tinted(
        tex,
        src,
        dst,
        Sprite {
            flip_x,
            tint,
            light: [light; 4],
            ..Sprite::default()
        },
    );
}

// Round the two world edges independently, as render_world does for tiles.
fn project(camera: &Camera2D, origin: Vec2, src: Rect) -> Rect {
    let start = camera.world_to_screen(origin);
    let end = camera.world_to_screen(origin + Vec2::new(src.width as f32, src.height as f32));
    Rect::new(
        start.x.round() as i32,
        start.y.round() as i32,
        (end.x.round() - start.x.round()) as u32,
        (end.y.round() - start.y.round()) as u32,
    )
}

// Player sheets use a 40 × 56 stride. The final two transparent rows are
// omitted from the head sheets. Row 53 is the last pixel of the shoe outline.
fn cell(col: u8, row: u8) -> Rect {
    Rect::new(i32::from(col) * 40, i32::from(row) * 56, 40, 54)
}

// The 9 × 4 composite sheets have separate near and far arm cells. The
// first row contains the standing pose and four stages of a tool swing.
fn arm_cells(body: u8) -> (Rect, Rect) {
    let (near, far) = match body {
        0..=4 => ((2 + body, 0), (2, 2)),
        5 => ((2, 1), (2, 3)),
        6..=7 | 18..=19 => ((4, 1), (4, 3)),
        8 | 17 => ((3, 1), (3, 3)),
        9 | 16 => ((5, 1), (5, 3)),
        _ => ((6, 1), (6, 3)),
    };
    (cell(near.0, near.1), cell(far.0, far.1))
}

/// Both backends use the same ordering, frame selection and world pivots.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum EntityTexture {
    Part(u8),
    Hair(u16),
    Head(u16),
    Body(u16),
    Legs(u16),
    Wings(u16),
    Named(&'static str),
    Item(u16),
    Projectile(u16),
    Npc(u16),
    Dust,
    Gore(u16),
}

impl EntityTexture {
    pub(crate) fn load(self, cache: &mut TextureCache) -> io::Result<&RgbaImage> {
        match self {
            Self::Part(n) => cache.player_part(0, n),
            Self::Hair(n) => cache.player_hair(n),
            Self::Head(n) => cache.armor_head(n),
            Self::Body(n) => cache.armor_body(n),
            Self::Legs(n) => cache.armor_legs(n),
            Self::Wings(n) => cache.wings(n),
            Self::Named(name) => cache.ui(name),
            Self::Item(n) => cache.item(n),
            Self::Projectile(n) => cache.projectile(n),
            Self::Npc(n) => cache.npc(n),
            Self::Dust => cache.dust(),
            Self::Gore(n) => cache.gore(n),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Pose {
    pub src: Rect,
    pub center: Vec2,
    pub scale: f32,
    pub angle: f32,
    pub flip: bool,
    pub tint: Color,
    pub light: [f32; 3],
}

impl Pose {
    fn new(src: Rect, center: Vec2) -> Self {
        Self {
            src,
            center,
            scale: 1.,
            angle: 0.,
            flip: false,
            tint: Color::WHITE,
            light: [1.; 3],
        }
    }
    pub(crate) fn dest(self, cam: &Camera2D) -> Rect {
        let half = Vec2::new(self.src.width as f32, self.src.height as f32) * (0.5 * self.scale);
        let a = cam.world_to_screen(self.center - half);
        let b = cam.world_to_screen(self.center + half);
        Rect::new(
            a.x.round() as i32,
            a.y.round() as i32,
            (b.x.round() - a.x.round()) as u32,
            (b.y.round() - a.y.round()) as u32,
        )
    }
}

pub(crate) trait EntityCanvas {
    fn paint(
        &mut self,
        texture: EntityTexture,
        layout: impl FnOnce(Rect) -> Pose,
    ) -> io::Result<()>;
    fn ordinary_npc(&mut self, npc: &NpcVisual) -> io::Result<()>;
    fn combat(&mut self, text: &CombatText) -> io::Result<()>;
    fn begin_projectiles(&mut self) {}
}

fn frame(bounds: Rect, index: u8, count: u8, columns: u8) -> Rect {
    let rows = count.max(1).div_ceil(columns);
    let width = bounds.width / u32::from(columns);
    let height = bounds.height / u32::from(rows);
    let index = index % count.max(1);
    Rect::new(
        i32::from(index / rows) * width as i32,
        i32::from(index % rows) * height as i32,
        width,
        height,
    )
}

fn mount_sheet(mount: MountId) -> (&'static str, u8) {
    use MountId::*;
    match mount {
        Slime => ("Mount_Slime", 4),
        Bunny => ("Mount_Bunny", 7),
        Unicorn => ("Mount_Unicorn", 16),
        Basilisk => ("Mount_Basilisk", 8),
        Bee => ("Mount_Bee", 12),
        Ufo => ("Mount_UFO", 8),
        ShrimpyTruffle => ("Mount_CuteFishron1", 23),
        Turtle => ("Mount_Turtle", 12),
        WoodenMinecart => ("Mount_MinecartWood", 3),
        MechanicalCart => ("Mount_MinecartMech", 3),
        IronMinecart => ("Mount_Minecart", 3),
        GolfCart => ("Extra_170", 6),
        PogoStick => ("Extra_164", 4),
        Flamingo => ("Extra_169", 16),
        WitchsBroom => ("Extra_171", 7),
        PirateShip => ("Extra_172", 8),
        LavaShark => ("Extra_166", 10),
        MeowmereMinecart => ("Mount_Minecart", 3),
    }
}

fn draw_player<C: EntityCanvas>(
    canvas: &mut C,
    p: &PlayerVisual,
    live: &LiveVisuals,
) -> io::Result<()> {
    use EntityTexture::*;
    let body = live.item_pose.map_or(p.body_frame, |pose| pose.0) % 20;
    let legs = cell(0, p.leg_frame % 20);
    let head = cell(0, body);
    let (near, far) = arm_cells(body);
    let torso = cell(u8::from(body == 5), 0);
    let center = p.position + Vec2::new(10., 15.);
    let upper = center - Vec2::new(0., if matches!(body,7..=9|14..=16) { 2. } else { 0. });
    let flip = !p.facing_right;
    let light = p.light;
    let pose = |src, center| Pose {
        flip,
        light,
        ..Pose::new(src, center)
    };
    if let Some(mount) = live.mount {
        let (name, frames) = mount_sheet(mount);
        let mut layer = |name| {
            canvas.paint(Named(name), |bounds| {
                let src = frame(
                    bounds,
                    ((live.tick / 6) % u64::from(frames)) as u8,
                    frames,
                    1,
                );
                pose(src, center + Vec2::new(0., 23.))
            })
        };
        layer(name)?;
        match mount {
            MountId::Bee => layer("Mount_BeeWings")?,
            MountId::ShrimpyTruffle => layer("Mount_CuteFishron2")?,
            MountId::Ufo => layer("Mount_UFOGlow")?,
            _ => {}
        }
    }
    if let Some(id) = live.wings {
        let count = match id {
            22 | 44 => 7,
            34 | 45 => 6,
            _ => 4,
        };
        let index = if live.flying {
            ((live.tick / 5) % u64::from(count)) as u8
        } else {
            0
        };
        canvas.paint(Wings(id), |b| {
            pose(
                frame(b, index, count, 1),
                upper + Vec2::new(if flip { 6. } else { -6. }, 2.),
            )
        })?;
    }
    let [helmet, chest, greaves] = live.armor;
    let part = |c: &mut C, tex, src, at, tint| {
        c.paint(tex, |_| Pose {
            tint,
            ..pose(src, at)
        })
    };
    let arm = |c: &mut C, src| -> io::Result<()> {
        for (id, color) in [
            (7, p.shirt_color),
            (4, p.undershirt_color),
            (5, p.skin_color),
        ] {
            part(c, Part(id), src, upper, color)?;
        }
        if let Some(id) = chest {
            part(c, Body(id), src, upper, Color::WHITE)?;
        }
        Ok(())
    };
    arm(canvas, far)?;
    for (id, tint) in [(10, p.skin_color), (11, p.pants_color), (12, p.shoe_color)] {
        part(canvas, Part(id), legs, center, tint)?;
    }
    if let Some(id) = greaves {
        part(canvas, Legs(id), legs, center, Color::WHITE)?;
    }
    part(canvas, Part(3), torso, upper, p.skin_color)?;
    part(canvas, Part(6), torso, upper, p.shirt_color)?;
    if let Some(id) = chest {
        part(canvas, Body(id), torso, upper, Color::WHITE)?;
    }
    for (id, tint) in [(0, p.skin_color), (1, Color::WHITE), (2, p.eye_color)] {
        part(canvas, Part(id), head, center, tint)?;
    }
    if let Some(id) = helmet {
        part(canvas, Head(id), head, center, Color::WHITE)?;
    } else {
        part(
            canvas,
            Hair(p.hair_style),
            cell(0, body.saturating_sub(6)),
            center,
            p.hair_color,
        )?;
    }
    if let Some(id) = p.held_item {
        canvas.paint(Item(id), |src| {
            let (x, y) = match (near.x / 40, near.y / 56) {
                (3, 0) | (2, 1) => (11., 20.),
                (4, 0) => (25., 21.),
                (5, 0) => (28., 35.),
                (6, 0) => (25., 40.),
                (3, 1) => (16., 35.),
                (4, 1) => (14., 35.),
                (5, 1) => (18., 35.),
                (6, 1) => (20., 35.),
                _ => (13., 40.),
            };
            let sign = if flip { -1. } else { 1. };
            let palm = upper + Vec2::new(sign * (x - 20.), y - 27.);
            let grip = Vec2::new(
                sign * (src.width as f32 * 0.5 - 5.).max(0.),
                -(src.height as f32 * 0.5 - 5.).max(0.),
            );
            // Rotate around the grip, including the center-to-palm offset.
            let angle = live.item_pose.map_or(0., |(_, a)| {
                a + if flip { 3. * FRAC_PI_4 } else { FRAC_PI_4 }
            });
            let (sin, cos) = angle.sin_cos();
            let at = palm + Vec2::new(grip.x * cos - grip.y * sin, grip.x * sin + grip.y * cos);
            Pose {
                angle,
                light: if held_light(id).is_some() {
                    [1.; 3]
                } else {
                    light
                },
                ..pose(src, at)
            }
        })?;
    }
    arm(canvas, near)
}

fn companions(
    canvas: &mut impl EntityCanvas,
    live: &LiveVisuals,
    p: &PlayerVisual,
) -> io::Result<()> {
    let pets = &live.pets;
    let mut pet = |id, frames, pos, vel: Vec2, light| {
        canvas.paint(EntityTexture::Projectile(id), |b| {
            let src = frame(b, ((live.tick / 6) % u64::from(frames)) as u8, frames, 1);
            Pose {
                light,
                flip: vel.x < 0.,
                ..Pose::new(src, pos)
            }
        })
    };
    if let Some(id) = pets.pet {
        let (sheet, frames) = match id {
            PetId::Dog => (111, 8),
            PetId::Bunny => (112, 6),
            PetId::Penguin => (209, 12),
            PetId::Cat => (236, 13),
            PetId::Slime => (198, 4),
        };
        pet(sheet, frames, pets.pet_position, pets.pet_velocity, p.light)?;
    }
    if let Some(id) = pets.light_pet {
        let (sheet, frames) = match id {
            LightPetKind::ShadowOrb => (18, 1),
            LightPetKind::CrimsonHeart => (500, 4),
            LightPetKind::MagicLantern => (492, 8),
            LightPetKind::FairyBell => (72, 4),
            LightPetKind::WispInABottle => (211, 10),
            LightPetKind::SuspiciousLookingTentacle => (650, 4),
            LightPetKind::JewelOfLight => (895, 6),
        };
        pet(
            sheet,
            frames,
            pets.light_pet_position,
            pets.light_pet_velocity,
            [1.; 3],
        )?;
    }
    let origin = p.position + Vec2::new(10., 21.);
    for &end in &live.hooks {
        let d = end - origin;
        let n = (d.x.hypot(d.y) / 10.).ceil().min(512.) as usize;
        let angle = d.y.atan2(d.x) + FRAC_PI_2;
        for i in 0..n {
            let pos = origin + d * ((i as f32 + 0.5) / n as f32);
            canvas.paint(EntityTexture::Named("Chain"), |src| Pose {
                angle,
                light: p.light,
                ..Pose::new(src, pos)
            })?;
        }
        canvas.paint(EntityTexture::Projectile(13), |src| Pose {
            angle,
            light: p.light,
            ..Pose::new(src, end)
        })?;
    }
    Ok(())
}

pub(crate) fn text_style(t: &CombatText) -> (VanillaFont, Color, Color) {
    let font = if t.kind == CombatTextKind::CritEnemy {
        VanillaFont::CombatCrit
    } else {
        VanillaFont::CombatText
    };
    (
        font,
        Color {
            a: t.alpha,
            ..t.color
        },
        Color::rgba(0, 0, 0, t.alpha),
    )
}

pub(crate) fn draw_entities(canvas: &mut impl EntityCanvas, scene: &EntityScene) -> io::Result<()> {
    use EntityTexture::*;
    let live = &scene.live;
    for item in &scene.dropped_items {
        let phase =
            (live.tick % 3600) as f32 * std::f32::consts::TAU / 90. + item.position.x * 0.03;
        let pos = item.position + Vec2::new(0., phase.sin() * 2.5);
        let tex = Item(item.item_id);
        for offset in [
            Vec2::new(-1., 0.),
            Vec2::new(1., 0.),
            Vec2::new(0., -1.),
            Vec2::new(0., 1.),
        ] {
            canvas.paint(tex, |src| Pose {
                tint: Color::rgba(255, 231, 160, (38. + phase.cos() * 12.) as u8),
                ..Pose::new(src, pos + offset)
            })?;
        }
        canvas.paint(tex, |src| Pose {
            light: item.light.map(|c| c.max(0.35)),
            ..Pose::new(src, pos)
        })?;
    }
    for (i, npc) in scene.npcs.iter().enumerate() {
        let angle = live.npc_angles.get(i).copied().unwrap_or_default();
        if boss_frames(npc.npc_id).is_none() && angle == 0. {
            canvas.ordinary_npc(npc)?;
            continue;
        }
        let center = npc.position + npc.size * 0.5;
        if npc.npc_id == 113 {
            for y in -1..=1 {
                canvas.paint(Named("WallOfFlesh"), |src| Pose {
                    light: npc.light,
                    flip: npc.facing_right,
                    ..Pose::new(src, center + Vec2::new(0., y as f32 * src.height as f32))
                })?;
            }
        }
        if npc.npc_id == 398 {
            canvas.paint(Named("Extra_13"), |src| Pose {
                light: npc.light,
                ..Pose::new(src, center)
            })?;
        }
        canvas.paint(Npc(npc.npc_id), |b| {
            let cols = match npc.npc_id {
                396 => 3,
                657 => 2,
                668 => 5,
                _ => 1,
            };
            let src = frame(b, npc.frame, npc.frame_count, cols);
            Pose {
                angle,
                flip: npc.facing_right != matches!(npc.npc_id, 50 | 657),
                light: npc.light,
                tint: npc.tint,
                ..Pose::new(src, center)
            }
        })?;
    }
    let remote = LiveVisuals::default();
    for (i, p) in scene.players.iter().enumerate() {
        if i == 0 {
            companions(canvas, live, p)?;
        }
        draw_player(canvas, p, if i == 0 { live } else { &remote })?;
    }
    canvas.begin_projectiles();
    for (i, p) in scene.projectiles.iter().enumerate() {
        let angle = live.projectile_angles.get(i).copied().unwrap_or_default();
        let light = if projectile_light(p.projectile_id).is_some() {
            [1.; 3]
        } else {
            p.light
        };
        canvas.paint(Projectile(p.projectile_id), |src| Pose {
            angle,
            light,
            ..Pose::new(src, p.position)
        })?;
    }
    for g in live
        .gore
        .iter()
        .filter(|g| g.active && g.alpha > 0 && g.scale > 0.)
    {
        canvas.paint(Gore(g.gore_id), |src| Pose {
            angle: g.rotation,
            scale: g.scale,
            tint: Color {
                a: g.alpha,
                ..Color::WHITE
            },
            ..Pose::new(src, g.position)
        })?;
    }
    for d in live
        .dust
        .iter()
        .filter(|d| d.active && d.alpha > 0 && d.scale > 0.)
    {
        canvas.paint(Dust, |b| {
            let id = i32::from(d.dust_id.get());
            let variant = (d.position.x as i32).rem_euclid(3);
            let cell = Rect::new(id % 100 * 10, (id / 100 * 3 + variant) * 10, 8, 8);
            let src = cell.intersection(b).unwrap_or(b);
            Pose {
                angle: d.rotation,
                scale: d.scale,
                tint: Color {
                    a: d.alpha,
                    ..d.color
                },
                ..Pose::new(src, d.position)
            }
        })?;
    }
    for text in live
        .combat_text
        .iter()
        .filter(|t| t.active && t.alpha > 0 && t.scale > 0.)
    {
        canvas.combat(text)?;
    }
    Ok(())
}

struct Software<'a> {
    image: &'a mut RgbaImage,
    cache: &'a mut TextureCache,
    camera: Camera2D,
}

impl EntityCanvas for Software<'_> {
    fn ordinary_npc(&mut self, npc: &NpcVisual) -> io::Result<()> {
        draw_npc(self.image, &self.camera, self.cache, npc)
    }
    fn combat(&mut self, t: &CombatText) -> io::Result<()> {
        let (font, color, outline) = text_style(t);
        let pos = self.camera.world_to_screen(t.position);
        self.cache.font_cache().draw_text_centered_outlined(
            self.image,
            font,
            &t.value.to_string(),
            pos.x,
            pos.y,
            t.scale,
            color,
            outline,
        );
        Ok(())
    }
    fn paint(&mut self, asset: EntityTexture, layout: impl FnOnce(Rect) -> Pose) -> io::Result<()> {
        let tex = match asset.load(self.cache) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if asset == EntityTexture::Dust {
                    let pose = layout(Rect::new(0, 0, 4, 4));
                    self.image.fill_rect(pose.dest(&self.camera), pose.tint);
                }
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let pose = layout(tex.bounds());
        let dest = pose.dest(&self.camera);
        if pose.angle == 0. {
            blit(
                self.image, tex, pose.src, dest, pose.flip, pose.tint, pose.light,
            );
        } else {
            rotated_sprite(self.image, tex, dest, pose);
        }
        Ok(())
    }
}

// Inverse-map pixel centers inside the clipped rotated bounding box. Sampling
// the selected cell directly keeps adjacent animation frames out of the image.
fn rotated_sprite(image: &mut RgbaImage, tex: &RgbaImage, dest: Rect, p: Pose) {
    if dest.is_empty() || p.src.is_empty() || !p.angle.is_finite() {
        return;
    }
    let (s, c) = p.angle.sin_cos();
    let w = dest.width as f32;
    let h = dest.height as f32;
    let cx = dest.x as f32 + w * 0.5;
    let cy = dest.y as f32 + h * 0.5;
    let rx = (w * c.abs() + h * s.abs()) * 0.5;
    let ry = (w * s.abs() + h * c.abs()) * 0.5;
    let tint = p.tint.to_rgba8();
    for y in (cy - ry).floor().max(0.) as i32..(cy + ry).ceil().min(image.height as f32) as i32 {
        for x in (cx - rx).floor().max(0.) as i32..(cx + rx).ceil().min(image.width as f32) as i32 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let u = (dx * c + dy * s) / w + 0.5;
            let v = (dy * c - dx * s) / h + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let col = (u * p.src.width as f32) as i32;
            let tx = p.src.x
                + if p.flip {
                    p.src.width as i32 - 1 - col
                } else {
                    col
                };
            let ty = p.src.y + (v * p.src.height as f32) as i32;
            if tx < 0 || ty < 0 || tx as u32 >= tex.width || ty as u32 >= tex.height {
                continue;
            }
            let i = (ty as usize * tex.width as usize + tx as usize) * 4;
            let color = std::array::from_fn::<_, 4, _>(|ch| {
                let light = if ch == 3 { 1. } else { p.light[ch] };
                (f32::from(tex.pixels[i + ch]) * f32::from(tint[ch]) * light / 255.).round() as u8
            });
            image.blend_pixel(x, y, Color::from(color));
        }
    }
}

fn draw_npc(
    image: &mut RgbaImage,
    camera: &Camera2D,
    cache: &mut TextureCache,
    npc: &NpcVisual,
) -> io::Result<()> {
    let tex = cache.npc(npc.npc_id)?;
    let h = tex
        .height
        .checked_div(u32::from(npc.frame_count))
        .filter(|&h| h > 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid NPC frame count"))?;
    let y = u32::from(npc.frame % npc.frame_count) * h;
    // Ignore the transparent frame separator below the feet. Do not
    // trim the sides, which would shift the pivot during a walk cycle.
    let stride = tex.width as usize * 4;
    let rows = &tex.pixels[y as usize * stride..(y + h) as usize * stride];
    let Some(last) = rows
        .chunks_exact(stride)
        .rposition(|row| row.chunks_exact(4).any(|p| p[3] != 0))
    else {
        return Ok(());
    };
    let src = Rect::new(0, y as i32, tex.width, last as u32 + 1);
    let feet = npc.position + Vec2::new(npc.size.x * 0.5, npc.size.y);
    let origin = feet - Vec2::new(src.width as f32 * 0.5, src.height as f32);
    // Guide, Bunny, Zombie and Demon Eye face left. The blue slime's
    // highlight is on the right in the unflipped sheet.
    let flip = npc.facing_right != (npc.npc_id == 1);
    blit(
        image,
        tex,
        src,
        project(camera, origin, src),
        flip,
        npc.tint,
        npc.light,
    );

    if let Some(hp) = npc.hp_ratio.filter(|&hp| (0.0..1.0).contains(&hp)) {
        let bar = cache.ui("HealthBar2")?;
        let pos = feet + Vec2::new(-(bar.width as f32) * 0.5, 2.);
        blit(
            image,
            bar,
            bar.bounds(),
            project(camera, pos, bar.bounds()),
            false,
            Color::WHITE,
            [1.; 3],
        );
        let fill = cache.ui("HealthBar1")?;
        let width = (fill.width as f32 * hp).round() as u32;
        let src = Rect::new(0, 0, width, fill.height);
        let color = Color::rgb(((1. - hp) * 510.) as u8, (hp * 510.) as u8, 0);
        blit(
            image,
            fill,
            src,
            project(camera, pos, src),
            false,
            color,
            [1.; 3],
        );
    }
    Ok(())
}

fn centered_rect(center: Vec2, tex: &RgbaImage, scale: f32) -> Rect {
    let width = (tex.width as f32 * scale).round() as u32;
    let height = (tex.height as f32 * scale).round() as u32;
    Rect::new(
        (center.x - width as f32 * 0.5).round() as i32,
        (center.y - height as f32 * 0.5).round() as i32,
        width,
        height,
    )
}

fn number(
    image: &mut RgbaImage,
    cache: &mut TextureCache,
    value: u16,
    mut pos: Vec2,
    scale: f32,
) -> io::Result<()> {
    let digits = cache.stack_digits()?;
    for ch in value.to_string().chars() {
        let Some(tex) = digits.get(&ch) else { continue };
        let dst = centered_rect(
            pos + Vec2::new(tex.width as f32 * scale * 0.5, 0.),
            tex,
            scale,
        );
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)] {
            let color = if dx == 0 && dy == 0 {
                Color::WHITE
            } else {
                Color::BLACK
            };
            let dst = Rect::new(dst.x + dx, dst.y + dy, dst.width, dst.height);
            blit(image, tex, tex.bounds(), dst, false, color, [1.; 3]);
        }
        pos.x += (tex.width + 1) as f32 * scale;
    }
    Ok(())
}

fn draw_hud(
    image: &mut RgbaImage,
    cache: &mut TextureCache,
    hud: &VanillaHudState,
) -> io::Result<()> {
    // Keep room for a full row of ten hearts on narrow viewports. UI
    // scale is independent of the camera zoom.
    let scale = (image.width as f32 / 800.).min(1.);
    let mut x = 20. * scale;
    for (i, &slot) in hud.hotbar.iter().enumerate() {
        let selected = i == hud.selected_slot;
        let (name, size, alpha) = if selected {
            ("Inventory_Back14", scale, 255)
        } else {
            ("Inventory_Back", 0.75 * scale, 200)
        };
        let bg = cache.ui(name)?;
        let center = Vec2::new(x + bg.width as f32 * size * 0.5, 46. * scale);
        let dst = centered_rect(center, bg, size);
        blit(
            image,
            bg,
            bg.bounds(),
            dst,
            false,
            Color::rgba(255, 255, 255, alpha),
            [1.; 3],
        );
        x += (bg.width as f32 + 4.) * size;
        let label_x = dst.x as f32 + 4. * size;
        if let Some((id, count)) = slot.filter(|&(_, count)| count != 0) {
            let item = cache.item(id)?;
            let fit = (32. / item.width.max(item.height) as f32).min(1.);
            let icon = centered_rect(center, item, fit * size);
            blit(
                image,
                item,
                item.bounds(),
                icon,
                false,
                Color::WHITE,
                [1.; 3],
            );
            if count > 1 {
                number(
                    image,
                    cache,
                    count,
                    Vec2::new(label_x, dst.bottom() as f32 - 9. * size),
                    size,
                )?;
            }
        }
        number(
            image,
            cache,
            (i as u16 + 1) % 10,
            Vec2::new(label_x, dst.y as f32 + 10. * size),
            size,
        )?;
    }

    let right = image.width as f32;
    for (is_mana, current, maximum) in [
        (false, hud.life, hud.max_life),
        (true, hud.mana, hud.max_mana),
    ] {
        let count = (maximum.max(0) as u32).div_ceil(20);
        for i in 0..count {
            let (name, offset) = if is_mana {
                ("Mana", Vec2::new(-38., 42. + i as f32 * 28.))
            } else {
                let name = if i >= 20 { "Heart2" } else { "Heart" };
                (
                    name,
                    Vec2::new(-305. + (i % 10) as f32 * 26., 39. + (i / 10) as f32 * 26.),
                )
            };
            let center = Vec2::new(right, 0.) + offset * scale;
            if center.y - 14. * scale >= image.height as f32 {
                break;
            }
            let fraction = ((current.max(0) as u32).saturating_sub(i * 20).min(20)) as f32 / 20.;
            let icon = cache.ui(name)?;
            let dst = centered_rect(center, icon, scale * (0.75 + 0.25 * fraction));
            let tint = Color::rgba(255, 255, 255, (64. + 191. * fraction).round() as u8);
            blit(image, icon, icon.bounds(), dst, false, tint, [1.; 3]);
        }
    }
    Ok(())
}

/// Composite over the viewport-local image returned by `render_world`.
/// Entities use world pixels and the HUD is anchored to the image edges.
pub fn render_entity_scene(
    image: &mut RgbaImage,
    camera: &Camera2D,
    cache: &mut TextureCache,
    scene: &EntityScene,
) -> io::Result<()> {
    let camera = Camera2D::new(camera.position, camera.zoom, image.bounds());
    draw_entities(
        &mut Software {
            image,
            cache,
            camera,
        },
        scene,
    )?;
    if let Some(hud) = &scene.hud {
        draw_hud(image, cache, hud)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::{IVec2, ItemId};
    use tr_sim::{
        bosses::BossEncounter, inventory::ItemStack, session::GameSession, tiles::WorldTiles,
    };

    fn session() -> GameSession {
        GameSession::from_tiles(WorldTiles::new(64, 64), IVec2::new(20, 20), 12, 32, 60)
    }

    #[test]
    fn every_encounter_maps_each_live_part_and_skips_dead_parts() {
        let mut session = session();
        for kind in BossKind::ALL {
            let mut boss = BossEncounter::spawn(kind, Vec2::new(128., 128.), 1.);
            let count = boss.parts.iter().filter(|p| p.is_alive()).count();
            session.active_boss = Some(boss.clone());
            let scene = EntityScene::from_session(&session);
            assert_eq!(scene.npcs.len(), count, "{kind:?}");
            for npc in &scene.npcs {
                assert!(npc.frame < npc.frame_count);
                assert!(boss_frames(npc.npc_id).is_some());
            }
            let ids: Vec<_> = scene.npcs.iter().map(|n| n.npc_id).collect();
            match kind {
                BossKind::EaterOfWorlds => {
                    assert!(ids.starts_with(&[15, 14]) && ids.ends_with(&[13]))
                }
                BossKind::TheDestroyer => {
                    assert!(ids.starts_with(&[136, 135]) && ids.ends_with(&[134]))
                }
                BossKind::MoonLord => assert_eq!(ids, [397, 397, 396, 398]),
                BossKind::Skeletron => assert_eq!(ids, [36, 36, 35]),
                BossKind::WallOfFlesh => assert_eq!(ids, [114, 114, 113]),
                _ => {}
            }
            boss.parts[0].active = false;
            session.active_boss = Some(boss);
            assert_eq!(EntityScene::from_session(&session).npcs.len(), count - 1);
        }
    }

    #[derive(Default)]
    struct Recorder(Vec<(EntityTexture, Pose)>);
    impl EntityCanvas for Recorder {
        fn paint(&mut self, t: EntityTexture, layout: impl FnOnce(Rect) -> Pose) -> io::Result<()> {
            self.0.push((t, layout(Rect::new(0, 0, 40, 224))));
            Ok(())
        }
        fn ordinary_npc(&mut self, _: &NpcVisual) -> io::Result<()> {
            unreachable!()
        }
        fn combat(&mut self, _: &CombatText) -> io::Result<()> {
            unreachable!()
        }
    }

    #[test]
    fn vanity_armor_wings_and_swing_are_layered_around_body() {
        let mut session = session();
        let stack = |i| Some(ItemStack::new(ItemId::new(i).unwrap(), 1, 1));
        let inv = &mut session.player.inventory;
        inv.armor = [727, 728, 729].map(stack);
        inv.vanity_armor[0] = stack(90);
        inv.accessories[0] = stack(493);
        inv.slots[0] = stack(1);
        session.player_anim.body_frame = 2;
        session.player_anim.item_offset = Vec2::new(12., 0.);
        let mut scene = EntityScene::from_session(&session);
        scene.players[0].body_frame = 0;
        let mut rec = Recorder::default();
        draw_entities(&mut rec, &scene).unwrap();
        use EntityTexture::*;
        let layers: Vec<_> = rec
            .0
            .iter()
            .filter_map(|(t, _)| (!matches!(t, Part(_))).then_some(*t))
            .collect();
        assert_eq!(
            layers,
            [
                Wings(2),
                Body(32),
                Legs(31),
                Body(32),
                Head(2),
                Item(1),
                Body(32)
            ]
        );
        assert_eq!(rec.0.last().unwrap().1.src, cell(4, 0));
        assert_eq!(
            rec.0.iter().find(|(t, _)| *t == Item(1)).unwrap().1.angle,
            FRAC_PI_4
        );
    }

    #[test]
    fn dust_and_critical_damage_are_visible_without_a_content_tree() {
        let mut session = session();
        session.dust.spawn(Dust {
            position: Vec2::new(22., 22.),
            color: Color::rgb(48, 200, 120),
            alpha: 255,
            scale: 1.,
            ..Dust::inactive()
        });
        session
            .combat_text
            .spawn(CombatTextKind::CritEnemy, 42, Vec2::new(88., 64.));
        let mut scene = EntityScene::from_session(&session);
        scene.players.clear();
        scene.hud = None;
        let mut image = RgbaImage::new(128, 128);
        let cam = Camera2D::new(Vec2::new(64., 64.), 1., image.bounds());
        render_entity_scene(
            &mut image,
            &cam,
            &mut TextureCache::new("missing-content"),
            &scene,
        )
        .unwrap();
        let pixels = || image.pixels.chunks_exact(4);
        assert!(pixels().any(|p| p == [48, 200, 120, 255]));
        assert!(pixels().any(|p| p == [255, 72, 24, 255]));
        assert!(pixels().any(|p| p == [0, 0, 0, 255]));
    }

    #[test]
    fn rotated_cell_is_clipped_and_does_not_bleed_neighboring_frames() {
        let mut tex = RgbaImage::new(4, 4);
        tex.fill_rect(tex.bounds(), Color::rgb(255, 0, 0));
        let src = Rect::new(0, 0, 4, 2);
        tex.fill_rect(src, Color::WHITE);
        let mut image = RgbaImage::new(5, 5);
        let pose = Pose {
            angle: FRAC_PI_2,
            ..Pose::new(src, Vec2::ZERO)
        };
        rotated_sprite(&mut image, &tex, Rect::new(-2, 1, 4, 2), pose);
        assert_eq!(
            image.pixels.chunks_exact(4).filter(|p| p[3] != 0).count(),
            4
        );
        assert!(image.pixels.chunks_exact(4).all(|p| p[0] == p[1]));
    }
}
