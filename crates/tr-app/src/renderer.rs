//! Headless, read-only rendering of a tile snapshot.

use crate::texture_cache::TextureCache;
use crate::world_bridge::{WALL_ILLUMINANT, WALL_INVISIBLE};
use std::io::{Error, ErrorKind, Result};
use tr_core::{Color, IVec2, Rect, TileId, Vec2};
use tr_format::world::WorldHeader;
use tr_render::{
    Camera2D, SkyState, TILE_SIZE_PX, TileSlope,
    software::{Clip, RgbaImage, Sprite},
};
use tr_sim::framing::{compute_neighbor_mask, frame_variant, terrain_frame_coords};
use tr_sim::lighting::{DefaultLightEmitter, LightConfig, LightEmitter, LightGrid, RgbLight};
use tr_sim::tiles::{LiquidKind, Slope, TileCell, WorldTiles, coating};

/// A composable screen-space overlay actor in world coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderActor {
    /// Top-left corner of the actor's world-space bounding box.
    pub pos: Vec2,
    /// Width and height of the actor in world pixels.
    pub size: Vec2,
    /// Base body color.
    pub color: Color,
    /// Optional health fraction in `0.0..=1.0`. A bar is drawn when damaged.
    pub hp_ratio: Option<f32>,
    /// Whether the facing indicator points right.
    pub facing_right: bool,
    /// Whether this actor is the local player.
    pub is_player: bool,
}

/// A composable screen-space projectile in world coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderProjectile {
    /// World-space center of the projectile.
    pub pos: Vec2,
    /// World-space radius of the projectile.
    pub radius: f32,
    /// Projectile color.
    pub color: Color,
}

/// Screen-space player HUD state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderHud {
    /// Current life.
    pub life: i32,
    /// Maximum life.
    pub max_life: i32,
    /// Current mana.
    pub mana: i32,
    /// Maximum mana.
    pub max_mana: i32,
    /// Selected hotbar slot index.
    pub hotbar_selected: usize,
    /// Number of hotbar slots to draw.
    pub hotbar_slots: usize,
}

/// Optional entities and HUD composited over a rendered world frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneOverlay {
    /// Actors to draw in order.
    pub actors: Vec<RenderActor>,
    /// Projectiles to draw in order.
    pub projectiles: Vec<RenderProjectile>,
    /// Optional HUD drawn last.
    pub hud: Option<RenderHud>,
}

struct WorldEmitter;

impl LightEmitter for WorldEmitter {
    fn tile_light(&self, cell: &TileCell) -> RgbLight {
        DefaultLightEmitter.tile_light(cell)
    }

    fn blocks_light(&self, cell: &TileCell) -> bool {
        // Let sunlight through plants, tree trunks, vines and platforms.
        DefaultLightEmitter.blocks_light(cell)
            && !cell.active.is_some_and(|id| {
                matches!(
                    id.get(),
                    3 | 5 | 19 | 20 | 24 | 32 | 52 | 61 | 62 | 71 | 73 | 74 | 82
                        ..=84 | 110 | 113 | 115 | 165 | 185..=187 | 201 | 205 | 227 | 233 | 596
                )
            })
    }
}

fn sky_state(header: &WorldHeader) -> SkyState {
    SkyState {
        day_time: header.daytime,
        time: header.time / if header.daytime { 54000.0 } else { 32400.0 },
        surface_y: header.surface as f32 * TILE_SIZE_PX,
        rock_y: header.rock_layer as f32 * TILE_SIZE_PX,
        underworld_y: (header.height - 200) as f32 * TILE_SIZE_PX,
        ..SkyState::default()
    }
}

fn lighting(world: &WorldTiles, bounds: Rect, sky: SkyState) -> LightGrid {
    let mut lights = LightGrid::new(IVec2::new(bounds.x, bounds.y), bounds.width, bounds.height);
    let c = sky.bottom_color();
    let sunlight = RgbLight::new([c.r, c.g, c.b].map(|v| v as f32 / 255.0));
    lights.compute(
        world,
        &WorldEmitter,
        sunlight,
        (sky.surface_y / TILE_SIZE_PX) as i32,
        &LightConfig::default(),
    );
    lights
}

fn corners(lights: &LightGrid, pos: IVec2, fullbright: bool) -> [[f32; 3]; 4] {
    if fullbright {
        return [[1.; 3]; 4];
    }
    // Average the four cells sharing each vertex. A dim ambient floor keeps
    // unlit caves legible in a static preview without placing a player light.
    [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(dx, dy)| {
        let mut value = [0.0; 3];
        for y in pos.y + dy - 1..=pos.y + dy {
            for x in pos.x + dx - 1..=pos.x + dx {
                let c = lights.sample(IVec2::new(x, y));
                for (sum, channel) in value.iter_mut().zip(c.channels()) {
                    *sum += channel * 0.25;
                }
            }
        }
        let ambient = [0.34, 0.35, 0.42];
        std::array::from_fn(|i| ambient[i] + (1.0 - ambient[i]) * value[i])
    })
}

