#![forbid(unsafe_code)]
//! Dust, gore, floating combat text, bobbing item drops, and grappling hook chain renderer.

use crate::font_renderer::VanillaFont;
use crate::texture_cache::TextureCache;
use tr_core::{Color, Rect, Vec2};
use tr_render::software::RgbaImage;
use tr_sim::particles::{CombatText, CombatTextKind, CombatTextPool, DustPool, GorePool};
use tr_sim::session::GameSession;

const TAU: f32 = core::f32::consts::TAU;
const DUST_FRAME_SIZE: i32 = 10;
const ITEM_BOB_FREQUENCY: f32 = 0.08;
const ITEM_BOB_AMPLITUDE: f32 = 2.5;

/// Bundle of the deterministic particle pools drawn by this module.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleSystem {
    /// Tile debris and ambient dust particles.
    pub dust: DustPool,
    /// Enemy and player gore chunks.
    pub gore: GorePool,
    /// Floating damage, healing, and status popups.
    pub combat_text: CombatTextPool,
}

impl ParticleSystem {
    /// Construct a system using the default capacities of every pool.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct a system from explicit pools.
    pub fn from_pools(dust: DustPool, gore: GorePool, combat_text: CombatTextPool) -> Self {
        Self {
            dust,
            gore,
            combat_text,
        }
    }

    /// Snapshot the live particle pools from a game session.
    pub fn from_session(session: &GameSession) -> Self {
        Self::from_pools(
            session.dust.clone(),
            session.gore.clone(),
            session.combat_text.clone(),
        )
    }
}

impl From<&GameSession> for ParticleSystem {
    fn from(session: &GameSession) -> Self {
        Self::from_session(session)
    }
}

/// World-to-screen mapping for world-space visual effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxCamera {
    /// World coordinate mapped to the top-left of the viewport.
    pub origin_world: Vec2,
    /// Uniform zoom factor.
    pub zoom: f32,
    /// Viewport width in screen pixels.
    pub viewport_width: u32,
    /// Viewport height in screen pixels.
    pub viewport_height: u32,
}

impl VfxCamera {
    /// Zoom used for projection, falling back to `1.0` for invalid input.
    pub fn effective_zoom(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom
        } else {
            1.0
        }
    }

    /// Project a world-space pixel coordinate into viewport-local screen pixels.
    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        let zoom = self.effective_zoom();
        Vec2::new(
            (world.x - self.origin_world.x) * zoom,
            (world.y - self.origin_world.y) * zoom,
        )
    }

    /// Whether a world-space point is inside the viewport expanded by `margin`
    /// world-space pixels.
    pub fn is_visible(&self, world: Vec2, margin: f32) -> bool {
        if self.viewport_width == 0
            || self.viewport_height == 0
            || !world.x.is_finite()
            || !world.y.is_finite()
        {
            return false;
        }
        let zoom = self.effective_zoom();
        let screen = self.world_to_screen(world);
        let margin_screen = if margin.is_finite() {
            margin.abs() * zoom
        } else {
            0.0
        };
        screen.x >= -margin_screen
            && screen.x <= self.viewport_width as f32 + margin_screen
            && screen.y >= -margin_screen
            && screen.y <= self.viewport_height as f32 + margin_screen
    }
}

fn scale_alpha(alpha: u8, factor: u8) -> u8 {
    ((u16::from(alpha) * u16::from(factor) + 127) / 255) as u8
}

fn tint_with_alpha(color: Color, alpha: u8) -> Color {
    Color::rgba(color.r, color.g, color.b, scale_alpha(color.a, alpha))
}

fn shade(color: Color, percent: u16) -> Color {
    let scale =
        |channel: u8| -> u8 { ((u16::from(channel) * percent.min(200) + 50) / 100).min(255) as u8 };
    Color::rgba(scale(color.r), scale(color.g), scale(color.b), color.a)
}

fn lighten(color: Color, amount: u16) -> Color {
    let add = |channel: u8| -> u8 { channel.saturating_add(amount as u8) };
    Color::rgba(add(color.r), add(color.g), add(color.b), color.a)
}

