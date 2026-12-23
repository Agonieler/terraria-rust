//! Draw a world-space entity snapshot followed by the classic screen-space HUD.

use crate::texture_cache::TextureCache;
use std::io;
use tr_core::{Color, Rect, Vec2};
use tr_render::{
    Camera2D,
    software::{RgbaImage, Sprite},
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
        let mut scene = EntityScene {
            players: vec![PlayerVisual {
                position: player.body.position,
                body_frame: 3,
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
            let (frame_count, frame, tint) = match id {
                17 | 22 => (26, 0, Color::WHITE),
                2 => (2, 0, Color::WHITE),
                3 => (3, 0, Color::WHITE),
                46 => (7, 0, Color::WHITE),
                1 => (2, u8::from(!npc.on_ground), Color::rgba(0, 80, 255, 200)),
                _ => (1, 0, Color::WHITE),
            };
            scene.npcs.push(NpcVisual {
                npc_id: id,
                position: npc.position,
                size: Vec2::new(npc.width, npc.height),
                facing_right: npc.direction > 0,
                frame,
                frame_count,
                tint,
                hp_ratio: Some(npc.life as f32 / npc.max_life.max(1) as f32),
                light: light(npc.center()),
            });
        }
        for item in session.dropped_items.items.iter().filter(|s| s.active) {
            // Simulation positions are the top left of a 12 × 12 pickup.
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
            scene.projectiles.push(ProjectileVisual {
                projectile_id: projectile.proj_id.get(),
                position,
                light: light(position),
            });
        }
        scene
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

fn draw_centered(
    image: &mut RgbaImage,
    camera: &Camera2D,
    tex: &RgbaImage,
    center: Vec2,
    light: [f32; 3],
) {
    let origin = center - Vec2::new(tex.width as f32, tex.height as f32) * 0.5;
    blit(
        image,
        tex,
        tex.bounds(),
        project(camera, origin, tex.bounds()),
        false,
        Color::WHITE,
        light,
    );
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

// The tool handle runs up from the lower left. Anchor it in the palm,
// reflecting the grip and the image together when turning left.
fn draw_held(
    image: &mut RgbaImage,
    camera: &Camera2D,
    item: &RgbaImage,
    player: &PlayerVisual,
    origin: Vec2,
    arm: Rect,
) {
    let (x, y) = match (arm.x / 40, arm.y / 56) {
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
    let width = item.width as f32;
    let height = item.height as f32;
    let left = x - (width * 0.5).min(5.);
    let left = if player.facing_right {
        left
    } else {
        40. - left - width
    };
    let top = y - height + (height * 0.5).min(5.);
    let dst = project(camera, origin + Vec2::new(left, top), item.bounds());
    blit(
        image,
        item,
        item.bounds(),
        dst,
        !player.facing_right,
        Color::WHITE,
        player.light,
    );
}

fn draw_player(
    image: &mut RgbaImage,
    camera: &Camera2D,
    cache: &mut TextureCache,
    p: &PlayerVisual,
) -> io::Result<()> {
    let body = p.body_frame % 20;
    let legs = cell(0, p.leg_frame % 20);
    let head = cell(0, body);
    let origin = p.position - Vec2::new(10., 12.);
    let dst = project(camera, origin, legs);
    // Walk frames already include this rise in the head, hair and legs.
    let rise = if matches!(body, 7..=9 | 14..=16) {
        2.
    } else {
        0.
    };
    let upper = origin - Vec2::new(0., rise);
    let upper_dst = project(camera, upper, head);
    let flip = !p.facing_right;
    let (near, far) = arm_cells(body);
    let torso = cell(u8::from(body == 5), 0);
    let arm = |src| {
        [
            (7, src, p.shirt_color),
            (4, src, p.undershirt_color),
            (5, src, p.skin_color),
        ]
    };

    for (part, src, tint) in arm(far) {
        blit(
            image,
            cache.player_part(0, part)?,
            src,
            upper_dst,
            flip,
            tint,
            p.light,
        );
    }
    for (part, src, tint, dest) in [
        (10, legs, p.skin_color, dst),
        (11, legs, p.pants_color, dst),
        (12, legs, p.shoe_color, dst),
        (3, torso, p.skin_color, upper_dst),
        (6, torso, p.shirt_color, upper_dst),
        (0, head, p.skin_color, dst),
        (1, head, Color::WHITE, dst),
        (2, head, p.eye_color, dst),
    ] {
        blit(
            image,
            cache.player_part(0, part)?,
            src,
            dest,
            flip,
            tint,
            p.light,
        );
    }
    // The hair strip starts at the first walk frame. Standing, swinging
    // and jumping share its initial pose.
    let hair = cache.player_hair(p.hair_style)?;
    let src = cell(0, body.saturating_sub(6));
    blit(image, hair, src, dst, flip, p.hair_color, p.light);

    if let Some(id) = p.held_item {
        draw_held(image, camera, cache.item(id)?, p, upper, near);
    }
    for (part, src, tint) in arm(near) {
        blit(
            image,
            cache.player_part(0, part)?,
            src,
            upper_dst,
            flip,
            tint,
            p.light,
        );
    }
    Ok(())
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
    for item in &scene.dropped_items {
        draw_centered(
            image,
            &camera,
            cache.item(item.item_id)?,
            item.position,
            item.light,
        );
    }
    for npc in &scene.npcs {
        draw_npc(image, &camera, cache, npc)?;
    }
    for player in &scene.players {
        draw_player(image, &camera, cache, player)?;
    }
    for projectile in &scene.projectiles {
        draw_centered(
            image,
            &camera,
            cache.projectile(projectile.projectile_id)?,
            projectile.position,
            projectile.light,
        );
    }
    if let Some(hud) = &scene.hud {
        draw_hud(image, cache, hud)?;
    }
    Ok(())
}