fn clip(slope: Slope) -> Clip {
    match slope {
        Slope::Full => Clip::Full,
        Slope::HalfBrick => Clip::HalfBrick,
        Slope::TopLeft => Clip::Slope(TileSlope::TopLeft),
        Slope::TopRight => Clip::Slope(TileSlope::TopRight),
        Slope::BottomLeft => Clip::Slope(TileSlope::BottomLeft),
        Slope::BottomRight => Clip::Slope(TileSlope::BottomRight),
    }
}

// Round shared edges, not widths, so fractional zoom cannot leave seams.
fn destination(camera: &Camera2D, pos: IVec2, margin: f32) -> Rect {
    let x = pos.x as f32 * TILE_SIZE_PX;
    let y = pos.y as f32 * TILE_SIZE_PX;
    let start = camera.world_to_screen(Vec2::new(x - margin, y - margin));
    let end = camera.world_to_screen(Vec2::new(
        x + TILE_SIZE_PX + margin,
        y + TILE_SIZE_PX + margin,
    ));
    Rect::new(
        start.x.round() as i32,
        start.y.round() as i32,
        (end.x.round() - start.x.round()) as u32,
        (end.y.round() - start.y.round()) as u32,
    )
}

fn tile_frame(world: &WorldTiles, pos: IVec2, cell: &TileCell) -> Rect {
    if (cell.frame_x, cell.frame_y) != (-1, -1) {
        return Rect::new(
            i32::from(cell.frame_x.max(0)),
            i32::from(cell.frame_y.max(0)),
            16,
            16,
        );
    }
    let mask = compute_neighbor_mask(world, pos, |a, b| {
        a == b || matches!((a.get(), b.get()), (0, 2) | (2, 0))
    });
    let (col, row) = terrain_frame_coords(mask, frame_variant(pos));
    Rect::new(i32::from(col) * 18, i32::from(row) * 18, 16, 16)
}

fn wall_frame(world: &WorldTiles, pos: IVec2) -> Rect {
    let mut mask = 0;
    for (bit, (dx, dy)) in [(0, -1), (0, 1), (-1, 0), (1, 0)].into_iter().enumerate() {
        if world
            .get(IVec2::new(pos.x + dx, pos.y + dy))
            .is_some_and(|c| c.wall.is_some())
        {
            mask |= 1 << bit;
        }
    }
    let (col, row) = terrain_frame_coords(mask, frame_variant(pos));
    Rect::new(i32::from(col) * 36, i32::from(row) * 36, 32, 32)
}

fn liquid_color(kind: LiquidKind) -> Color {
    match kind {
        LiquidKind::None => Color::TRANSPARENT,
        LiquidKind::Water => Color::rgba(46, 118, 236, 148),
        LiquidKind::Lava => Color::rgba(255, 86, 20, 226),
        LiquidKind::Honey => Color::rgba(255, 176, 32, 198),
        LiquidKind::Shimmer => Color::rgba(208, 138, 255, 188),
    }
}

fn liquid_highlight(kind: LiquidKind) -> Color {
    match kind {
        LiquidKind::None => Color::TRANSPARENT,
        LiquidKind::Water => Color::rgba(156, 214, 255, 190),
        LiquidKind::Lava => Color::rgba(255, 220, 150, 230),
        LiquidKind::Honey => Color::rgba(255, 230, 140, 215),
        LiquidKind::Shimmer => Color::rgba(245, 225, 255, 220),
    }
}

fn liquid_glow(kind: LiquidKind) -> Option<(Color, f32)> {
    match kind {
        LiquidKind::Lava => Some((Color::rgb(255, 120, 30), 0.32)),
        LiquidKind::Shimmer => Some((Color::rgb(255, 170, 235), 0.24)),
        _ => None,
    }
}