/// Draw a source rectangle from `texture` centered on `center`, rotated by
/// `rotation` radians and scaled by `scale` (screen pixels per texture pixel).
fn draw_sprite_transformed(
    dst: &mut RgbaImage,
    texture: &RgbaImage,
    src: Rect,
    center: Vec2,
    scale: f32,
    rotation: f32,
    tint: Color,
) {
    if src.is_empty()
        || tint.a == 0
        || !scale.is_finite()
        || scale <= 0.0
        || !rotation.is_finite()
        || !center.x.is_finite()
        || !center.y.is_finite()
        || dst.width == 0
        || dst.height == 0
    {
        return;
    }

    let width = src.width as f32;
    let height = src.height as f32;
    let (sin, cos) = rotation.sin_cos();
    let half_w = width * scale * 0.5;
    let half_h = height * scale * 0.5;
    let extent_x = (half_w * cos.abs() + half_h * sin.abs()).ceil();
    let extent_y = (half_w * sin.abs() + half_h * cos.abs()).ceil();
    if !extent_x.is_finite() || !extent_y.is_finite() {
        return;
    }

    let min_x = (center.x - extent_x).floor().max(0.0);
    let max_x = (center.x + extent_x).ceil().min(dst.width as f32);
    let min_y = (center.y - extent_y).floor().max(0.0);
    let max_y = (center.y + extent_y).ceil().min(dst.height as f32);
    if max_x <= min_x || max_y <= min_y {
        return;
    }

    let tint_r = u32::from(tint.r);
    let tint_g = u32::from(tint.g);
    let tint_b = u32::from(tint.b);
    let tint_a = u32::from(tint.a);

    for py in min_y as i32..max_y as i32 {
        let dy = py as f32 + 0.5 - center.y;
        for px in min_x as i32..max_x as i32 {
            let dx = px as f32 + 0.5 - center.x;
            let local_x = (dx * cos + dy * sin) / scale;
            let local_y = (-dx * sin + dy * cos) / scale;
            let u = local_x / width + 0.5;
            let v = local_y / height + 0.5;
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                continue;
            }
            let sx = src.x + (u * width).floor() as i32;
            let sy = src.y + (v * height).floor() as i32;
            if sx < 0 || sy < 0 || sx as u32 >= texture.width || sy as u32 >= texture.height {
                continue;
            }
            let index = (sy as usize * texture.width as usize + sx as usize) * 4;
            let texel = &texture.pixels[index..index + 4];
            let alpha = (u32::from(texel[3]) * tint_a + 127) / 255;
            if alpha == 0 {
                continue;
            }
            let r = ((u32::from(texel[0]) * tint_r + 127) / 255) as u8;
            let g = ((u32::from(texel[1]) * tint_g + 127) / 255) as u8;
            let b = ((u32::from(texel[2]) * tint_b + 127) / 255) as u8;
            dst.blend_pixel(px, py, Color::rgba(r, g, b, alpha as u8));
        }
    }
}

fn draw_disc(dst: &mut RgbaImage, center: Vec2, radius: f32, color: Color) {
    if color.a == 0
        || !radius.is_finite()
        || radius <= 0.0
        || !center.x.is_finite()
        || !center.y.is_finite()
        || dst.width == 0
        || dst.height == 0
    {
        return;
    }
    let min_x = (center.x - radius).floor().max(0.0);
    let max_x = (center.x + radius).ceil().min(dst.width as f32);
    let min_y = (center.y - radius).floor().max(0.0);
    let max_y = (center.y + radius).ceil().min(dst.height as f32);
    if max_x <= min_x || max_y <= min_y {
        return;
    }
    let radius_sq = radius * radius;
    for py in min_y as i32..max_y as i32 {
        let dy = py as f32 + 0.5 - center.y;
        for px in min_x as i32..max_x as i32 {
            let dx = px as f32 + 0.5 - center.x;
            if dx * dx + dy * dy <= radius_sq {
                dst.blend_pixel(px, py, color);
            }
        }
    }
}

