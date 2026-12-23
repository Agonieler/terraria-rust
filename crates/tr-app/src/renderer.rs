//! Headless, read-only rendering of a tile snapshot.

use crate::texture_cache::TextureCache;
use crate::world_bridge::{WALL_ILLUMINANT, WALL_INVISIBLE};
use std::io::{Error, ErrorKind, Result};
use tr_core::{Color, IVec2, Rect, Vec2};
use tr_format::world::WorldHeader;
use tr_render::{
    Camera2D, SkyState, TILE_SIZE_PX, TileSlope,
    software::{Clip, RgbaImage, Sprite},
};
use tr_sim::framing::{vanilla_tile_frame, vanilla_wall_frame};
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
        let light = DefaultLightEmitter.tile_light(cell);
        let Some(id) = cell.active else { return light };
        // Merge emissive tiles independently with liquid in the same cell.
        let rgb = match id.get() {
            22 => [0.28, 0.13, 0.46],
            37 | 58 => [0.72, 0.27, 0.09],
            70..=72 => [0.16, 0.36, 0.67],
            204 => [0.53, 0.14, 0.12],
            211 => [0.20, 0.55, 0.15],
            _ => return light,
        };
        light.max_merge(RgbLight::new(rgb))
    }

    fn blocks_light(&self, cell: &TileCell) -> bool {
        DefaultLightEmitter.blocks_light(cell)
            && !cell.active.is_some_and(|id| {
                matches!(
                    id.get(),
                    3 | 5 | 19 | 20 | 24 | 27 | 28 | 32 | 51 | 52 | 61 | 62 | 71..=74
                    | 82..=84 | 110 | 113 | 115 | 165 | 184..=187 | 201 | 205 | 227 | 233
                    | 314 | 323 | 583..=589 | 596 | 616 | 634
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
        underworld_y: header.height.saturating_sub(200) as f32 * TILE_SIZE_PX,
        ..SkyState::default()
    }
}

fn lighting(world: &WorldTiles, bounds: Rect, sky: SkyState) -> LightGrid {
    let origin = IVec2::new(bounds.x, bounds.y);
    let mut lights = LightGrid::new(origin, bounds.width, bounds.height);
    let elevation = sky.arc_position().y;
    let sunlight = if sky.day_time {
        let day = (elevation * 1.7).min(1.0);
        RgbLight::new([0.78 + day * 0.22, 0.51 + day * 0.49, 0.40 + day * 0.60])
    } else {
        RgbLight::new([0.20, 0.25, 0.42]).scale(0.65 + elevation * 0.35)
    };
    // Seed direct sky from the top of each column, including the first
    // exposed surface. A roof outside the light window still casts a shadow.
    let surface = (sky.surface_y / TILE_SIZE_PX) as i32;
    if bounds.y < surface {
        for x in bounds.x..bounds.right() as i32 {
            for y in 0..surface.min(bounds.bottom() as i32) {
                let pos = IVec2::new(x, y);
                let Some(cell) = world.get(pos) else { break };
                if cell.wall.is_some() && !cell.has_coating(WALL_INVISIBLE) {
                    break;
                }
                if y >= bounds.y {
                    lights.add_dynamic_light(pos, sunlight);
                }
                if WorldEmitter.blocks_light(cell) || cell.liquid_amount > 0 {
                    break;
                }
            }
        }
    }
    // Sky was seeded above, so only propagate RGB and local sources here.
    lights.compute(
        world,
        &WorldEmitter,
        RgbLight::BLACK,
        0,
        &LightConfig::default(),
    );
    lights
}

// A saved world has no player light. Give open passages a little more
// ambient light than buried rock, without turning ordinary ore into light
// sources. Do this after propagation so ambient light cannot leak through
// walls or affect the hue of fully lit surfaces.
fn expose_preview(world: &WorldTiles, lights: &mut LightGrid) {
    let bounds = Rect::new(
        lights.origin.x,
        lights.origin.y,
        lights.width,
        lights.height,
    );
    for (pos, light) in positions(bounds).zip(&mut lights.values) {
        let open = !WorldEmitter.blocks_light(world.get(pos).unwrap());
        let ambient = if open {
            [0.42, 0.44, 0.51]
        } else {
            [0.25, 0.27, 0.32]
        };
        for (channel, base) in light.0.iter_mut().zip(ambient) {
            *channel += base * (1. - *channel).powi(2);
        }
    }
}

fn corners(lights: &LightGrid, pos: IVec2, fullbright: bool) -> [[f32; 3]; 4] {
    if fullbright {
        return [[1.; 3]; 4];
    }
    // Both sides of a shared vertex use exactly the same four samples.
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
        value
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

// Only absent optional sheets fall back. Surface I/O and decode errors
// through render_world just like those for the required tile sheets.
fn optional(result: Result<&RgbaImage>) -> Result<Option<&RgbaImage>> {
    match result {
        Ok(texture) => Ok(Some(texture)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LiquidPatch {
    kind: LiquidKind,
    amount: u8,
    surface: bool,
}

fn liquid_patch(world: &WorldTiles, pos: IVec2) -> Option<LiquidPatch> {
    let cell = world.get(pos)?;
    let wet = |dx, dy| {
        world
            .get(IVec2::new(pos.x + dx, pos.y + dy))
            .filter(|c| c.liquid_amount > 0 && c.liquid_kind.is_liquid())
    };
    let above = wet(0, -1);
    if cell.liquid_amount > 0 {
        return Some(LiquidPatch {
            kind: cell.liquid_kind,
            amount: cell.liquid_amount,
            surface: !above.is_some_and(|c| c.liquid_kind == cell.liquid_kind),
        });
    }
    // A sloped shore can have an empty liquid field even when submerged.
    // Extend the neighboring pool under the cutout before drawing terrain.
    if cell.active.is_none() || cell.slope == Slope::Full {
        return None;
    }
    if matches!(
        cell.slope,
        Slope::BottomLeft | Slope::BottomRight | Slope::HalfBrick
    ) && let Some(c) = above
    {
        return Some(LiquidPatch {
            kind: c.liquid_kind,
            amount: 255,
            surface: false,
        });
    }
    let dx = match cell.slope {
        Slope::BottomLeft | Slope::TopLeft => 1,
        Slope::HalfBrick if wet(1, 0).is_some() => 1,
        _ => -1,
    };
    let side = wet(dx, 0)?;
    Some(LiquidPatch {
        kind: side.liquid_kind,
        amount: side.liquid_amount,
        surface: !wet(dx, -1).is_some_and(|c| c.liquid_kind == side.liquid_kind),
    })
}

fn draw_liquid(
    image: &mut RgbaImage,
    cache: &mut TextureCache,
    dest: Rect,
    patch: LiquidPatch,
    mut light: [[f32; 3]; 4],
    phase: i32,
) -> Result<()> {
    let LiquidPatch {
        kind,
        amount,
        surface,
    } = patch;
    let id = match kind {
        LiquidKind::None => return Ok(()),
        LiquidKind::Water => 0,
        LiquidKind::Lava => 1,
        LiquidKind::Honey => 11,
        LiquidKind::Shimmer => 14,
    };
    if amount == 0 || dest.is_empty() {
        return Ok(());
    }
    let fraction = f32::from(amount) / 255.0;
    let height = ((dest.height as f32 * fraction).round() as u32).clamp(1, dest.height);
    let liquid = Rect::new(
        dest.x,
        (dest.bottom() - i64::from(height)) as i32,
        dest.width,
        height,
    );
    for i in 0..2 {
        for channel in 0..3 {
            let bottom = light[3 - i][channel];
            light[i][channel] = bottom + (light[i][channel] - bottom) * fraction;
        }
    }
    let color = liquid_color(kind);
    let Some(texture) = optional(cache.liquid(id))? else {
        static WHITE: std::sync::LazyLock<RgbaImage> = std::sync::LazyLock::new(|| RgbaImage {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        });
        image.blit_sprite_tinted(
            &WHITE,
            WHITE.bounds(),
            liquid,
            Sprite {
                light,
                tint: color,
                ..Default::default()
            },
        );
        return Ok(());
    };
    // Water and shimmer have 17 horizontal wave frames. The lower half of
    // Liquid_14 is a separate intensity mask for its luminous crest.
    let x = if texture.width >= 306 {
        phase.rem_euclid(17) * 18
    } else {
        0
    };
    let shimmer = id == 14;
    let tint = if shimmer {
        color
    } else {
        Color::rgba(255, 255, 255, color.a)
    };
    // Clip the filled portion instead of compressing the crest. Submerged
    // cells only sample the body, avoiding stripes in deep water.
    let rows = (16. * fraction).ceil() as u32;
    let src = if surface {
        Rect::new(x, 0, 16, rows)
    } else {
        Rect::new(x, 8, 16, 8)
    };
    image.blit_sprite_tinted(
        texture,
        src,
        liquid,
        Sprite {
            light,
            tint,
            ..Default::default()
        },
    );
    if shimmer && surface && texture.height >= 52 {
        image.blit_sprite_tinted(
            texture,
            Rect::new(x, 36, 16, rows),
            liquid,
            Sprite {
                tint: Color::rgba(255, 235, 255, 170),
                ..Default::default()
            },
        );
    }
    Ok(())
}

// Base colors are also used for incomplete Content trees.
fn paint_backdrop(image: &mut RgbaImage, camera: &Camera2D, sky: SkyState) {
    let gradient = sky.sky_gradient();
    image.fill_gradient(gradient.top, gradient.bottom);
    for (depth, color) in [
        (sky.surface_y, Color::rgb(29, 21, 18)),
        (sky.rock_y, Color::rgb(14, 15, 20)),
        (sky.underworld_y, Color::rgb(56, 22, 12)),
    ] {
        let y = camera.world_to_screen(Vec2::new(0., depth)).y.round() as u32;
        if y < image.height {
            image.fill_rect(Rect::new(0, y as i32, image.width, image.height - y), color);
        }
    }
}

fn draw_sky(
    image: &mut RgbaImage,
    camera: &Camera2D,
    header: &WorldHeader,
    sky: SkyState,
    cache: &mut TextureCache,
) -> Result<()> {
    let width = image.width as f32;
    let height = image.height as f32;
    let ground = header.spawn[1] as f32 * TILE_SIZE_PX;
    let altitude = (ground - camera.position.y) * camera.zoom;
    let scale = (height / 900.).clamp(0.5, 2.);
    let arc = sky.arc_position();
    let daylight = (arc.y * 1.7).min(1.);
    let tint = if sky.day_time {
        Color::rgb(
            255,
            (168. + 87. * daylight) as u8,
            (135. + 120. * daylight) as u8,
        )
    } else {
        Color::rgb(56, 68, 115)
    };
    if sky.day_time {
        if let Some(gradient) = optional(cache.background(0))? {
            let start = gradient.height / 4;
            image.blit_sprite_tinted(
                gradient,
                Rect::new(0, start as i32, gradient.width, gradient.height - start),
                image.bounds(),
                Sprite {
                    tint: Color::rgba(255, 255, 255, (daylight * 155.) as u8),
                    ..Default::default()
                },
            );
        }
        if let Some(sun) = optional(cache.sun())? {
            let size = (sun.width as f32 * scale * 1.3).round() as u32;
            let x = width * arc.x - size as f32 * 0.5;
            let y = height * (0.51 - 0.45 * arc.y) - size as f32 * 0.5;
            image.blit_sprite_tinted(
                sun,
                sun.bounds(),
                Rect::new(x.round() as i32, y.round() as i32, size, size),
                Sprite::default(),
            );
        }
    }

    for (id, x, y, speed) in [
        (0, 0.02, 0.14, 0.04),
        (1, 0.44, 0.05, 0.07),
        (2, 0.69, 0.21, 0.05),
        (3, 0.90, 0.10, 0.08),
    ] {
        let Some(cloud) = optional(cache.cloud(id))? else {
            continue;
        };
        let w = cloud.width as f32 * scale;
        let h = cloud.height as f32 * scale;
        let scroll = (header.time as f32 * header.wind_speed - camera.position.x) * speed;
        let left = (x * width + scroll + w).rem_euclid(width + w) - w;
        let top = y * height + altitude * speed;
        let dest = Rect::new(
            left.round() as i32,
            top.round() as i32,
            w.round() as u32,
            h.round() as u32,
        );
        image.blit_sprite_tinted(
            cloud,
            cloud.bounds(),
            dest,
            Sprite {
                tint,
                ..Default::default()
            },
        );
    }

    // Anchor the horizon to the spawn elevation, independent of local
    // hill heights. Round the repeat period once to avoid vertical seams.
    for (id, horizon, scroll) in [
        (93, 0.24, 0.07),
        (7, 0.33, 0.12),
        (8, 0.43, 0.18),
        (55, 0.50, 0.27),
    ] {
        let Some(layer) = optional(cache.background(id))? else {
            continue;
        };
        let w = (layer.width as f32 * scale).round().max(1.) as i32;
        let h = (layer.height as f32 * scale).round().max(1.) as u32;
        let mut x = -((camera.position.x * scroll).round() as i32).rem_euclid(w);
        let y = screen_i32(height * horizon + altitude * scroll);
        let sprite = Sprite {
            tint,
            ..Default::default()
        };
        while x < image.width as i32 {
            let dest = Rect::new(x, y, w as u32, h);
            image.blit_sprite_tinted(layer, layer.bounds(), dest, sprite);
            if dest.bottom() < i64::from(image.height) {
                let bottom = dest.bottom() as i32;
                let tail = Rect::new(x, bottom, w as u32, (image.height as i32 - bottom) as u32);
                let src = Rect::new(0, layer.height as i32 - 1, layer.width, 1);
                image.blit_sprite_tinted(layer, src, tail, sprite);
            }
            x += w;
        }
    }
    Ok(())
}

// Sheets 1 and 4 are single-row transition strips. Sheets 2 and 3
// repeat in both axes. Align each 16px patch to the same light vertices
// as the terrain above it, including at fractional camera zooms.
fn depth_frame(sky: SkyState, pos: IVec2) -> Option<(u16, i32)> {
    let surface = (sky.surface_y / TILE_SIZE_PX) as i32;
    let rock = (sky.rock_y / TILE_SIZE_PX) as i32;
    let hell = (sky.underworld_y / TILE_SIZE_PX) as i32;
    let y = pos.y;
    if y < surface {
        None
    } else if y >= hell {
        Some((5, y - hell))
    } else if y >= rock {
        Some(if y == rock { (4, 0) } else { (3, y - rock - 1) })
    } else if y == surface {
        Some((1, 0))
    } else {
        Some((2, y - surface - 1))
    }
}

fn draw_backgrounds(
    image: &mut RgbaImage,
    camera: &Camera2D,
    cache: &mut TextureCache,
    sky: SkyState,
    lights: &LightGrid,
    visible: Rect,
) -> Result<()> {
    for pos in positions(visible) {
        let Some((id, row)) = depth_frame(sky, pos) else {
            continue;
        };
        let dest = destination(camera, pos, 0.);
        if !dest.intersects(image.bounds()) {
            continue;
        }
        let Some(tex) = optional(cache.background(id))? else {
            continue;
        };
        let sx = pos.x.rem_euclid((tex.width / 16).max(1) as i32) * 16;
        let sy = row.rem_euclid((tex.height / 16).max(1) as i32) * 16;
        let mut light = corners(lights, pos, false);
        if id == 5 {
            for c in &mut light {
                for (channel, min) in c.iter_mut().zip([0.75, 0.45, 0.3]) {
                    *channel = channel.max(min);
                }
            }
        }
        image.blit_sprite_tinted(
            tex,
            Rect::new(sx, sy, 16, 16),
            dest,
            Sprite {
                light,
                ..Default::default()
            },
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    src: Rect,
    dx: i32,
    dy: i32,
}

impl Frame {
    fn new(src: Rect, dx: i32, dy: i32) -> Self {
        Self { src, dx, dy }
    }

    fn destination(self, camera: &Camera2D, pos: IVec2) -> Option<Rect> {
        world_rect(
            camera,
            Vec2::new(
                pos.x as f32 * TILE_SIZE_PX + self.dx as f32,
                pos.y as f32 * TILE_SIZE_PX + self.dy as f32,
            ),
            Vec2::new(self.src.width as f32, self.src.height as f32),
        )
        .filter(|dest| dest.intersects(camera.viewport))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TreeStyle {
    sheet: u16,
    // Horizontal bank in Tiles_5 or vertical bank in Tiles_323.
    trunk: i32,
    // Color group within the palm and hallow foliage sheets.
    group: i32,
}

fn tree_style(
    world: &WorldTiles,
    header: &WorldHeader,
    pos: IVec2,
    cell: &TileCell,
    id: u16,
) -> Option<TreeStyle> {
    let fixed = |sheet| {
        Some(TreeStyle {
            sheet,
            trunk: 0,
            group: 0,
        })
    };
    match id {
        5 | 323 => {}
        583..=589 => return fixed(22 + id - 583),
        596 => return fixed(29),
        616 => return fixed(30),
        634 => return fixed(31),
        _ => return None,
    }

    // Side roots, bare stubs and leafy branches live one column away
    // from the trunk. All three must follow the same soil and region.
    let dx = match (id, cell.frame_x, cell.frame_y) {
        (5, 44, 132..) | (5, 66, 0..=44) => 1,
        (5, 22, 132..=176) | (5, 66, 198..) | (5, 88, 66..=110) => -1,
        _ => 0,
    };
    let x = pos.x + dx;
    let soil = (pos.y + 1..world.height() as i32)
        .map(|y| {
            world
                .get(IVec2::new(x, y))
                .and_then(|c| c.active)
                .map(|tile| tile.get())
        })
        .find(|&tile| tile != Some(id))
        .flatten();

    if id == 323 {
        let group = match soil {
            Some(234) => 1, // crimsand
            Some(116) => 2, // pearlsand
            Some(112) => 3, // ebonsand
            _ => 0,
        };
        let inland = x >= 380 && x < header.width.saturating_sub(380);
        return Some(TreeStyle {
            sheet: if inland { 21 } else { 15 },
            trunk: group + if inland { 4 } else { 0 },
            group,
        });
    }
    let (sheet, trunk) = match soil {
        Some(23) => (1, 1),
        Some(60) => (2, 2),
        Some(109) => (3, 3),
        Some(147 | 161) => (4, 4),
        Some(199) => (5, 5),
        Some(70) => (14, 7),
        _ => {
            let region = header.tree_x.partition_point(|&boundary| x >= boundary);
            let style = header
                .tree_tops
                .get(region)
                .copied()
                .unwrap_or(header.tree_styles[region]);
            return fixed(match style {
                1..=5 => 5 + style as u16,
                _ => 0,
            });
        }
    };
    Some(TreeStyle {
        sheet,
        trunk,
        group: if sheet == 3 { x.rem_euclid(3) } else { 0 },
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Foliage {
    Top(u16),
    Branch(u16),
}

fn foliage(tree: TreeStyle, x: i16, y: i16) -> Option<(Foliage, Frame)> {
    let style = tree.sheet;
    if matches!(style, 15 | 21) {
        if !matches!(x, 88 | 110 | 132) {
            return None;
        }
        let v = i32::from((x - 88) / 22);
        let (stride, height, anchor) = if style == 15 {
            (82, 80, 40)
        } else {
            (116, 96, 56)
        };
        let src = Rect::new(
            v * stride,
            tree.group * (height + 2),
            (stride - 2) as u32,
            height as u32,
        );
        return Some((
            Foliage::Top(style),
            Frame::new(src, i32::from(y) + 8 - anchor, 16 - height),
        ));
    }

    // The marker's row selects the variant, even on paired branches.
    if !matches!(y, 198 | 220 | 242) {
        return None;
    }
    let v = i32::from((y - 198) / 22);
    match x {
        22 => {
            // Measure the anchor at the neck of the sprite. Atlas padding
            // is not symmetric on the wide flowering and jungle tops.
            let (stride, height, anchor) = match style {
                2 => (116, 96, 56),
                3 => (82, 140, 40),
                29 | 30 => (120, 96, 60),
                22..=28 | 31 => (118, 96, 58),
                _ => (82, 80, 40),
            };
            let src = Rect::new(
                (v + tree.group * 3) * stride,
                0,
                (stride - 2) as u32,
                height as u32,
            );
            Some((
                Foliage::Top(style),
                Frame::new(src, 8 - anchor, 16 - height),
            ))
        }
        44 | 66 => {
            let (sx, dx) = if x == 44 { (0, -24) } else { (42, 0) };
            let src = Rect::new(sx, (v + tree.group * 3) * 42, 40, 40);
            Some((Foliage::Branch(style), Frame::new(src, dx, -12)))
        }
        _ => None,
    }
}

// Unlike ordinary saved frames, minecart tracks store a pair of track
// indices (front and optional crossing). Sloped segments have an extra
// piece below their low end to fill the join to the next tile.
fn track_frame(index: i16) -> Frame {
    let (col, row) = match index {
        0..=3 => (i32::from(index), 0),
        4 | 5 => (i32::from(index) - 4, 2),
        6 | 7 => (i32::from(index) - 6, 1),
        8 | 9 => (i32::from(index) - 8, 3),
        10..=13 => (i32::from(index) - 6, 0),
        20..=23 => (i32::from(index) - 18, 1),
        _ => (1, 0),
    };
    Frame::new(Rect::new(col * 18, row * 18, 16, 16), 0, 0)
}

fn tile_frame(
    world: &WorldTiles,
    pos: IVec2,
    cell: &TileCell,
    id: u16,
    tree: Option<TreeStyle>,
) -> Frame {
    let (fx, fy) = if (cell.frame_x, cell.frame_y) == (-1, -1) {
        vanilla_tile_frame(world, pos)
    } else {
        (cell.frame_x, cell.frame_y)
    };
    let (mut x, mut y) = (i32::from(fx.max(0)), i32::from(fy.max(0)));
    if let Some(tree) = tree {
        // Palm frame_y is signed horizontal lean in world pixels.
        let dx = if id == 323 {
            y = tree.trunk * 22;
            i32::from(fy) - 2
        } else {
            x += tree.trunk * 176;
            -2
        };
        return Frame::new(Rect::new(x, y, 20, 20), dx, 0);
    }
    let (w, h, dx, dy) = match id {
        3 | 24 | 61 | 71 | 82..=84 | 110 | 201 => (16, 20, 0, -2),
        73 | 74 | 113 => (16, 32, 0, -14),
        27 | 28 | 185..=187 => {
            // Extra decoration styles wrap to a second bank in the atlas.
            if id == 185 && x >= 1908 {
                x -= 1908;
                y += 18;
            } else if id == 187 && x >= 1890 {
                x -= 1890;
                y += 36;
            }
            (16, 16, 0, 2)
        }
        165 => (16, 16, 0, if matches!(y, 0 | 18 | 72) { -2 } else { 2 }),
        184 => (20, 16, -2, 0),
        _ => (16, 16, 0, 0),
    };
    Frame::new(Rect::new(x, y, w, h), dx, dy)
}

fn draw_tile(
    image: &mut RgbaImage,
    camera: &Camera2D,
    cache: &mut TextureCache,
    world: &WorldTiles,
    header: &WorldHeader,
    pos: IVec2,
    lights: &LightGrid,
) -> Result<()> {
    let cell = world.get(pos).unwrap();
    let Some(tile) = cell
        .active
        .filter(|_| !cell.has_coating(coating::INVISIBLE))
    else {
        return Ok(());
    };
    let id = tile.get();
    let sprite = Sprite {
        tint: if cell.actuated {
            Color::rgb(128, 128, 128)
        } else {
            Color::WHITE
        },
        light: corners(lights, pos, cell.has_coating(coating::ILLUMINANT)),
        // Platform slopes are pre-drawn in Tiles_19.
        clip: if id == 19 {
            Clip::Full
        } else {
            clip(cell.slope)
        },
        ..Default::default()
    };
    if id == 314 {
        let mut draw_piece = |piece: Frame| -> Result<()> {
            if let Some(dest) = piece.destination(camera, pos) {
                image.blit_sprite_tinted(cache.tile(tile)?, piece.src, dest, sprite);
            }
            Ok(())
        };
        for index in [cell.frame_y, cell.frame_x] {
            if index < 0 {
                continue;
            }
            draw_piece(track_frame(index))?;
            if matches!(index, 4 | 5 | 8 | 9) {
                let col = i32::from(matches!(index, 5 | 8));
                draw_piece(Frame::new(Rect::new(col * 18, 6 * 18, 16, 16), 0, 16))?;
            }
        }
        return Ok(());
    }
    let tree = tree_style(world, header, pos, cell, id);
    let frame = tile_frame(world, pos, cell, id, tree);
    let leaves = tree.and_then(|tree| foliage(tree, cell.frame_x, cell.frame_y));
    if (leaves.is_none() || id == 323)
        && let Some(dest) = frame.destination(camera, pos)
    {
        image.blit_sprite_tinted(cache.tile(tile)?, frame.src, dest, sprite);
    }
    if let Some((kind, leaf)) = leaves
        && let Some(dest) = leaf.destination(camera, pos)
    {
        let texture = match kind {
            Foliage::Top(style) => cache.tree_tops(style),
            Foliage::Branch(style) => cache.tree_branches(style),
        };
        if let Some(texture) = optional(texture)? {
            image.blit_sprite_tinted(texture, leaf.src, dest, sprite);
        }
    }
    Ok(())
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
    let mut lights = lighting(world, bounds, sky);
    expose_preview(world, &mut lights);
    if camera.screen_to_world(Vec2::ZERO).y < sky.surface_y {
        draw_sky(&mut image, &camera, header, sky, cache)?;
    }
    let visible = camera.visible_tile_bounds(0).intersection(world.bounds());
    if let Some(rect) = visible {
        draw_backgrounds(&mut image, &camera, cache, sky, &lights, rect)?;
    }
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
            let (x, y) = vanilla_wall_frame(world, pos);
            image.blit_sprite_tinted(texture, Rect::new(x.into(), y.into(), 32, 32), dest, sprite);
        }
    }
    if let Some(rect) = visible {
        for pos in positions(rect) {
            let Some(patch) = liquid_patch(world, pos) else {
                continue;
            };
            let phase = pos.x.wrapping_add((header.time / 5.) as i32);
            draw_liquid(
                &mut image,
                cache,
                destination(&camera, pos, 0.),
                patch,
                corners(&lights, pos, false),
                phase,
            )?;
        }
    }
    // A hallow canopy may extend eight cells above its marker. Cull each sprite
    // against its own destination before performing any texture lookup.
    if let Some(tiles) = camera.visible_tile_bounds(8).intersection(world.bounds()) {
        for pos in positions(tiles) {
            draw_tile(&mut image, &camera, cache, world, header, pos, &lights)?;
        }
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
        assert_eq!(
            image.pixels[..16 * 4],
            sky.sky_gradient().top.to_rgba8().repeat(16)
        );
        assert_ne!(pixel(0), sky_pixel);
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
