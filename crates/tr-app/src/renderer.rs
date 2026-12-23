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
use tr_sim::framing::{compute_neighbor_mask, frame_variant, terrain_frame_coords};
use tr_sim::lighting::{DefaultLightEmitter, LightConfig, LightEmitter, LightGrid, RgbLight};
use tr_sim::tiles::{LiquidKind, Slope, TileCell, WorldTiles, coating};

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
        LiquidKind::Water => Color::rgba(42, 112, 236, 145),
        LiquidKind::Lava => Color::rgba(255, 116, 32, 212),
        LiquidKind::Honey => Color::rgba(255, 170, 26, 186),
        LiquidKind::Shimmer => Color::rgba(205, 142, 255, 180),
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
            let sprite = Sprite {
                tint: if cell.actuated {
                    Color::rgb(128, 128, 128)
                } else {
                    Color::WHITE
                },
                light: corners(&lights, pos, cell.has_coating(coating::ILLUMINANT)),
                clip: clip(cell.slope),
                ..Default::default()
            };
            image.blit_sprite_tinted(texture, tile_frame(world, pos, cell), dest, sprite);
        }
        if cell.liquid_amount > 0 && cell.liquid_kind.is_liquid() {
            let height =
                (u64::from(dest.height) * u64::from(cell.liquid_amount)).div_ceil(255) as u32;
            let liquid = Rect::new(
                dest.x,
                (dest.bottom() - i64::from(height)) as i32,
                dest.width,
                height,
            );
            let sprite = Sprite {
                light: corners(&lights, pos, false),
                tint: liquid_color(cell.liquid_kind),
                ..Default::default()
            };
            image.blit_sprite_tinted(&white, white.bounds(), liquid, sprite);
        }
    }
    Ok(image)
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
}