fn draw_shard(dst: &mut RgbaImage, center: Vec2, radius: f32, rotation: f32, color: Color) {
    if color.a == 0
        || !radius.is_finite()
        || radius <= 0.0
        || !rotation.is_finite()
        || !center.x.is_finite()
        || !center.y.is_finite()
        || dst.width == 0
        || dst.height == 0
    {
        return;
    }
    let extent = radius.ceil();
    let min_x = (center.x - extent).floor().max(0.0);
    let max_x = (center.x + extent).ceil().min(dst.width as f32);
    let min_y = (center.y - extent).floor().max(0.0);
    let max_y = (center.y + extent).ceil().min(dst.height as f32);
    if max_x <= min_x || max_y <= min_y {
        return;
    }
    let (sin, cos) = rotation.sin_cos();
    let minor = (radius * 0.55).max(0.5);
    for py in min_y as i32..max_y as i32 {
        let dy = py as f32 + 0.5 - center.y;
        for px in min_x as i32..max_x as i32 {
            let dx = px as f32 + 0.5 - center.x;
            let local_x = dx * cos + dy * sin;
            let local_y = -dx * sin + dy * cos;
            if local_x.abs() / radius + local_y.abs() / minor <= 1.0 {
                dst.blend_pixel(px, py, color);
            }
        }
    }
}

fn draw_item_fallback(dst: &mut RgbaImage, center: Vec2, zoom: f32, item_id: u16) {
    let size = (10.0 * zoom).round().max(1.0) as u32;
    let left = (center.x - size as f32 * 0.5).round() as i32;
    let top = (center.y - size as f32 * 0.5).round() as i32;
    let palette = [
        Color::rgb(196, 150, 78),
        Color::rgb(134, 170, 96),
        Color::rgb(110, 160, 204),
        Color::rgb(182, 108, 132),
        Color::rgb(190, 190, 190),
    ];
    let body = palette[item_id as usize % palette.len()];
    let border = shade(body, 55);
    if size < 2 {
        dst.fill_rect(Rect::new(left, top, size, size), border);
        return;
    }
    dst.fill_rect(Rect::new(left, top, size, size), border);
    dst.fill_rect(Rect::new(left + 1, top + 1, size - 2, size - 2), body);
}

fn dust_frame_rect(kind: usize, rotation: f32) -> Rect {
    let phase = if rotation.is_finite() {
        rotation.rem_euclid(TAU) / TAU
    } else {
        0.0
    };
    let frame = ((phase * 3.0).floor() as usize) % 3;
    let column = (kind % 100) * 10;
    let row = (kind / 100) * 30 + frame * 10;
    Rect::new(
        column as i32,
        row as i32,
        DUST_FRAME_SIZE as u32,
        DUST_FRAME_SIZE as u32,
    )
}

fn render_dust_particle(
    dst: &mut RgbaImage,
    sheet: Option<&RgbaImage>,
    camera: &VfxCamera,
    dust: &tr_sim::particles::Dust,
) {
    if !dust.active || dust.alpha == 0 || !dust.scale.is_finite() || dust.scale <= 0.0 {
        return;
    }
    let zoom = camera.effective_zoom();
    let screen = camera.world_to_screen(dust.position);
    let render_scale = dust.scale * zoom;
    let tint = tint_with_alpha(dust.color, dust.alpha);
    if let Some(sheet) = sheet {
        let src = dust_frame_rect(dust.dust_id.get() as usize, dust.rotation);
        if src.x >= 0
            && src.y >= 0
            && i64::from(src.x) + i64::from(src.width) <= i64::from(sheet.width)
            && i64::from(src.y) + i64::from(src.height) <= i64::from(sheet.height)
        {
            draw_sprite_transformed(dst, sheet, src, screen, render_scale, dust.rotation, tint);
            return;
        }
    }
    draw_disc(dst, screen, 5.0 * render_scale, tint);
}

/// Render every active dust particle in the particle system.
///
/// When `Images/Dust.xnb` is available, each dust type samples its vanilla
/// 10 × 10 frame grid; otherwise a tinted circular particle is drawn.
pub fn render_dust_particles(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    camera: &VfxCamera,
    particles: &ParticleSystem,
) {
    let sheet = cache.dust().ok();
    for dust in particles.dust.dust() {
        if !dust.active {
            continue;
        }
        let cull_margin = 8.0 * dust.scale.max(1.0) + 2.0;
        if !camera.is_visible(dust.position, cull_margin) {
            continue;
        }
        render_dust_particle(dst, sheet, camera, dust);
    }
}