/// Additively brighten an existing region without changing its alpha.
fn add_emissive_glow(image: &mut RgbaImage, rect: Rect, color: Color, strength: f32) {
    let Some(r) = image.bounds().intersection(rect) else {
        return;
    };
    if !strength.is_finite() || strength <= 0.0 {
        return;
    }
    let gains = [
        f32::from(color.r) * strength,
        f32::from(color.g) * strength,
        f32::from(color.b) * strength,
    ];
    let width = image.width as usize;
    for y in r.y..r.bottom() as i32 {
        for x in r.x..r.right() as i32 {
            let i = (y as usize * width + x as usize) * 4;
            let px = &mut image.pixels[i..i + 4];
            if px[3] == 0 {
                continue;
            }
            for (channel, gain) in px[..3].iter_mut().zip(gains) {
                *channel = (f32::from(*channel) + gain).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn draw_liquid(
    image: &mut RgbaImage,
    dest: Rect,
    cell: &TileCell,
    light: [[f32; 3]; 4],
    white: &RgbaImage,
) {
    if cell.liquid_amount == 0 || !cell.liquid_kind.is_liquid() || dest.is_empty() {
        return;
    }
    let fraction = f32::from(cell.liquid_amount) / 255.0;
    let height = ((dest.height as f32 * fraction).round() as u32).clamp(1, dest.height);
    let liquid = Rect::new(
        dest.x,
        (dest.bottom() - i64::from(height)) as i32,
        dest.width,
        height,
    );
    let sprite = Sprite {
        light,
        tint: liquid_color(cell.liquid_kind),
        ..Default::default()
    };
    image.blit_sprite_tinted(white, white.bounds(), liquid, sprite);
    if let Some((glow, strength)) = liquid_glow(cell.liquid_kind) {
        add_emissive_glow(image, liquid, glow, strength);
    }
    let highlight_height = (height / 8).max(1).min(height);
    let highlight = Rect::new(liquid.x, liquid.y, liquid.width, highlight_height);
    let sprite = Sprite {
        light,
        tint: liquid_highlight(cell.liquid_kind),
        ..Default::default()
    };
    image.blit_sprite_tinted(white, white.bounds(), highlight, sprite);
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if !x.is_finite() || edge1 <= edge0 {
        return if x.is_finite() && x >= edge1 {
            1.0
        } else {
            0.0
        };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Paint the sky gradient and banded underground depth tints. Above
/// `surface_y` only the sky gradient shows; below the layer thresholds dirt,
/// stone, and a warm underworld glow accumulate over it.
fn paint_backdrop(image: &mut RgbaImage, camera: &Camera2D, sky: SkyState) {
    let gradient = sky.sky_gradient();
    let depth = sky.layer_opacities(camera.position.y);
    let sky_color = |color: Color| {
        let [r, g, b] = [color.r, color.g, color.b].map(|c| {
            let exposure = depth[0] + 0.12 * depth[1] + 0.07 * depth[2];
            (c as f32 * exposure).round() as u8
        });
        Color::rgb(r, g, b)
    };
    image.fill_gradient(sky_color(gradient.top), sky_color(gradient.bottom));
    if image.width == 0 || image.height == 0 {
        return;
    }
    const BAND: f32 = 64.0;
    for y in 0..image.height {
        let world_y = camera.screen_to_world(Vec2::new(0.0, y as f32 + 0.5)).y;
        let below_surface = smoothstep(sky.surface_y, sky.surface_y + BAND, world_y);
        let below_rock = smoothstep(sky.rock_y, sky.rock_y + BAND, world_y);
        let below_underworld = smoothstep(sky.underworld_y, sky.underworld_y + BAND, world_y);
        if below_surface > 0.0 {
            let alpha = (below_surface * 140.0).round().clamp(0.0, 255.0) as u8;
            if alpha > 0 {
                image.fill_rect(
                    Rect::new(0, y as i32, image.width, 1),
                    Color::rgba(74, 52, 36, alpha),
                );
            }
        }
        if below_rock > 0.0 {
            let alpha = (below_rock * 165.0).round().clamp(0.0, 255.0) as u8;
            if alpha > 0 {
                image.fill_rect(
                    Rect::new(0, y as i32, image.width, 1),
                    Color::rgba(34, 36, 44, alpha),
                );
            }
        }
        if below_underworld > 0.0 {
            let alpha = (below_underworld * 115.0).round().clamp(0.0, 255.0) as u8;
            if alpha > 0 {
                image.fill_rect(
                    Rect::new(0, y as i32, image.width, 1),
                    Color::rgba(204, 92, 28, alpha),
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeKind {
    Vanilla,
    Palm,
}

fn tree_kind(cell: &TileCell) -> Option<TreeKind> {
    match cell.active?.get() {
        5 => Some(TreeKind::Vanilla),
        323 => Some(TreeKind::Palm),
        _ => None,
    }
}

fn is_tree_trunk(id: TileId) -> bool {
    matches!(id.get(), 5 | 323)
}

fn average_light(light: [[f32; 3]; 4]) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for corner in light {
        for (total, channel) in sum.iter_mut().zip(corner) {
            *total += channel * 0.25;
        }
    }
    sum
}

fn shade_color(color: Color, light: [f32; 3]) -> Color {
    let channel =
        |value: u8, factor: f32| (f32::from(value) * factor).round().clamp(0.0, 255.0) as u8;
    Color::rgba(
        channel(color.r, light[0]),
        channel(color.g, light[1]),
        channel(color.b, light[2]),
        color.a,
    )
}

fn screen_i32(value: f32) -> i32 {
    if value.is_finite() {
        value.round().clamp(-1_000_000.0, 1_000_000.0) as i32
    } else {
        0
    }
}

fn fill_screen_circle(image: &mut RgbaImage, center: Vec2, radius: f32, color: Color) {
    if !center.x.is_finite()
        || !center.y.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || color.a == 0
    {
        return;
    }
    let radius = radius.min(10_000.0);
    let bounds = image.bounds();
    let min_x = ((center.x - radius).floor() as i32).max(bounds.x);
    let max_x = ((center.x + radius).ceil() as i32).min(bounds.right() as i32);
    let min_y = ((center.y - radius).floor() as i32).max(bounds.y);
    let max_y = ((center.y + radius).ceil() as i32).min(bounds.bottom() as i32);
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let r2 = radius * radius;
    for y in min_y..max_y {
        let dy = y as f32 + 0.5 - center.y;
        for x in min_x..max_x {
            let dx = x as f32 + 0.5 - center.x;
            if dx * dx + dy * dy <= r2 {
                image.blend_pixel(x, y, color);
            }
        }
    }
}

fn draw_screen_line(image: &mut RgbaImage, start: Vec2, end: Vec2, width: f32, color: Color) {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    if !dx.is_finite() || !dy.is_finite() || !width.is_finite() || width <= 0.0 {
        return;
    }
    let distance = (dx * dx + dy * dy).sqrt();
    let step = (width * 0.45).max(0.5);
    let steps = ((distance / step).ceil() as u32).clamp(1, 2048);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let point = Vec2::new(start.x + dx * t, start.y + dy * t);
        fill_screen_circle(image, point, width * 0.5, color);
    }
}

fn draw_tree_canopy(
    image: &mut RgbaImage,
    camera: &Camera2D,
    pos: IVec2,
    kind: TreeKind,
    light: [[f32; 3]; 4],
) {
    let scale = camera.effective_zoom();
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let top = camera.world_to_screen(Vec2::new(
        pos.x as f32 * TILE_SIZE_PX + TILE_SIZE_PX * 0.5,
        pos.y as f32 * TILE_SIZE_PX + 1.0,
    ));
    let lit = average_light(light);
    match kind {
        TreeKind::Vanilla => {
            let r = 9.0 * scale;
            let branch = shade_color(Color::rgba(92, 62, 36, 235), lit);
            draw_screen_line(
                image,
                Vec2::new(top.x, top.y + r * 0.25),
                Vec2::new(top.x - r * 0.85, top.y + r * 0.5),
                (2.2 * scale).max(1.0),
                branch,
            );
            draw_screen_line(
                image,
                Vec2::new(top.x, top.y + r * 0.25),
                Vec2::new(top.x + r * 0.85, top.y + r * 0.55),
                (2.2 * scale).max(1.0),
                branch,
            );
            let dark = shade_color(Color::rgba(22, 74, 34, 235), lit);
            let mid = shade_color(Color::rgba(44, 122, 48, 240), lit);
            let highlight = shade_color(Color::rgba(104, 180, 80, 220), lit);
            fill_screen_circle(image, Vec2::new(top.x, top.y - r * 0.15), r, dark);
            fill_screen_circle(
                image,
                Vec2::new(top.x - r * 0.55, top.y + r * 0.08),
                r * 0.58,
                mid,
            );
            fill_screen_circle(
                image,
                Vec2::new(top.x + r * 0.55, top.y + r * 0.05),
                r * 0.58,
                mid,
            );
            fill_screen_circle(image, Vec2::new(top.x, top.y - r * 0.3), r * 0.68, mid);
            fill_screen_circle(
                image,
                Vec2::new(top.x - r * 0.28, top.y - r * 0.38),
                r * 0.34,
                highlight,
            );
        }
        TreeKind::Palm => {
            let r = 10.5 * scale;
            let frond = shade_color(Color::rgba(40, 128, 58, 235), lit);
            let frond_light = shade_color(Color::rgba(102, 186, 78, 220), lit);
            let angles = [-2.65_f32, -2.15, -1.57, -0.99, -0.49];
            for angle in angles {
                let end = Vec2::new(
                    top.x + angle.cos() * r * 1.15,
                    top.y + angle.sin() * r * 1.05,
                );
                draw_screen_line(image, top, end, (r * 0.24).max(1.5), frond);
                let inner = Vec2::new(
                    top.x + angle.cos() * r * 0.55,
                    top.y + angle.sin() * r * 0.5,
                );
                draw_screen_line(image, inner, end, (r * 0.1).max(1.0), frond_light);
            }
            fill_screen_circle(
                image,
                top,
                (r * 0.28).max(1.0),
                shade_color(Color::rgba(84, 66, 34, 245), lit),
            );
        }
    }
}

fn positions(rect: Rect) -> impl Iterator<Item = IVec2> {
    (rect.y..rect.bottom() as i32)
        .flat_map(move |y| (rect.x..rect.right() as i32).map(move |x| IVec2::new(x, y)))
}

/// Render the camera viewport into a new image. Only sprites intersecting
/// the viewport can cause XNB reads, even though lighting uses a larger area.
pub fn render_world(
    world: &WorldTiles,
    header: &WorldHeader,
    mut camera: Camera2D,
    cache: &mut TextureCache,
) -> Result<RgbaImage> {
    let viewport = camera.viewport;
    if viewport.is_empty()
        || u64::from(viewport.width) * u64::from(viewport.height) > 64 * 1024 * 1024
        || !camera.zoom.is_finite()
        || camera.zoom <= 0.0
        || camera.zoom * 32.0 >= i32::MAX as f32
        || !camera.position.x.is_finite()
        || !camera.position.y.is_finite()
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "invalid camera or viewport (max 64 megapixels)",
        ));
    }
    camera.viewport = Rect::new(0, 0, viewport.width, viewport.height);
    let mut image = RgbaImage::new(viewport.width, viewport.height);
    let sky = sky_state(header);
    paint_backdrop(&mut image, &camera, sky);

    // The default air decay drops below the light threshold after 43 cells.
    let Some(bounds) = camera.visible_tile_bounds(44).intersection(world.bounds()) else {
        return Ok(image);
    };
    let lights = lighting(world, bounds, sky);
    if let Some(walls) = camera.visible_tile_bounds(1).intersection(world.bounds()) {
        for pos in positions(walls) {
            let cell = world.get(pos).unwrap();
            let Some(id) = cell.wall else { continue };
            let dest = destination(&camera, pos, 8.);
            if cell.has_coating(WALL_INVISIBLE) || !dest.intersects(image.bounds()) {
                continue;
            }
            let texture = cache.wall(id)?;
            let sprite = Sprite {
                tint: Color::rgb(190, 190, 190),
                light: corners(&lights, pos, cell.has_coating(WALL_ILLUMINANT)),
                ..Default::default()
            };
            image.blit_sprite_tinted(texture, wall_frame(world, pos), dest, sprite);
        }
    }
    let Some(visible) = camera.visible_tile_bounds(0).intersection(world.bounds()) else {
        return Ok(image);
    };
    let mut white = RgbaImage::new(1, 1);
    white.fill_gradient(Color::WHITE, Color::WHITE);
    for pos in positions(visible) {
        let cell = world.get(pos).unwrap();
        let dest = destination(&camera, pos, 0.);
        if !dest.intersects(image.bounds()) {
            continue;
        }
        if let Some(id) = cell
            .active
            .filter(|_| !cell.has_coating(coating::INVISIBLE))
        {
            let texture = cache.tile(id)?;
            let tile_light = corners(&lights, pos, cell.has_coating(coating::ILLUMINANT));
            let sprite = Sprite {
                tint: if cell.actuated {
                    Color::rgb(128, 128, 128)
                } else {
                    Color::WHITE
                },
                light: tile_light,
                clip: clip(cell.slope),
                ..Default::default()
            };
            image.blit_sprite_tinted(texture, tile_frame(world, pos, cell), dest, sprite);
            if let Some(kind) = tree_kind(cell) {
                let above = world
                    .get(IVec2::new(pos.x, pos.y - 1))
                    .and_then(|above| above.active);
                if !above.is_some_and(is_tree_trunk) {
                    // TextureCache currently exposes no named-image loader for
                    // Images/Tree_Tops_*.xnb; draw a built-in canopy instead.
                    draw_tree_canopy(&mut image, &camera, pos, kind, tile_light);
                }
            }
        }
        let liquid_light = corners(&lights, pos, false);
        draw_liquid(&mut image, dest, cell, liquid_light, &white);
    }
    Ok(image)
}

fn world_rect(camera: &Camera2D, pos: Vec2, size: Vec2) -> Option<Rect> {
    if !pos.x.is_finite()
        || !pos.y.is_finite()
        || !size.x.is_finite()
        || !size.y.is_finite()
        || size.x <= 0.0
        || size.y <= 0.0
        || !camera.position.x.is_finite()
        || !camera.position.y.is_finite()
    {
        return None;
    }
    let start = camera.world_to_screen(pos);
    let end = camera.world_to_screen(Vec2::new(pos.x + size.x, pos.y + size.y));
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() {
        return None;
    }
    let x0 = screen_i32(start.x.min(end.x));
    let y0 = screen_i32(start.y.min(end.y));
    let x1 = screen_i32(start.x.max(end.x));
    let y1 = screen_i32(start.y.max(end.y));
    let width = (i64::from(x1) - i64::from(x0)).max(0) as u32;
    let height = (i64::from(y1) - i64::from(y0)).max(0) as u32;
    (width > 0 && height > 0).then(|| Rect::new(x0, y0, width, height))
}

fn stroke_rect(image: &mut RgbaImage, rect: Rect, thickness: u32, color: Color) {
    if rect.is_empty() || thickness == 0 {
        return;
    }
    let t = thickness.min(rect.width).min(rect.height);
    image.fill_rect(Rect::new(rect.x, rect.y, rect.width, t), color);
    image.fill_rect(
        Rect::new(rect.x, (rect.bottom() - i64::from(t)) as i32, rect.width, t),
        color,
    );
    image.fill_rect(Rect::new(rect.x, rect.y, t, rect.height), color);
    image.fill_rect(
        Rect::new((rect.right() - i64::from(t)) as i32, rect.y, t, rect.height),
        color,
    );
}

fn draw_actor(image: &mut RgbaImage, camera: &Camera2D, actor: &RenderActor) {
    let Some(rect) = world_rect(camera, actor.pos, actor.size) else {
        return;
    };
    image.fill_rect(rect, actor.color);
    if actor.is_player {
        let border = if actor.color.r as u16 + actor.color.g as u16 + actor.color.b as u16 > 420 {
            Color::rgba(18, 20, 28, 235)
        } else {
            Color::rgba(240, 246, 255, 220)
        };
        stroke_rect(image, rect, 1, border);
    } else {
        stroke_rect(image, rect, 1, Color::rgba(10, 12, 16, 160));
    }
    let marker_w = (rect.width / 5).clamp(2, 6);
    let marker_h = (rect.height / 4).clamp(2, 6);
    let pad = (rect.width as i32 / 8).max(1);
    let eye_y = rect.y + (rect.height as i32 / 5).max(1);
    let eye_x = if actor.facing_right {
        rect.x + rect.width as i32 - pad - marker_w as i32
    } else {
        rect.x + pad
    };
    image.fill_rect(
        Rect::new(eye_x, eye_y, marker_w, marker_h),
        Color::rgba(242, 248, 255, 235),
    );
    if let Some(hp) = actor.hp_ratio {
        let ratio = if hp.is_finite() {
            hp.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if ratio < 0.999 {
            let bar_w = rect.width.clamp(18, 120);
            let bar_h = 3;
            let bar_x = rect.x + (rect.width as i32 - bar_w as i32) / 2;
            let bar_y = rect.y - (bar_h as i32 + 2);
            image.fill_rect(
                Rect::new(bar_x - 1, bar_y - 1, bar_w + 2, bar_h + 2),
                Color::rgba(8, 8, 12, 210),
            );
            image.fill_rect(
                Rect::new(bar_x, bar_y, bar_w, bar_h),
                Color::rgba(52, 18, 20, 255),
            );
            let fill = (bar_w as f32 * ratio).round() as u32;
            if fill > 0 {
                let fill_color = if ratio >= 0.5 {
                    Color::rgb(82, 204, 92)
                } else if ratio >= 0.25 {
                    Color::rgb(232, 176, 48)
                } else {
                    Color::rgb(224, 64, 64)
                };
                image.fill_rect(Rect::new(bar_x, bar_y, fill, bar_h), fill_color);
            }
        }
    }
}

fn draw_projectile(image: &mut RgbaImage, camera: &Camera2D, projectile: &RenderProjectile) {
    if !projectile.pos.x.is_finite()
        || !projectile.pos.y.is_finite()
        || !projectile.radius.is_finite()
        || projectile.radius <= 0.0
    {
        return;
    }
    let center = camera.world_to_screen(projectile.pos);
    let radius = projectile.radius * camera.effective_zoom();
    if !center.x.is_finite() || !center.y.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let glow = Color::rgba(
        projectile.color.r,
        projectile.color.g,
        projectile.color.b,
        110,
    );
    fill_screen_circle(image, center, radius * 1.35, glow);
    fill_screen_circle(image, center, radius, projectile.color);
    let core = Color::rgba(
        projectile.color.r.saturating_add(70),
        projectile.color.g.saturating_add(70),
        projectile.color.b.saturating_add(70),
        235,
    );
    fill_screen_circle(image, center, radius * 0.42, core);
}

fn draw_hud(image: &mut RgbaImage, hud: &RenderHud) {
    let width = image.width as i32;
    // Top-left hotbar.
    let slots = hud.hotbar_slots.min(20);
    let slot_size = 20_i32;
    let gap = 3_i32;
    for index in 0..slots {
        let x = 6 + index as i32 * (slot_size + gap);
        let y = 6;
        let selected = index == hud.hotbar_selected;
        let rect = Rect::new(x, y, slot_size as u32, slot_size as u32);
        image.fill_rect(rect, Color::rgba(18, 22, 32, 185));
        if selected {
            stroke_rect(image, rect, 2, Color::rgba(255, 208, 82, 245));
            image.fill_rect(
                Rect::new(x + 4, y + 4, (slot_size - 8) as u32, (slot_size - 8) as u32),
                Color::rgba(86, 74, 42, 180),
            );
        } else {
            stroke_rect(image, rect, 1, Color::rgba(112, 124, 148, 210));
        }
    }
    // Top-right life and mana bars.
    let bar_w = width.saturating_div(4).clamp(48, 160) as u32;
    let bar_h = 10_u32;
    let bar_x = (width - 8 - bar_w as i32).max(6);
    let draw_bar = |image: &mut RgbaImage, y: i32, value: i32, max: i32, color: Color| {
        let rect = Rect::new(bar_x, y, bar_w, bar_h);
        image.fill_rect(
            Rect::new(bar_x - 2, y - 2, bar_w + 4, bar_h + 4),
            Color::rgba(8, 10, 16, 205),
        );
        image.fill_rect(rect, Color::rgba(42, 24, 30, 235));
        let ratio = if max > 0 {
            (value.max(0) as f32 / max as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill = (bar_w as f32 * ratio).round() as u32;
        if fill > 0 {
            image.fill_rect(Rect::new(bar_x, y, fill, bar_h), color);
        }
    };
    draw_bar(image, 8, hud.life, hud.max_life, Color::rgb(224, 58, 66));
    draw_bar(image, 26, hud.mana, hud.max_mana, Color::rgb(56, 120, 232));
}

/// Composite actors, projectiles, and optional HUD over an existing image.
pub fn render_overlay(image: &mut RgbaImage, camera: &Camera2D, overlay: &SceneOverlay) {
    for actor in &overlay.actors {
        draw_actor(image, camera, actor);
    }
    for projectile in &overlay.projectiles {
        draw_projectile(image, camera, projectile);
    }
    if let Some(hud) = &overlay.hud {
        draw_hud(image, hud);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_core::TileId;
    use tr_sim::lighting::{LAVA_LIGHT, TORCH_LIGHT};

    #[test]
    fn sky_clock_emitters_and_blocking() {
        let header = WorldHeader {
            daytime: true,
            time: 27000.,
            surface: 3.,
            rock_layer: 5.,
            height: 1200,
            ..Default::default()
        };
        let sky = sky_state(&header);
        assert_eq!((sky.time, sky.surface_y, sky.rock_y), (0.5, 48., 80.));
        let mut world = WorldTiles::new(12, 1);
        world.set_tile(IVec2::new(0, 0), TileId::new(4).unwrap());
        world.set_tile(IVec2::new(2, 0), TileId::new(1).unwrap());
        world.set_liquid(IVec2::new(11, 0), LiquidKind::Lava, 255);
        let grid = lighting(
            &world,
            world.bounds(),
            SkyState {
                surface_y: 0.,
                ..sky
            },
        );
        assert_eq!(grid.sample(IVec2::new(0, 0)), TORCH_LIGHT);
        let lava = grid.sample(IVec2::new(11, 0)).channels();
        assert_eq!(lava[..2], LAVA_LIGHT.0[..2]);
        // Blue from the torch crosses ten air cells and one solid.
        let cfg = LightConfig::default();
        let blue = TORCH_LIGHT.0[2] * cfg.air_decay.powi(10) * cfg.solid_decay;
        assert!(blue > LAVA_LIGHT.0[2] && (lava[2] - blue).abs() < 1e-6);
        assert!(grid.sample(IVec2::new(2, 0)).0[0] < grid.sample(IVec2::new(1, 0)).0[0]);
        let grid = lighting(&world, world.bounds(), sky);
        assert!(grid.sample(IVec2::new(7, 0)).0[2] > 0.7);
    }

    #[test]
    fn visible_liquid_uses_bottom_rows_without_loading_offscreen_tiles() {
        let mut world = WorldTiles::new(4, 1);
        world.set_tile(IVec2::new(3, 0), TileId::new(4).unwrap());
        let mut cache = TextureCache::new("unused");
        let header = WorldHeader {
            height: 1200,
            ..Default::default()
        };
        let camera = Camera2D::new(Vec2::new(8., 8.), 1., Rect::new(100, 80, 16, 16));
        let dry = render_world(&world, &header, camera, &mut cache).unwrap();
        let mut colors = Vec::new();
        for kind in LiquidKind::ACTIVE {
            world.set_liquid(IVec2::new(0, 0), kind, 127);
            let wet = render_world(&world, &header, camera, &mut cache).unwrap();
            let mid = 8 * 16 * 4;
            assert_eq!(wet.pixels[..mid], dry.pixels[..mid]);
            assert_ne!(wet.pixels[mid..], dry.pixels[mid..]);
            let color = &wet.pixels[mid..mid + 4];
            assert!(!colors.contains(&color.to_vec()));
            colors.push(color.to_vec());
        }
        assert_eq!(cache.counts(), (0, 0));
    }

    #[test]
    fn liquid_partial_fill_alpha_blends_over_backdrop() {
        let mut world = WorldTiles::new(2, 1);
        let day_header = WorldHeader {
            daytime: true,
            time: 27000.,
            surface: 100.,
            rock_layer: 200.,
            height: 1200,
            ..Default::default()
        };
        let mut night_header = day_header.clone();
        night_header.daytime = false;
        night_header.time = 16200.;
        let camera = Camera2D::new(Vec2::new(8., 8.), 1., Rect::new(0, 0, 16, 16));
        let mut cache = TextureCache::new("unused");
        let day_dry = render_world(&world, &day_header, camera, &mut cache).unwrap();
        let night_dry = render_world(&world, &night_header, camera, &mut cache).unwrap();
        assert_ne!(day_dry.pixels[..16 * 4], night_dry.pixels[..16 * 4]);

        world.set_liquid(IVec2::new(0, 0), LiquidKind::Water, 128);
        let day_wet = render_world(&world, &day_header, camera, &mut cache).unwrap();
        let night_wet = render_world(&world, &night_header, camera, &mut cache).unwrap();
        let mid = 8 * 16 * 4;
        assert_eq!(day_wet.pixels[..mid], day_dry.pixels[..mid]);
        assert_eq!(night_wet.pixels[..mid], night_dry.pixels[..mid]);
        assert_ne!(day_wet.pixels[mid..], day_dry.pixels[mid..]);
        // Because water is translucent, its lit color still depends on the
        // different sky backgrounds behind it.
        assert_ne!(day_wet.pixels[mid..mid + 4], night_wet.pixels[mid..mid + 4]);
        let raw = liquid_color(LiquidKind::Water).to_rgba8();
        assert_ne!(day_wet.pixels[mid..mid + 4], raw);

        world.set_liquid(IVec2::new(0, 0), LiquidKind::Water, 255);
        let full = render_world(&world, &day_header, camera, &mut cache).unwrap();
        let first_changed = full
            .pixels
            .chunks_exact(4)
            .zip(day_dry.pixels.chunks_exact(4))
            .position(|(a, b)| a != b)
            .unwrap();
        assert_eq!(first_changed, 0);
        assert_eq!(cache.counts(), (0, 0));
    }

    #[test]
    fn depth_backdrop_tints_underground_and_underworld() {
        let camera = Camera2D::new(Vec2::new(8., 64.), 1., Rect::new(0, 0, 16, 128));
        let sky = SkyState {
            surface_y: 16.,
            rock_y: 40.,
            underworld_y: 72.,
            ..SkyState::default()
        };
        let mut image = RgbaImage::new(16, 128);
        paint_backdrop(&mut image, &camera, sky);
        let pixel = |y: usize| {
            let i = (y * 16) * 4;
            [
                image.pixels[i],
                image.pixels[i + 1],
                image.pixels[i + 2],
                image.pixels[i + 3],
            ]
        };
        let sky_pixel = pixel(4);
        let dirt = pixel(34);
        let stone = pixel(58);
        let underworld = pixel(104);
        assert_ne!(sky_pixel, dirt);
        assert_ne!(dirt, stone);
        assert_ne!(stone, underworld);
        // The deepest band carries a warm glow.
        assert!(u32::from(underworld[0]) > u32::from(underworld[2]));
        assert_eq!(image.pixels[..16 * 4], pixel(4).repeat(16));
    }

    #[test]
    fn overlay_draws_actors_health_projectiles_and_hud() {
        let mut image = RgbaImage::new(96, 72);
        image.fill_gradient(Color::BLACK, Color::BLACK);
        let camera = Camera2D::new(Vec2::ZERO, 1., Rect::new(0, 0, 96, 72));
        let overlay = SceneOverlay {
            actors: vec![RenderActor {
                pos: Vec2::new(-8., -8.),
                size: Vec2::new(16., 16.),
                color: Color::rgb(200, 40, 40),
                hp_ratio: Some(0.5),
                facing_right: true,
                is_player: true,
            }],
            projectiles: vec![RenderProjectile {
                pos: Vec2::new(20., 20.),
                radius: 4.,
                color: Color::rgb(80, 220, 240),
            }],
            hud: Some(RenderHud {
                life: 50,
                max_life: 100,
                mana: 25,
                max_mana: 50,
                hotbar_selected: 1,
                hotbar_slots: 4,
            }),
        };
        render_overlay(&mut image, &camera, &overlay);
        let pixel = |x: usize, y: usize| {
            let i = (y * 96 + x) * 4;
            [
                image.pixels[i],
                image.pixels[i + 1],
                image.pixels[i + 2],
                image.pixels[i + 3],
            ]
        };
        // Actor body around the camera center (48, 36).
        assert_eq!(pixel(48, 38), [200, 40, 40, 255]);
        // Damaged health bar above the actor.
        let bar_y = 36 - 8 - 5;
        let bg = pixel(52, bar_y);
        let filled = pixel(41, bar_y);
        assert_ne!(bg, [0, 0, 0, 255]);
        assert_ne!(filled, bg);
        assert!(filled[1] > filled[0]);
        // Projectile core at world (20, 20) -> screen (68, 56).
        let projectile = pixel(68, 56);
        assert!(projectile[2] > 150, "projectile pixel: {projectile:?}");
        // Top-left hotbar slots and top-right life bar are non-empty.
        assert_ne!(pixel(10, 10), [0, 0, 0, 255]);
        assert_ne!(pixel(80, 12), [0, 0, 0, 255]);
    }
}