/// Render every active gore chunk with its `Gore_<id>.xnb` texture, falling
/// back to a tinted shard when the sheet is absent.
pub fn render_gore_chunks(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    camera: &VfxCamera,
    particles: &ParticleSystem,
) {
    let zoom = camera.effective_zoom();
    for gore in particles.gore.gore() {
        if !gore.active || gore.alpha == 0 || !gore.scale.is_finite() || gore.scale <= 0.0 {
            continue;
        }
        let radius = 6.0 * gore.scale.max(1.0) + 2.0;
        if !camera.is_visible(gore.position, radius) {
            continue;
        }
        let screen = camera.world_to_screen(gore.position);
        let render_scale = gore.scale * zoom;
        let fallback_color = Color::rgba(168, 28, 34, gore.alpha);
        match cache.gore(gore.gore_id) {
            Ok(texture) => {
                let src = texture.bounds();
                draw_sprite_transformed(
                    dst,
                    texture,
                    src,
                    screen,
                    render_scale,
                    gore.rotation,
                    Color::rgba(255, 255, 255, gore.alpha),
                );
            }
            Err(_) => draw_shard(
                dst,
                screen,
                5.0 * render_scale,
                gore.rotation,
                fallback_color,
            ),
        }
    }
}

fn combat_text_label(text: &CombatText) -> String {
    match text.kind {
        CombatTextKind::StatusNotice if text.value == 0 => "Notice".to_owned(),
        _ => text.value.to_string(),
    }
}

/// Render every active floating combat text popup using the appropriate
/// vanilla bitmap font, scaled and alpha-faded to match the simulation.
pub fn render_combat_text(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    camera: &VfxCamera,
    particles: &ParticleSystem,
) {
    let zoom = camera.effective_zoom();
    for text in particles.combat_text.texts() {
        if !text.active || text.alpha == 0 || !text.scale.is_finite() || text.scale <= 0.0 {
            continue;
        }
        if !camera.is_visible(text.position, 256.0) {
            continue;
        }
        let screen = camera.world_to_screen(text.position);
        let scale = text.scale * zoom;
        if !scale.is_finite() || scale <= 0.0 {
            continue;
        }
        let font = match text.kind {
            CombatTextKind::CritEnemy => VanillaFont::CombatCrit,
            _ => VanillaFont::CombatText,
        };
        let label = combat_text_label(text);
        let color = tint_with_alpha(text.color, text.alpha);
        let outline = Color::rgba(0, 0, 0, text.alpha);
        let fonts = cache.font_cache();
        let (width, height) = fonts.measure_text(font, &label, scale);
        fonts.draw_text_outlined(
            dst,
            font,
            &label,
            screen.x - width * 0.5,
            screen.y - height * 0.5,
            scale,
            color,
            outline,
        );
    }
}

/// Draw crisp pixel chain links from the player to a latched grappling hook.
pub fn render_grappling_hook_chain(
    dst: &mut RgbaImage,
    camera: &VfxCamera,
    start_world: Vec2,
    end_world: Vec2,
    chain_color: Color,
) {
    if chain_color.a == 0 || dst.width == 0 || dst.height == 0 {
        return;
    }
    let start = camera.world_to_screen(start_world);
    let end = camera.world_to_screen(end_world);
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return;
    }
    let x0 = start.x.round() as i64;
    let y0 = start.y.round() as i64;
    let x1 = end.x.round() as i64;
    let y1 = end.y.round() as i64;
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let steps = dx.max(dy);
    let step_x = if x0 < x1 { 1 } else { -1 };
    let step_y = if y0 < y1 { 1 } else { -1 };
    let horizontal = dx >= dy;
    let dark = shade(chain_color, 52);
    let bright = lighten(chain_color, 42);

    let mut x = x0;
    let mut y = y0;
    let mut error = dx - dy;
    for step in 0..=steps {
        let link = if (step / 4) % 2 == 0 {
            bright
        } else {
            chain_color
        };
        blend_screen_pixel(dst, x, y, link);
        let (shadow_x, shadow_y) = if horizontal { (x, y + 1) } else { (x + 1, y) };
        blend_screen_pixel(dst, shadow_x, shadow_y, dark);

        if step == steps {
            break;
        }
        let double_x = error * 2;
        if double_x > -dy {
            error -= dy;
            x += step_x;
        }
        if double_x < dx {
            error += dx;
            y += step_y;
        }
    }
}

fn blend_screen_pixel(dst: &mut RgbaImage, x: i64, y: i64, color: Color) {
    if x < 0 || y < 0 || x >= i64::from(dst.width) || y >= i64::from(dst.height) {
        return;
    }
    dst.blend_pixel(x as i32, y as i32, color);
}

/// Draw a dropped item with the vanilla sine bob hover offset.
pub fn render_bobbing_item_drop(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    camera: &VfxCamera,
    item_id: u16,
    world_pos: Vec2,
    tick: u64,
) {
    let bob = (tick as f32 * ITEM_BOB_FREQUENCY).sin() * ITEM_BOB_AMPLITUDE;
    let position = world_pos + Vec2::new(0.0, bob);
    if !camera.is_visible(position, 32.0) {
        return;
    }
    let screen = camera.world_to_screen(position);
    let zoom = camera.effective_zoom();
    match cache.item(item_id) {
        Ok(texture) => {
            let src = texture.bounds();
            draw_sprite_transformed(dst, texture, src, screen, zoom, 0.0, Color::WHITE);
        }
        Err(_) => draw_item_fallback(dst, screen, zoom, item_id),
    }
}

/// Render dust, gore, and floating combat text in their standard layer order.
pub fn render_all_vfx(
    dst: &mut RgbaImage,
    cache: &mut TextureCache,
    camera: &VfxCamera,
    particles: &ParticleSystem,
) {
    render_dust_particles(dst, cache, camera, particles);
    render_gore_chunks(dst, cache, camera, particles);
    render_combat_text(dst, cache, camera, particles);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use tr_core::{Color, DustId, Vec2};
    use tr_sim::particles::{CombatTextKind, Dust, Gore};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    struct TempContent {
        root: PathBuf,
    }

    impl TempContent {
        fn empty() -> Self {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("tr-vfx-test-{}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("Images")).unwrap();
            Self { root }
        }

        fn with_texture(name: &str, width: u32, height: u32, pixels: &[[u8; 4]]) -> Self {
            let temp = Self::empty();
            write_texture_xnb(&temp.root.join("Images").join(name), width, height, pixels);
            temp
        }

        fn cache(&self) -> TextureCache {
            TextureCache::new(&self.root)
        }
    }

    impl Drop for TempContent {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn write_texture_xnb(path: &Path, width: u32, height: u32, pixels: &[[u8; 4]]) {
        assert_eq!(pixels.len(), width as usize * height as usize);
        let mut body = vec![1_u8, 15];
        body.extend_from_slice(b"Texture2DReader");
        body.extend_from_slice(&0_u32.to_le_bytes());
        body.extend_from_slice(&[0, 1]);
        body.extend_from_slice(&0_u32.to_le_bytes());
        body.extend_from_slice(&width.to_le_bytes());
        body.extend_from_slice(&height.to_le_bytes());
        body.extend_from_slice(&1_u32.to_le_bytes());
        body.extend_from_slice(&(width * height * 4).to_le_bytes());
        for pixel in pixels {
            body.extend_from_slice(pixel);
        }
        let mut file = b"XNBw\x05".to_vec();
        file.push(0);
        file.extend_from_slice(&0_u32.to_le_bytes());
        file.extend_from_slice(&body);
        let length = file.len() as u32;
        file[6..10].copy_from_slice(&length.to_le_bytes());
        fs::write(path, file).unwrap();
    }

    fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        let index = (y as usize * image.width as usize + x as usize) * 4;
        [
            image.pixels[index],
            image.pixels[index + 1],
            image.pixels[index + 2],
            image.pixels[index + 3],
        ]
    }

    fn any_alpha_near(image: &RgbaImage, cx: i32, cy: i32, radius: i32) -> bool {
        for y in (cy - radius).max(0)..(cy + radius).min(image.height as i32) {
            for x in (cx - radius).max(0)..(cx + radius).min(image.width as i32) {
                if pixel(image, x as u32, y as u32)[3] != 0 {
                    return true;
                }
            }
        }
        false
    }

    fn test_camera(width: u32, height: u32) -> VfxCamera {
        VfxCamera {
            origin_world: Vec2::ZERO,
            zoom: 1.0,
            viewport_width: width,
            viewport_height: height,
        }
    }

    fn test_dust(kind: u16, pos: Vec2, scale: f32, alpha: u8, color: Color) -> Dust {
        Dust {
            active: true,
            dust_id: DustId::new(kind).unwrap(),
            position: pos,
            velocity: Vec2::ZERO,
            scale,
            rotation: 0.0,
            alpha,
            color,
            no_gravity: true,
            no_light: true,
            fade_in: 0.0,
            emissive_rgb: [0.0; 3],
        }
    }

    fn test_gore(id: u16, pos: Vec2, scale: f32, alpha: u8) -> Gore {
        Gore {
            active: true,
            gore_id: id,
            position: pos,
            velocity: Vec2::ZERO,
            rotation: 0.0,
            scale,
            alpha,
            time_left: 60,
            sticky: false,
        }
    }

    fn small_system() -> ParticleSystem {
        ParticleSystem::from_pools(
            DustPool::with_capacity(16),
            GorePool::with_capacity(16),
            CombatTextPool::with_capacity(16),
        )
    }

    #[test]
    fn camera_projection_and_visibility_culling() {
        let cam = VfxCamera {
            origin_world: Vec2::new(10.0, 20.0),
            zoom: 2.0,
            viewport_width: 80,
            viewport_height: 60,
        };
        let screen = cam.world_to_screen(Vec2::new(15.0, 30.0));
        assert!((screen.x - 10.0).abs() < 1.0e-4);
        assert!((screen.y - 20.0).abs() < 1.0e-4);
        assert!(cam.is_visible(Vec2::new(10.0, 20.0), 0.0));
        assert!(cam.is_visible(Vec2::new(50.0, 50.0), 0.0));
        assert!(!cam.is_visible(Vec2::new(60.0, 50.0), 0.0));
        assert!(cam.is_visible(Vec2::new(-4.0, 20.0), 15.0));
        assert!(!cam.is_visible(Vec2::new(-4.0, 20.0), 13.0));

        let invalid = VfxCamera { zoom: 0.0, ..cam };
        assert!((invalid.effective_zoom() - 1.0).abs() < 1.0e-6);
        let empty = VfxCamera {
            viewport_width: 0,
            ..cam
        };
        assert!(!empty.is_visible(Vec2::new(15.0, 30.0), 100.0));
    }

    #[test]
    fn dust_renders_tinted_circle_without_sheet() {
        let temp = TempContent::empty();
        let mut cache = temp.cache();
        let cam = test_camera(32, 32);
        let mut image = RgbaImage::new(32, 32);
        let mut particles = small_system();
        particles.dust.spawn(test_dust(
            7,
            Vec2::new(16.0, 16.0),
            1.0,
            200,
            Color::rgb(255, 0, 0),
        ));
        particles.dust.spawn(Dust::inactive());

        render_dust_particles(&mut image, &mut cache, &cam, &particles);
        assert_eq!(pixel(&image, 16, 16), [255, 0, 0, 200]);
        assert_eq!(pixel(&image, 0, 0)[3], 0);
        let visible = image.pixels.chunks_exact(4).filter(|p| p[3] != 0).count();
        assert!(visible > 20 && visible < 32 * 32 / 2);
    }

    #[test]
    fn dust_samples_vanilla_frame_grid_when_sheet_exists() {
        let width = 1000;
        let height = 60;
        let mut sheet = vec![[0_u8; 4]; width * height];
        let fill_cell = |pixels: &mut Vec<[u8; 4]>, col: usize, row: usize, color: [u8; 4]| {
            for y in row..row + 10 {
                for x in col..col + 10 {
                    pixels[y * width + x] = color;
                }
            }
        };
        fill_cell(&mut sheet, 70, 0, [255, 255, 255, 255]);
        fill_cell(&mut sheet, 50, 30, [0, 255, 0, 255]);
        let temp = TempContent::with_texture("Dust.xnb", width as u32, height as u32, &sheet);
        let mut cache = temp.cache();
        let cam = test_camera(64, 64);
        let mut image = RgbaImage::new(64, 64);
        let mut particles = small_system();
        particles
            .dust
            .spawn(test_dust(7, Vec2::new(20.0, 20.0), 1.0, 255, Color::WHITE));
        particles.dust.spawn(test_dust(
            105,
            Vec2::new(44.0, 20.0),
            1.0,
            255,
            Color::WHITE,
        ));

        render_dust_particles(&mut image, &mut cache, &cam, &particles);
        let first = pixel(&image, 20, 20);
        assert_eq!(first, [255, 255, 255, 255]);
        let second = pixel(&image, 44, 20);
        assert_eq!(second, [0, 255, 0, 255]);
    }

    #[test]
    fn gore_renders_texture_and_fallback_shard() {
        let pixels = vec![[200_u8, 100, 50, 255]; 16];
        let temp = TempContent::with_texture("Gore_7.xnb", 4, 4, &pixels);
        let mut cache = temp.cache();
        let cam = test_camera(32, 32);

        let mut textured = RgbaImage::new(32, 32);
        let mut particles = small_system();
        particles
            .gore
            .spawn(test_gore(7, Vec2::new(16.0, 16.0), 1.0, 255));
        render_gore_chunks(&mut textured, &mut cache, &cam, &particles);
        assert_eq!(pixel(&textured, 16, 16), [200, 100, 50, 255]);

        let missing = TempContent::empty();
        let mut missing_cache = missing.cache();
        let mut fallback = RgbaImage::new(32, 32);
        let mut fallback_particles = small_system();
        fallback_particles
            .gore
            .spawn(test_gore(3, Vec2::new(16.0, 16.0), 1.0, 180));
        render_gore_chunks(&mut fallback, &mut missing_cache, &cam, &fallback_particles);
        let center = pixel(&fallback, 16, 16);
        assert_eq!(center, [168, 28, 34, 180]);
        assert_eq!(pixel(&fallback, 0, 0)[3], 0);
    }

    #[test]
    fn combat_text_renders_normal_crit_and_notice() {
        let temp = TempContent::empty();
        let mut cache = temp.cache();
        let cam = test_camera(110, 80);
        let mut particles = small_system();
        particles
            .combat_text
            .spawn(CombatTextKind::DamageEnemy, 42, Vec2::new(24.0, 20.0));
        particles
            .combat_text
            .spawn(CombatTextKind::CritEnemy, 99, Vec2::new(80.0, 20.0));
        particles
            .combat_text
            .spawn(CombatTextKind::StatusNotice, 0, Vec2::new(55.0, 58.0));
        let mut image = RgbaImage::new(110, 80);
        render_combat_text(&mut image, &mut cache, &cam, &particles);
        assert!(any_alpha_near(&image, 24, 20, 18));
        assert!(any_alpha_near(&image, 80, 20, 24));
        assert!(any_alpha_near(&image, 55, 58, 32));

        let mut crit_rgb = None;
        for y in 0..40 {
            for x in 56..110 {
                let p = pixel(&image, x, y);
                if p[3] != 0 && p[0] > 150 && p[1] < 180 {
                    crit_rgb = Some(p);
                    break;
                }
            }
            if crit_rgb.is_some() {
                break;
            }
        }
        assert!(crit_rgb.is_some(), "crit text should draw red pixels");
    }

    #[test]
    fn combat_text_alpha_fades_with_pool_opacity() {
        let temp = TempContent::empty();
        let mut cache = temp.cache();
        let cam = test_camera(64, 48);
        let mut particles = small_system();
        let slot = particles
            .combat_text
            .spawn(CombatTextKind::HealLife, 25, Vec2::new(32.0, 24.0));
        let mut full = RgbaImage::new(64, 48);
        render_combat_text(&mut full, &mut cache, &cam, &particles);
        let full_alpha: u64 = full.pixels.chunks_exact(4).map(|p| u64::from(p[3])).sum();

        particles.combat_text.texts_mut()[slot].alpha = 64;
        let mut faded = RgbaImage::new(64, 48);
        render_combat_text(&mut faded, &mut cache, &cam, &particles);
        let faded_alpha: u64 = faded.pixels.chunks_exact(4).map(|p| u64::from(p[3])).sum();
        assert!(faded_alpha > 0);
        assert!(full_alpha > 0);
        assert!(
            faded_alpha * 2 < full_alpha,
            "faded alpha {faded_alpha} should be well below full {full_alpha}"
        );
    }

    #[test]
    fn grappling_chain_is_pixel_continuous() {
        let cam = test_camera(64, 64);
        let mut image = RgbaImage::new(64, 64);
        render_grappling_hook_chain(
            &mut image,
            &cam,
            Vec2::new(4.0, 16.0),
            Vec2::new(54.0, 16.0),
            Color::rgb(180, 160, 120),
        );
        for x in 4..=54 {
            assert!(pixel(&image, x, 16)[3] != 0, "missing chain pixel at x={x}");
            assert!(
                pixel(&image, x, 17)[3] != 0,
                "missing chain shading at x={x}"
            );
        }

        let mut diagonal = RgbaImage::new(64, 64);
        render_grappling_hook_chain(
            &mut diagonal,
            &cam,
            Vec2::new(8.0, 32.0),
            Vec2::new(40.0, 56.0),
            Color::rgb(200, 180, 140),
        );
        for x in 8..=40 {
            let expected_y = 32.0 + (56.0 - 32.0) * (x - 8) as f32 / 32.0;
            let y = expected_y.round() as i32;
            let mut found = false;
            for yy in (y - 2).max(0)..=(y + 2).min(63) {
                if pixel(&diagonal, x, yy as u32)[3] != 0 {
                    found = true;
                    break;
                }
            }
            assert!(found, "diagonal chain gap at column {x}");
        }
    }

    fn alpha_centroid_y(image: &RgbaImage) -> f32 {
        let mut weighted = 0.0_f32;
        let mut total = 0.0_f32;
        for y in 0..image.height {
            for x in 0..image.width {
                let alpha = f32::from(pixel(image, x, y)[3]);
                weighted += (y as f32 + 0.5) * alpha;
                total += alpha;
            }
        }
        assert!(total > 0.0);
        weighted / total
    }

    #[test]
    fn bobbing_item_drop_hover_offset_matches_sine() {
        let pixels = vec![[255_u8, 255, 255, 255]; 16];
        let temp = TempContent::with_texture("Item_1.xnb", 4, 4, &pixels);
        let mut cache = temp.cache();
        let cam = test_camera(64, 64);
        let mut rest = RgbaImage::new(64, 64);
        render_bobbing_item_drop(&mut rest, &mut cache, &cam, 1, Vec2::new(32.0, 24.0), 0);
        let mut bobbed = RgbaImage::new(64, 64);
        render_bobbing_item_drop(&mut bobbed, &mut cache, &cam, 1, Vec2::new(32.0, 24.0), 20);
        let rest_y = alpha_centroid_y(&rest);
        let bob_y = alpha_centroid_y(&bobbed);
        let expected = (20.0_f32 * ITEM_BOB_FREQUENCY).sin() * ITEM_BOB_AMPLITUDE;
        assert!(expected > 2.0);
        assert!(bob_y > rest_y + 1.5 && bob_y < rest_y + 3.5);
        assert!((bob_y - rest_y - expected).abs() < 1.0);

        let missing = TempContent::empty();
        let mut missing_cache = missing.cache();
        let mut fallback = RgbaImage::new(64, 64);
        render_bobbing_item_drop(
            &mut fallback,
            &mut missing_cache,
            &cam,
            1,
            Vec2::new(32.0, 24.0),
            0,
        );
        assert!(any_alpha_near(&fallback, 32, 24, 8));
    }

    #[test]
    fn render_all_vfx_draws_every_pool_layer() {
        let temp = TempContent::empty();
        let mut cache = temp.cache();
        let cam = test_camera(96, 64);
        let mut particles = small_system();
        particles.dust.spawn(test_dust(
            7,
            Vec2::new(16.0, 20.0),
            1.0,
            255,
            Color::rgb(255, 220, 120),
        ));
        particles
            .gore
            .spawn(test_gore(2, Vec2::new(36.0, 20.0), 1.0, 255));
        particles
            .combat_text
            .spawn(CombatTextKind::DamageEnemy, 17, Vec2::new(70.0, 32.0));
        let mut image = RgbaImage::new(96, 64);
        render_all_vfx(&mut image, &mut cache, &cam, &particles);
        assert!(any_alpha_near(&image, 16, 20, 6));
        assert!(any_alpha_near(&image, 36, 20, 6));
        assert!(any_alpha_near(&image, 70, 32, 20));
    }
}
