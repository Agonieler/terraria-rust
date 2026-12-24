//! Compile a snapshot into screen-space triangles for the atlas sprite pipeline.
//!
//! Keep one compiler per Content tree. Entity layout is shared with the software backend.
//! This module does not depend on a GPU, window, or graphics driver.

use crate::entity_renderer::{
    EntityCanvas, EntityScene, EntityTexture, NpcVisual, Pose, VanillaHudState, draw_entities,
    text_style, torch_color,
};
use crate::font_renderer::VanillaFont;
use crate::texture_cache::TextureCache;
use crate::world_bridge::{WALL_ILLUMINANT, WALL_INVISIBLE};
use std::collections::HashMap;
use std::io::{self, Error, ErrorKind};
use tr_core::{Color, IVec2, Rect, TileId, Vec2, WallId};
use tr_format::world::WorldHeader;
use tr_render::atlas::{
    AtlasKey, AtlasRegion, CompiledFrame, GpuDrawBatch, GpuVertex, PADDING, TextureAtlas, UvRect,
};
use tr_render::{Camera2D, RenderLayer, SkyState, TILE_SIZE_PX, software::RgbaImage};
use tr_sim::framing::{vanilla_tile_frame, vanilla_wall_frame};
use tr_sim::lighting::{
    DefaultLightEmitter, LAVA_LIGHT, LightConfig, LightEmitter, LightGrid, RgbLight, SHIMMER_LIGHT,
};
use tr_sim::particles::CombatText;
use tr_sim::tiles::{LiquidKind, Slope, TileCell, WorldTiles, coating};

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum Asset {
    Tile(u16),
    Wall(u16),
    Background(u16),
    TreeTop(u16),
    TreeBranch(u16),
    Liquid(u16),
    Sun,
    Cloud(u16),
    Entity(EntityTexture),
    Glyph(VanillaFont, char),
    Ui(String),
    Digit(char),
}

impl Asset {
    fn load<'a>(&self, cache: &'a mut TextureCache) -> io::Result<&'a RgbaImage> {
        match *self {
            Self::Tile(id) => cache.tile(TileId::new(id).map_err(Error::other)?),
            Self::Wall(id) => cache.wall(WallId::new(id).map_err(Error::other)?),
            Self::Background(id) => cache.background(id),
            Self::TreeTop(id) => cache.tree_tops(id),
            Self::TreeBranch(id) => cache.tree_branches(id),
            Self::Liquid(id) => cache.liquid(id),
            Self::Sun => cache.sun(),
            Self::Cloud(id) => cache.cloud(id),
            Self::Entity(asset) => asset.load(cache),
            Self::Glyph(..) => unreachable!("glyphs are rasterized at atlas insertion"),
            Self::Ui(ref name) => cache.ui(name),
            Self::Digit(ch) => cache
                .stack_digits()?
                .get(&ch)
                .ok_or(ErrorKind::NotFound.into()),
        }
    }

    fn atlas_key(&self, custom: AtlasKey) -> AtlasKey {
        match *self {
            Self::Tile(id) => AtlasKey::Tile(id),
            Self::Wall(id) => AtlasKey::Wall(id),
            Self::TreeTop(id) => AtlasKey::TreeTop(id),
            Self::TreeBranch(id) => AtlasKey::TreeBranch(id),
            Self::Entity(EntityTexture::Npc(id)) => AtlasKey::Npc(id),
            Self::Entity(EntityTexture::Item(id)) => AtlasKey::Item(id),
            Self::Entity(EntityTexture::Projectile(id)) => AtlasKey::Projectile(id),
            _ => custom,
        }
    }
}

// The shader multiplies RGB. Paint and water replace hues instead, so cache
// the transformed texels once. Only cache the used frame of a painted sheet.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Effect {
    Original,
    Paint(u8, Rect),
    Water(Color),
}

#[derive(Clone, Copy)]
struct Piece {
    source: Rect,
    region: AtlasRegion,
}

// Usually a single region. A 2048-wide oasis sheet needs two regions because
// each atlas entry needs an extruded border even on a completely empty page.
#[derive(Clone, Copy)]
struct Sheet {
    width: u32,
    height: u32,
    first: usize,
    end: usize,
}

impl Sheet {
    fn bounds(self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }
}

/// Persistent texture and lighting state for compiling read-only snapshots.
pub struct GpuSceneCompiler {
    /// Pass this atlas alongside the returned frame to the sprite pipeline.
    pub atlas: TextureAtlas,
    textures: HashMap<(Asset, Effect), Option<Sheet>>,
    pieces: Vec<Piece>,
    white: Sheet,
    lights: LightWindow,
    last_quads: usize,
}

impl Default for GpuSceneCompiler {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuSceneCompiler {
    /// Create a compiler with automatically growing 2048 × 2048 atlas pages.
    pub fn new() -> Self {
        Self::with_atlas(TextureAtlas::default())
    }

    fn with_atlas(mut atlas: TextureAtlas) -> Self {
        let region = atlas
            .pack_rgba(AtlasKey::Custom(0), 1, 1, &[255; 4])
            .expect("a white texel fits on an empty page");
        let white = Sheet {
            width: 1,
            height: 1,
            first: 0,
            end: 1,
        };
        Self {
            atlas,
            textures: HashMap::new(),
            pieces: vec![Piece {
                source: white.bounds(),
                region,
            }],
            white,
            lights: LightWindow::default(),
            last_quads: 0,
        }
    }

    fn ensure_texture(
        &mut self,
        cache: &mut TextureCache,
        asset: Asset,
        effect: Effect,
    ) -> io::Result<Option<Sheet>> {
        let key = (asset, effect);
        if let Some(sheet) = self.textures.get(&key) {
            return Ok(*sheet);
        }
        let glyph;
        let image = if let Asset::Glyph(font, ch) = key.0 {
            let fonts = cache.font_cache();
            let label = ch.to_string();
            let (width, height) = fonts.measure_text(font, &label, 1.);
            let mut bitmap =
                RgbaImage::new(width.ceil().max(1.) as u32, height.ceil().max(1.) as u32);
            fonts.draw_text(&mut bitmap, font, &label, 0., 0., 1., Color::WHITE);
            glyph = bitmap;
            &glyph
        } else {
            match key.0.load(cache) {
                Ok(image) => image,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    self.textures.insert(key, None);
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
        };
        let source = match effect {
            Effect::Paint(_, src) => src,
            _ => image.bounds(),
        };
        let (width, height) = (source.width, source.height);
        if source.is_empty() {
            return Err(Error::new(ErrorKind::InvalidData, "empty sprite sheet"));
        }
        let first = self.pieces.len();
        let chunk = |size: u32, page: u32| size.div_ceil(size.div_ceil(page - 2 * PADDING));
        let w = chunk(width, self.atlas.page_width());
        let h = chunk(height, self.atlas.page_height());
        for y in (0..height).step_by(h as usize) {
            for x in (0..width).step_by(w as usize) {
                let rect = Rect::new(x as i32, y as i32, w.min(width - x), h.min(height - y));
                let custom = AtlasKey::Custom(self.pieces.len() as u32);
                let id = if effect == Effect::Original && self.pieces.len() == first {
                    key.0.atlas_key(custom)
                } else {
                    custom
                };
                let mut scratch;
                let pixels = if effect == Effect::Original && rect == image.bounds() {
                    &image.pixels
                } else {
                    let crop = Rect::new(
                        source.x + rect.x,
                        source.y + rect.y,
                        rect.width,
                        rect.height,
                    );
                    scratch = vec![0; rect.width as usize * rect.height as usize * 4];
                    if let Some(area) = crop.intersection(image.bounds()) {
                        for row in area.y..area.bottom() as i32 {
                            let src = (row as usize * image.width as usize + area.x as usize) * 4;
                            let dst = ((row - crop.y) as usize * rect.width as usize
                                + (area.x - crop.x) as usize)
                                * 4;
                            let len = area.width as usize * 4;
                            scratch[dst..dst + len].copy_from_slice(&image.pixels[src..src + len]);
                        }
                    }
                    for pixel in scratch.chunks_exact_mut(4) {
                        let rgb = [pixel[0], pixel[1], pixel[2]];
                        let rgb = match effect {
                            Effect::Original => break,
                            Effect::Paint(paint, _) => paint_texel(rgb, paint),
                            Effect::Water(color) => water_texel(rgb, color),
                        };
                        pixel[..3].copy_from_slice(&rgb);
                    }
                    &scratch
                };
                let region = self
                    .atlas
                    .pack_rgba(id, rect.width, rect.height, pixels)
                    .map_err(Error::other)?;
                self.pieces.push(Piece {
                    source: rect,
                    region,
                });
            }
        }
        let sheet = Sheet {
            width,
            height,
            first,
            end: self.pieces.len(),
        };
        self.textures.insert(key, Some(sheet));
        Ok(Some(sheet))
    }

    /// Project the world through this camera into the supplied viewport. UI
    /// is anchored to the viewport, independently of world zoom and position.
    pub fn compile_frame(
        &mut self,
        world: &WorldTiles,
        header: &WorldHeader,
        camera: Camera2D,
        viewport: Rect,
        cache: &mut TextureCache,
        entities: Option<&EntityScene>,
    ) -> io::Result<CompiledFrame> {
        if viewport.is_empty()
            || u64::from(viewport.width) * u64::from(viewport.height) > 64 * 1024 * 1024
            || !camera.position.x.is_finite()
            || !camera.position.y.is_finite()
            || !camera.zoom.is_finite()
            || camera.zoom <= 0.
            || camera.zoom * 32. >= i32::MAX as f32
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "invalid camera or viewport",
            ));
        }
        let camera = Camera2D {
            viewport: Rect::new(0, 0, viewport.width, viewport.height),
            ..camera
        };
        let sky = sky_state(header);
        let frame = CompiledFrame {
            viewport,
            clear_color: rgba(sky.sky_gradient().top),
            vertices: Vec::with_capacity(4 * self.last_quads),
            indices: Vec::with_capacity(6 * self.last_quads),
            batches: Vec::with_capacity(16),
            light_tex_width: 0,
            light_tex_height: 0,
            light_rgba8: Vec::new(),
        };
        let mut draw = Draw {
            compiler: self,
            cache,
            frame,
            camera,
            layer: RenderLayer::Background,
        };
        draw.world(world, header, sky, entities)?;
        if let Some(scene) = entities {
            draw.entities(scene)?;
        }
        draw.compiler.last_quads = draw.frame.quad_count();
        Ok(draw.frame)
    }
}

type Corners = [[f32; 3]; 4];
const FULL: Corners = [[1.; 3]; 4];

#[derive(Clone, Copy)]
struct Style {
    tint: Color,
    light: Corners,
    flip: bool,
    slope: Slope,
}

impl Style {
    const WHITE: Self = Self::tinted(Color::WHITE);

    const fn tinted(tint: Color) -> Self {
        Self {
            tint,
            light: FULL,
            flip: false,
            slope: Slope::Full,
        }
    }
}

struct Draw<'a> {
    compiler: &'a mut GpuSceneCompiler,
    cache: &'a mut TextureCache,
    frame: CompiledFrame,
    camera: Camera2D,
    layer: RenderLayer,
}

fn rgba(color: Color) -> [f32; 4] {
    color.to_rgba8().map(|c| f32::from(c) / 255.)
}

fn project(camera: &Camera2D, origin: Vec2, src: Rect) -> Rect {
    let a = camera.world_to_screen(origin);
    let b = camera.world_to_screen(origin + Vec2::new(src.width as f32, src.height as f32));
    Rect::new(
        a.x.round() as i32,
        a.y.round() as i32,
        (b.x.round() - a.x.round()) as u32,
        (b.y.round() - a.y.round()) as u32,
    )
}

fn tile_origin(pos: IVec2) -> Vec2 {
    Vec2::new(pos.x as f32 * TILE_SIZE_PX, pos.y as f32 * TILE_SIZE_PX)
}

impl Draw<'_> {
    fn texture(&mut self, asset: Asset) -> io::Result<Option<Sheet>> {
        self.compiler
            .ensure_texture(self.cache, asset, Effect::Original)
    }

    fn full(&mut self, sheet: Sheet, dest: Rect, style: Style) {
        self.sprite(sheet, sheet.bounds(), dest, style);
    }

    fn solid(&mut self, dest: Rect, style: Style) {
        self.full(self.compiler.white, dest, style);
    }

    fn sprite(&mut self, sheet: Sheet, src: Rect, dest: Rect, style: Style) {
        self.sprite_inner(sheet, src, dest, style, false)
    }

    fn sprite_inner(&mut self, sheet: Sheet, src: Rect, dest: Rect, style: Style, rotating: bool) {
        let visible = if rotating {
            let radius = (dest.width as f32).hypot(dest.height as f32) * 0.5;
            let x = dest.x as f32 + dest.width as f32 * 0.5;
            let y = dest.y as f32 + dest.height as f32 * 0.5;
            x + radius > 0.
                && y + radius > 0.
                && x - radius < self.camera.viewport.width as f32
                && y - radius < self.camera.viewport.height as f32
        } else {
            dest.intersects(self.camera.viewport)
        };
        if !visible || src.is_empty() {
            return;
        }
        for index in sheet.first..sheet.end {
            let Piece { source, region } = self.compiler.pieces[index];
            let Some(area) = source.intersection(src) else {
                continue;
            };
            let uv = self.compiler.atlas.sub_uv(
                &region,
                (area.x - source.x) as u32,
                (area.y - source.y) as u32,
                area.width,
                area.height,
            );
            let dst = if area == src {
                dest
            } else {
                // Split sheets and clipped source frames must retain the same
                // texel scale and pivot. Round shared edges only once.
                let x = |px: i64| {
                    let offset = if style.flip {
                        src.right() - px
                    } else {
                        px - i64::from(src.x)
                    };
                    (offset as f32 * dest.width as f32 / src.width as f32).round() as i32
                };
                let y = |py: i64| {
                    ((py - i64::from(src.y)) as f32 * dest.height as f32 / src.height as f32)
                        .round() as i32
                };
                let (x0, x1) = (x(i64::from(area.x)), x(area.right()));
                let (y0, y1) = (y(i64::from(area.y)), y(area.bottom()));
                Rect::new(
                    dest.x.saturating_add(x0.min(x1)),
                    dest.y.saturating_add(y0),
                    x0.abs_diff(x1),
                    y0.abs_diff(y1),
                )
            };
            if !dst.is_empty() {
                self.quad(region.page, uv, dst, style);
            }
        }
    }

    fn quad(&mut self, page: u16, uv: UvRect, dst: Rect, style: Style) {
        let frame = &mut self.frame;
        let x0 = dst.x as f32 + frame.viewport.x as f32;
        let x1 = dst.right() as f32 + frame.viewport.x as f32;
        let y0 = dst.y as f32 + frame.viewport.y as f32;
        let y1 = dst.bottom() as f32 + frame.viewport.y as f32;
        let (u0, u1) = if style.flip {
            (uv.u_max, uv.u_min)
        } else {
            (uv.u_min, uv.u_max)
        };
        let color = rgba(style.tint);
        let vertex = |x, y, u, v, i| GpuVertex {
            pos: [x, y],
            uv: [u, v],
            color,
            light: style.light[i],
        };
        let mut vertices = [
            vertex(x0, y0, u0, uv.v_min, 0),
            vertex(x1, y0, u1, uv.v_min, 1),
            vertex(x1, y1, u1, uv.v_max, 2),
            vertex(x0, y1, u0, uv.v_max, 3),
        ];
        // Collapse one triangle for a slope. Geometry, UVs and lighting all
        // use the surviving three corners, preserving the fixed quad stride.
        match style.slope {
            Slope::Full => {}
            Slope::TopLeft => vertices[2] = vertices[3],
            Slope::TopRight => vertices[3] = vertices[0],
            Slope::BottomLeft => vertices[1] = vertices[2],
            Slope::BottomRight => vertices[0] = vertices[1],
            Slope::HalfBrick => {
                for i in 0..2 {
                    vertices[i].pos[1] = (y0 + y1) * 0.5;
                    vertices[i].uv[1] = (uv.v_min + uv.v_max) * 0.5;
                    vertices[i].light =
                        std::array::from_fn(|c| (style.light[i][c] + style.light[3 - i][c]) * 0.5);
                }
            }
        }
        let base = frame.vertices.len() as u32;
        frame.vertices.extend_from_slice(&vertices);
        // Only adjacent runs may merge. Sorting by page across a layer
        // would put transparent foliage or a player's far arm in front.
        if let Some(last) = frame.batches.last_mut()
            && (last.layer, last.atlas_page) == (self.layer, page)
        {
            last.index_count += 6;
        } else {
            frame.batches.push(GpuDrawBatch {
                layer: self.layer,
                atlas_page: page,
                index_offset: frame.indices.len() as u32,
                index_count: 6,
            });
        }
        frame
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

fn positions(rect: Rect) -> impl Iterator<Item = IVec2> {
    (rect.y..rect.bottom() as i32)
        .flat_map(move |y| (rect.x..rect.right() as i32).map(move |x| IVec2::new(x, y)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Biome {
    Forest,
    Snow,
    Desert,
    Ocean,
    Jungle,
    Corruption,
    Crimson,
    Hallow,
    Mushroom,
    Underworld,
}

// Sample a fixed neighborhood so zoom and viewport size cannot change the
// biome. Favor nearby terrain at borders. Grass and fungal growth carry more
// weight than their substrates, especially in mushroom caves full of mud.
fn detect_biome(world: &WorldTiles, center: IVec2, sky: SkyState) -> Biome {
    let y = center.y as f32 * TILE_SIZE_PX;
    if sky.underworld_y > 0. && y >= sky.underworld_y {
        return Biome::Underworld;
    }
    let width = world.width() as i32;
    let coast = 380.min(width / 10);
    if y < sky.surface_y && (center.x < coast || center.x >= width - coast) {
        return Biome::Ocean;
    }

    let area = Rect::new(
        center.x.saturating_sub(84),
        center.y.saturating_sub(62),
        169,
        125,
    );
    let Some(area) = area.intersection(world.bounds()) else {
        return Biome::Forest;
    };
    let mut snow = 0;
    let mut sand = 0;
    let mut jungle = 0;
    let mut mud = 0;
    let mut corrupt = 0;
    let mut crimson = 0;
    let mut hallow = 0;
    let mut mushroom = 0;
    for pos in positions(area) {
        let cell = world.get(pos).unwrap();
        let Some(id) = cell.active.filter(|_| !cell.actuated) else {
            continue;
        };
        let weight = if pos.x.abs_diff(center.x) <= 32 && pos.y.abs_diff(center.y) <= 32 {
            3
        } else {
            1
        };
        match id.get() {
            147 | 161 => snow += weight,
            53 | 396 | 397 => sand += weight,
            59 => mud += weight,
            60 => jungle += weight,
            23 | 25 | 112 | 163 | 398 | 400 | 661 => corrupt += weight,
            199 | 203 | 234 | 200 | 399 | 401 | 662 => crimson += weight,
            109 | 116 | 117 | 164 | 402 | 403 => hallow += weight,
            70 => mushroom += weight,
            _ => {}
        }
    }

    // Use a small floor for isolated player-placed blocks. Scale it down
    // for partial snapshots and tiny worlds.
    let threshold = (area.width * area.height / 16).clamp(1, 600);
    [
        (Biome::Snow, snow),
        (Biome::Desert, sand),
        (Biome::Jungle, jungle * 8 + mud / 3),
        (Biome::Corruption, corrupt * 4),
        (Biome::Crimson, crimson * 4),
        (Biome::Hallow, hallow * 4),
        (Biome::Mushroom, mushroom * 12),
    ]
    .into_iter()
    .filter(|&(_, count)| count >= threshold)
    .max_by_key(|&(_, count)| count)
    .map_or(Biome::Forest, |(biome, _)| biome)
}

struct WorldEmitter;

impl LightEmitter for WorldEmitter {
    fn tile_light(&self, cell: &TileCell) -> RgbLight {
        let light = match (cell.liquid_amount, cell.liquid_kind) {
            (0, _) => RgbLight::BLACK,
            (_, LiquidKind::Lava) => LAVA_LIGHT,
            (_, LiquidKind::Shimmer) => SHIMMER_LIGHT,
            _ => RgbLight::BLACK,
        };
        let Some(id) = cell.active.filter(|_| !cell.actuated) else {
            return light;
        };
        // Merge emissive tiles independently with liquid in the same cell.
        let rgb = match id.get() {
            // Wiring moves furniture into its unlit frame bank.
            4 if cell.frame_x < 66 => torch_color(cell.frame_y / 22),
            17 => [0.83, 0.60, 0.50],
            33 if cell.frame_x < 18 => [1., 0.95, 0.65],
            34 if cell.frame_x < 54 => [1., 0.95, 0.80],
            42 if cell.frame_x < 18 => [0.70, 0.65, 0.55],
            49 | 93 if cell.frame_x < 18 => [0.95, 0.80, 0.58],
            77 | 133 => [0.95, 0.48, 0.24],
            129 => [0.08, 0.17, 0.42],
            215 | 405 if cell.frame_y < 36 => [1., 0.72, 0.47],
            22 => [0.28, 0.13, 0.46],
            37 | 58 => [0.72, 0.27, 0.09],
            70..=72 => [0., 0.405, 1.],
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
                    3 | 5 | 17 | 19 | 20 | 24 | 27 | 28 | 32..=34 | 42 | 49 | 77 | 93 | 129 | 133 | 215 | 405 | 51 | 52 | 61 | 62 | 71..=74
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

fn sunlight(sky: SkyState) -> RgbLight {
    let elevation = sky.arc_position().y;
    if sky.day_time {
        let day = (elevation * 1.7).min(1.0);
        RgbLight::new([0.78 + day * 0.22, 0.51 + day * 0.49, 0.40 + day * 0.60])
    } else {
        RgbLight::new([0.20, 0.25, 0.42]).scale(0.65 + elevation * 0.35)
    }
}

fn lighting(
    world: &WorldTiles,
    bounds: Rect,
    sky: SkyState,
    sources: &[(IVec2, RgbLight)],
) -> LightGrid {
    let origin = IVec2::new(bounds.x, bounds.y);
    let mut lights = LightGrid::new(origin, bounds.width, bounds.height);
    for &(pos, color) in sources {
        lights.add_dynamic_light(pos, color);
    }
    let sunlight = sunlight(sky);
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
// A dirty position can be edited repeatedly, or consumed by another system
// between draws. Compare just the inputs to the emitter and sky occlusion,
// including the columns above the light window. Never drain the world's flags.
#[derive(Clone, Copy, PartialEq, Eq)]
struct LightInput {
    tile: Option<TileId>,
    actuated: bool,
    wall: bool,
    liquid: LiquidKind,
    wet: bool,
    frame: [i16; 2],
}

#[derive(Default)]
struct LightWindow {
    key: Option<(Rect, i32, [u8; 3])>,
    inputs: Vec<LightInput>,
    corners: LightGrid,
    sources: Vec<(IVec2, RgbLight)>,
    preview: bool,
}

impl LightWindow {
    fn update(
        &mut self,
        world: &WorldTiles,
        bounds: Rect,
        sky: SkyState,
        entities: Option<&EntityScene>,
    ) {
        let surface = (sky.surface_y / TILE_SIZE_PX) as i32;
        let sky_visible = bounds.y < surface;
        let sun = if sky_visible {
            sunlight(sky).to_rgb8()
        } else {
            [0; 3]
        };
        let key = (bounds, surface, sun);
        let start = if sky_visible { 0 } else { bounds.y };
        let count = (bounds.bottom() as i32 - start) as usize * bounds.width as usize;
        let mut changed = self.key != Some(key);
        if changed {
            self.inputs.clear();
            self.inputs.reserve(count);
        }
        let mut index = 0;
        for y in start..bounds.bottom() as i32 {
            let offset = y as usize * world.width() + bounds.x as usize;
            for cell in &world.cells()[offset..offset + bounds.width as usize] {
                let input = LightInput {
                    tile: cell.active,
                    actuated: cell.actuated,
                    wall: cell.wall.is_some() && !cell.has_coating(WALL_INVISIBLE),
                    liquid: cell.liquid_kind,
                    wet: cell.liquid_amount != 0,
                    frame: [cell.frame_x, cell.frame_y],
                };
                if let Some(old) = self.inputs.get_mut(index) {
                    if *old != input {
                        *old = input;
                        changed = true;
                    }
                } else {
                    self.inputs.push(input);
                }
                index += 1;
            }
        }
        let mut n = 0;
        if let Some(scene) = entities {
            scene.emit_lights(|at, rgb| {
                let pos = crate::game_driver::world_to_tile(at);
                if !bounds.contains(pos) {
                    return;
                }
                let seed = (pos, RgbLight::new(rgb));
                if let Some(old) = self.sources.get_mut(n) {
                    if *old != seed {
                        *old = seed;
                        changed = true;
                    }
                } else {
                    self.sources.push(seed);
                    changed = true;
                }
                n += 1;
            });
        }
        changed |= self.sources.len() != n || self.preview != entities.is_none();
        self.sources.truncate(n);
        self.preview = entities.is_none();
        if !changed {
            return;
        }
        self.key = Some(key);
        let mut grid = lighting(world, bounds, sky, &self.sources);
        if self.preview {
            expose_preview(world, &mut grid);
        }
        // Compute each shared vertex once, including the outer border.
        let stride = bounds.width + 1;
        self.corners.origin = grid.origin;
        self.corners.width = stride;
        self.corners.height = bounds.height + 1;
        self.corners.values.clear();
        self.corners
            .values
            .reserve(stride as usize * (bounds.height + 1) as usize);
        for y in bounds.y..=bounds.bottom() as i32 {
            for x in bounds.x..=bounds.right() as i32 {
                let mut rgb = [0.; 3];
                for dy in [-1, 0] {
                    for dx in [-1, 0] {
                        let c = grid.sample(IVec2::new(x + dx, y + dy));
                        for (sum, channel) in rgb.iter_mut().zip(c.channels()) {
                            *sum += channel * 0.25;
                        }
                    }
                }
                self.corners.values.push(RgbLight::new(rgb));
            }
        }
    }

    fn entity(&self, center: Vec2, base: [f32; 3]) -> [f32; 3] {
        let pos = crate::game_driver::world_to_tile(center);
        self.corners
            .sample(pos)
            .max_merge(RgbLight::new(base))
            .channels()
    }

    fn at(&self, pos: IVec2, fullbright: bool) -> Corners {
        if fullbright {
            return FULL;
        }
        let grid = &self.corners;
        let w = grid.width as usize;
        let i = (pos.y - grid.origin.y) as usize * w + (pos.x - grid.origin.x) as usize;
        [i, i + 1, i + w + 1, i + w].map(|n| grid.values[n].channels())
    }
}

// Release 329 surface layers, back to front. Each tuple gives the sheet,
// top edge as a fraction of viewport height, and camera scroll fraction.
// Offsets include transparent margins (notably the chasms and oasis).
fn surface_layers(biome: Biome) -> &'static [(u16, f32, f32)] {
    match biome {
        Biome::Forest => &[
            (93, 0.24, 0.07),
            (7, 0.33, 0.12),
            (8, 0.43, 0.18),
            (55, 0.50, 0.27),
        ],
        Biome::Snow => &[
            (98, 0.17, 0.06),
            (101, 0.23, 0.10),
            (37, 0.43, 0.18),
            (39, 0.52, 0.26),
        ],
        Biome::Desert => &[(306, 0.16, 0.06), (207, 0.23, 0.12), (303, 0.15, 0.23)],
        Biome::Ocean => &[(283, -0.18, 0.05), (340, 0.28, 0.12)],
        Biome::Jungle => &[
            (90, 0.19, 0.06),
            (91, 0.26, 0.11),
            (238, 0.36, 0.17),
            (239, 0.48, 0.25),
        ],
        Biome::Corruption => &[
            (41, 0.15, 0.06),
            (324, 0.09, 0.11),
            (323, 0.16, 0.17),
            (322, 0.32, 0.25),
        ],
        Biome::Crimson => &[
            (255, 0.12, 0.06),
            (174, 0.10, 0.10),
            (256, 0.27, 0.17),
            (107, 0.44, 0.25),
        ],
        Biome::Hallow => &[
            (18, 0.11, 0.04),
            (261, 0.28, 0.10),
            (262, 0.41, 0.17),
            (104, 0.53, 0.25),
        ],
        Biome::Mushroom => &[(46, 0.21, 0.07), (47, 0.31, 0.14), (48, 0.42, 0.24)],
        Biome::Underworld => &[],
    }
}

// Top edge, underground fill, optional rock transition, cavern fill.
// Transition strips are 16 pixels tall. The fills repeat every six rows.
// The infected and crystal sets have no dedicated rock transition.
fn depth_sheets(biome: Biome, header: &WorldHeader) -> [u16; 4] {
    match biome {
        Biome::Snow => match header.ice_background {
            1 => [160, 33, 161, 117],
            2 => [162, 118, 163, 119],
            3 => [164, 165, 166, 167],
            _ => [40, 33, 34, 32],
        },
        Biome::Jungle if header.jungle_background == 1 => [153, 154, 155, 156],
        Biome::Jungle => [146, 147, 148, 149],
        Biome::Desert => [290, 291, 0, 291],
        Biome::Mushroom => [62, 63, 64, 65],
        Biome::Corruption => [1, 193, 0, 196],
        Biome::Crimson => [1, 188, 0, 191],
        Biome::Hallow => [1, 197, 0, 199],
        Biome::Forest | Biome::Ocean | Biome::Underworld => [1, 2, 4, 3],
    }
}

struct DepthLayers {
    sheets: [u16; 4],
    underworld: u16,
    frame: i32,
}

impl DepthLayers {
    fn new(biome: Biome, header: &WorldHeader) -> Self {
        Self {
            sheets: depth_sheets(biome, header),
            underworld: match header.underworld_background {
                1..=3 => 124 + header.underworld_background as u16,
                _ => 5,
            },
            frame: ((header.time / 8.) as i32).rem_euclid(3),
        }
    }

    fn at(&self, sky: SkyState, y: i32) -> Option<(u16, i32)> {
        let surface = (sky.surface_y / TILE_SIZE_PX) as i32;
        let rock = (sky.rock_y / TILE_SIZE_PX) as i32;
        let hell = (sky.underworld_y / TILE_SIZE_PX) as i32;
        let [top, dirt, transition, stone] = self.sheets;
        if y < surface {
            None
        } else if y >= hell {
            // Lava-veined sheets contain three stacked 96px frames.
            Some((self.underworld, self.frame * 6 + (y - hell) % 6))
        } else if y == surface {
            Some((top, 0))
        } else if y < rock || dirt == stone {
            Some((dirt, y - surface - 1))
        } else if transition == 0 {
            Some((stone, y - rock))
        } else if y == rock {
            Some((transition, 0))
        } else {
            Some((stone, y - rock - 1))
        }
    }
}

impl Draw<'_> {
    fn world(
        &mut self,
        world: &WorldTiles,
        header: &WorldHeader,
        sky: SkyState,
        entities: Option<&EntityScene>,
    ) -> io::Result<()> {
        let camera = self.camera;
        let viewport = camera.viewport;
        let gradient = sky.sky_gradient();
        self.solid(viewport, Style::tinted(gradient.top));
        for vertex in &mut self.frame.vertices[2..4] {
            vertex.color = rgba(gradient.bottom);
        }
        for (depth, color) in [
            (sky.surface_y, Color::rgb(29, 21, 18)),
            (sky.rock_y, Color::rgb(14, 15, 20)),
            (sky.underworld_y, Color::rgb(56, 22, 12)),
        ] {
            let y = camera.world_to_screen(Vec2::new(0., depth)).y.round() as u32;
            if y < viewport.height {
                self.solid(
                    Rect::new(0, y as i32, viewport.width, viewport.height - y),
                    Style::tinted(color),
                );
            }
        }
        let window = |pad| camera.visible_tile_bounds(pad).intersection(world.bounds());
        // 43 cells of air propagation plus a neighbor for corner averaging.
        let Some(bounds) = window(44) else {
            return Ok(());
        };
        self.compiler.lights.update(world, bounds, sky, entities);
        let center = IVec2::new(
            (camera.position.x / TILE_SIZE_PX).floor() as i32,
            (camera.position.y / TILE_SIZE_PX).floor() as i32,
        );
        let biome = detect_biome(world, center, sky);
        if camera.screen_to_world(Vec2::ZERO).y < sky.surface_y {
            self.sky(header, sky, biome)?;
        }
        if let Some(visible) = window(0) {
            self.depth(visible, sky, DepthLayers::new(biome, header))?;
        }
        self.layer = RenderLayer::Walls;
        if let Some(walls) = window(1) {
            for pos in positions(walls) {
                let cell = world.get(pos).unwrap();
                let Some(id) = cell.wall.filter(|_| !cell.has_coating(WALL_INVISIBLE)) else {
                    continue;
                };
                let (x, y) = vanilla_wall_frame(world, pos);
                let frame = Frame::new(Rect::new(x.into(), y.into(), 32, 32), -8, -8);
                let style = Style {
                    tint: Color::rgb(190, 190, 190),
                    light: self
                        .compiler
                        .lights
                        .at(pos, cell.has_coating(WALL_ILLUMINANT)),
                    ..Style::WHITE
                };
                self.terrain(Asset::Wall(id.get()), pos, frame, style, cell.wall_paint)?;
            }
        }
        self.layer = RenderLayer::LiquidsBack;
        if let Some(visible) = window(0) {
            let phase = (header.time / 5.) as i32;
            for pos in positions(visible) {
                if let Some(patch) = liquid_patch(world, pos) {
                    let water = water_color(biome, pos.y as f32 * TILE_SIZE_PX >= sky.surface_y);
                    self.liquid(pos, patch, phase.wrapping_add(pos.x), water)?;
                }
            }
        }
        self.layer = RenderLayer::Tiles;
        // Include markers below the viewport whose crowns reach into it.
        if let Some(tiles) = window(8) {
            for pos in positions(tiles) {
                self.tile(world, header, pos)?;
            }
        }
        Ok(())
    }

    fn sky(&mut self, header: &WorldHeader, sky: SkyState, biome: Biome) -> io::Result<()> {
        let camera = self.camera;
        let viewport = camera.viewport;
        let width = viewport.width as f32;
        let height = viewport.height as f32;
        let altitude = (header.spawn[1] as f32 * TILE_SIZE_PX - camera.position.y) * camera.zoom;
        let scale = (height / 900.).clamp(0.5, 2.);
        let arc = sky.arc_position();
        let daylight = (arc.y * 1.7).min(1.);
        let tint = if sky.day_time {
            if let Some(tex) = self.texture(Asset::Background(0))? {
                let start = tex.height / 4;
                self.sprite(
                    tex,
                    Rect::new(0, start as i32, tex.width, tex.height - start),
                    viewport,
                    Style::tinted(Color::rgba(255, 255, 255, (daylight * 155.) as u8)),
                );
            }
            if let Some(sun) = self.texture(Asset::Sun)? {
                let size = (sun.width as f32 * scale * 1.3).round();
                let x = (width * arc.x - size * 0.5).round() as i32;
                let y = (height * (0.51 - 0.45 * arc.y) - size * 0.5).round() as i32;
                self.full(sun, Rect::new(x, y, size as u32, size as u32), Style::WHITE);
            }
            Color::rgb(
                255,
                (168. + 87. * daylight) as u8,
                (135. + 120. * daylight) as u8,
            )
        } else {
            Color::rgb(56, 68, 115)
        };
        let style = Style::tinted(tint);
        for (id, x, y, speed) in [
            (0, 0.02, 0.14, 0.04),
            (1, 0.44, 0.05, 0.07),
            (2, 0.69, 0.21, 0.05),
            (3, 0.90, 0.10, 0.08),
        ] {
            let Some(tex) = self.texture(Asset::Cloud(id))? else {
                continue;
            };
            let w = tex.width as f32 * scale;
            let h = tex.height as f32 * scale;
            let scroll = (header.time as f32 * header.wind_speed - camera.position.x) * speed;
            let left = (x * width + scroll + w).rem_euclid(width + w) - w;
            let top = y * height + altitude * speed;
            self.full(
                tex,
                Rect::new(
                    left.round() as i32,
                    top.round() as i32,
                    w.round() as u32,
                    h.round() as u32,
                ),
                style,
            );
        }

        let altitude = altitude.clamp(-height * 0.65, height * 0.65);
        for &(id, horizon, scroll) in surface_layers(biome) {
            let Some(tex) = self.texture(Asset::Background(id))? else {
                continue;
            };
            let mut src = tex.bounds();
            if id == 303 {
                let frame = (header.time / 8.) as i32 & 3;
                src.width /= 2;
                src.height /= 2;
                src.x = frame % 2 * src.width as i32;
                src.y = frame / 2 * src.height as i32;
            }
            let w = (src.width as f32 * scale).round().max(1.) as u32;
            let h = (src.height as f32 * scale).round().max(1.) as u32;
            let y = (height * horizon + altitude * scroll).round() as i32;
            let offset = camera.position.x * scroll;
            if id == 18 {
                // The rainbow is a single non-repeating arch.
                let left = (width - w as f32) * 0.5 - offset.rem_euclid(width * 0.5) + width * 0.25;
                self.sprite(
                    tex,
                    src,
                    Rect::new(left.round() as i32, y, w, h),
                    Style::tinted(Color { a: 160, ..tint }),
                );
                continue;
            }
            let left = -(offset.round() as i32).rem_euclid(w as i32);
            for x in (left..viewport.width as i32).step_by(w as usize) {
                self.sprite(tex, src, Rect::new(x, y, w, h), style);
                let bottom = y + h as i32;
                if bottom < viewport.height as i32 {
                    let tail = Rect::new(x, bottom, w, (viewport.height as i32 - bottom) as u32);
                    let last = Rect::new(src.x, src.bottom() as i32 - 1, src.width, 1);
                    self.sprite(tex, last, tail, style);
                }
            }
        }
        Ok(())
    }

    fn depth(&mut self, visible: Rect, sky: SkyState, layers: DepthLayers) -> io::Result<()> {
        for y in visible.y..visible.bottom() as i32 {
            let Some((id, row)) = layers.at(sky, y) else {
                continue;
            };
            let Some(sheet) = self.texture(Asset::Background(id))? else {
                continue;
            };
            let sy = row.rem_euclid((sheet.height / 16).max(1) as i32) * 16;
            for x in visible.x..visible.right() as i32 {
                let pos = IVec2::new(x, y);
                let sx = x.rem_euclid((sheet.width / 16).max(1) as i32) * 16;
                let src = Rect::new(sx, sy, 16, 16);
                let dest = project(&self.camera, tile_origin(pos), src);
                let mut light = self.compiler.lights.at(pos, false);
                if id == layers.underworld {
                    for corner in &mut light {
                        for (channel, min) in corner.iter_mut().zip([0.75, 0.45, 0.3]) {
                            *channel = channel.max(min);
                        }
                    }
                }
                self.sprite(
                    sheet,
                    src,
                    dest,
                    Style {
                        light,
                        ..Style::WHITE
                    },
                );
            }
        }
        Ok(())
    }
}
fn paint_texel(rgb: [u8; 3], paint: u8) -> [u8; 3] {
    // Red through pink, with deep variants in the same order at 13..=24.
    const HUES: [[u8; 3]; 12] = [
        [255, 0, 0],
        [255, 127, 0],
        [255, 255, 0],
        [127, 255, 0],
        [0, 255, 0],
        [0, 255, 127],
        [0, 255, 255],
        [0, 127, 255],
        [0, 0, 255],
        [127, 0, 255],
        [255, 0, 255],
        [255, 0, 127],
    ];
    let [r, g, b] = rgb;
    let value = r.max(g).max(b);
    let pigment = match paint {
        1..=24 => HUES[usize::from((paint - 1) % 12)],
        25 => [75; 3],                                 // Black
        26 => [255; 3],                                // White
        27 => [175; 3],                                // Gray
        28 => [175, 105, 60],                          // Brown
        29 => return [value / 16; 3],                  // Shadow
        30 => return rgb.map(|channel| 255 - channel), // Negative
        _ => return rgb,
    };
    // Ordinary paints retain some neutral highlights. Deep paints replace
    // the entire hue, even on a nearly gray source.
    let base = if paint <= 12 { r.min(g).min(b) / 2 } else { 0 };
    pigment.map(|c| base + ((u16::from(value - base) * u16::from(c) + 127) / 255) as u8)
}

fn water_texel([r, _, b]: [u8; 3], water: Color) -> [u8; 3] {
    // Liquid_0 has a blue body (9, 61, 191). Remap the body and preserve
    // the three lighter crest shades and their original pixel coverage.
    let highlight = u16::from(r.saturating_sub(9));
    [water.r, water.g, water.b].map(|c| {
        let lit = c + ((u16::from(255 - c) * highlight) / 246) as u8;
        lit.saturating_add(b.saturating_sub(191) / 3)
    })
}

fn water_color(biome: Biome, underground: bool) -> Color {
    let [r, g, b] = match biome {
        Biome::Forest => [9, 61, 191],
        Biome::Snow => [103, 182, 235],
        Biome::Desert => [44, 169, 158],
        Biome::Ocean => [14, 107, 203],
        Biome::Jungle => [12, 151, 115],
        Biome::Corruption => [76, 39, 149],
        Biome::Crimson => [166, 25, 47],
        Biome::Hallow => [203, 73, 178],
        Biome::Mushroom => [52, 77, 214],
        Biome::Underworld => [49, 64, 123],
    };
    if underground {
        Color::rgba(r - r / 4, g - g / 4, b - b / 8, 148)
    } else {
        Color::rgba(r, g, b, 148)
    }
}

fn liquid_color(kind: LiquidKind, water: Color) -> Color {
    match kind {
        LiquidKind::None => Color::TRANSPARENT,
        LiquidKind::Water => water,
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

fn foliage(tree: TreeStyle, x: i16, y: i16) -> Option<(Asset, Frame)> {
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
            Asset::TreeTop(style),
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
                Asset::TreeTop(style),
                Frame::new(src, 8 - anchor, 16 - height),
            ))
        }
        44 | 66 => {
            let (sx, dx) = if x == 44 { (0, -24) } else { (42, 0) };
            let src = Rect::new(sx, (v + tree.group * 3) * 42, 40, 40);
            Some((Asset::TreeBranch(style), Frame::new(src, dx, -12)))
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

impl Draw<'_> {
    fn terrain(
        &mut self,
        asset: Asset,
        pos: IVec2,
        frame: Frame,
        style: Style,
        paint: u8,
    ) -> io::Result<()> {
        let origin = tile_origin(pos) + Vec2::new(frame.dx as f32, frame.dy as f32);
        let dst = project(&self.camera, origin, frame.src);
        if !dst.intersects(self.camera.viewport) {
            return Ok(());
        }
        let effect = if (1..=30).contains(&paint) {
            Effect::Paint(paint, frame.src)
        } else {
            Effect::Original
        };
        let required = matches!(asset, Asset::Tile(_) | Asset::Wall(_));
        if let Some(sheet) = self.compiler.ensure_texture(self.cache, asset, effect)? {
            let src = if effect == Effect::Original {
                frame.src
            } else {
                sheet.bounds()
            };
            self.sprite(sheet, src, dst, style);
        } else if required {
            return Err(Error::new(ErrorKind::NotFound, "missing terrain sheet"));
        }
        Ok(())
    }

    fn tile(&mut self, world: &WorldTiles, header: &WorldHeader, pos: IVec2) -> io::Result<()> {
        let cell = world.get(pos).unwrap();
        let Some(tile) = cell
            .active
            .filter(|_| !cell.has_coating(coating::INVISIBLE))
        else {
            return Ok(());
        };
        let id = tile.get();
        let style = Style {
            tint: if cell.actuated {
                Color::rgb(128, 128, 128)
            } else {
                Color::WHITE
            },
            light: self
                .compiler
                .lights
                .at(pos, cell.has_coating(coating::ILLUMINANT)),
            // Platforms have their diagonals drawn in the source sprite.
            slope: if id == 19 { Slope::Full } else { cell.slope },
            flip: false,
        };
        let mut piece = |asset, frame| self.terrain(asset, pos, frame, style, cell.tile_paint);
        if id == 314 {
            for index in [cell.frame_y, cell.frame_x] {
                if index < 0 {
                    continue;
                }
                piece(Asset::Tile(id), track_frame(index))?;
                if matches!(index, 4 | 5 | 8 | 9) {
                    let x = i32::from(matches!(index, 5 | 8)) * 18;
                    piece(
                        Asset::Tile(id),
                        Frame::new(Rect::new(x, 108, 16, 16), 0, 16),
                    )?;
                }
            }
            return Ok(());
        }
        let tree = tree_style(world, header, pos, cell, id);
        let leaves = tree.and_then(|tree| foliage(tree, cell.frame_x, cell.frame_y));
        if leaves.is_none() || id == 323 {
            piece(Asset::Tile(id), tile_frame(world, pos, cell, id, tree))?;
        }
        if let Some((asset, frame)) = leaves {
            piece(asset, frame)?;
        }
        Ok(())
    }

    fn liquid(
        &mut self,
        pos: IVec2,
        patch: LiquidPatch,
        phase: i32,
        water: Color,
    ) -> io::Result<()> {
        let id = match patch.kind {
            LiquidKind::None => return Ok(()),
            LiquidKind::Water => 0,
            LiquidKind::Lava => 1,
            LiquidKind::Honey => 11,
            LiquidKind::Shimmer => 14,
        };
        let mut dest = project(&self.camera, tile_origin(pos), Rect::new(0, 0, 16, 16));
        if dest.is_empty() {
            return Ok(());
        }
        let fraction = f32::from(patch.amount) / 255.;
        let height = ((dest.height as f32 * fraction).round() as u32).clamp(1, dest.height);
        dest.y = (dest.bottom() - i64::from(height)) as i32;
        dest.height = height;
        let mut light = self.compiler.lights.at(pos, false);
        for i in 0..2 {
            for c in 0..3 {
                let bottom = light[3 - i][c];
                light[i][c] = bottom + (light[i][c] - bottom) * fraction;
            }
        }
        let color = liquid_color(patch.kind, water);
        let effect = if id == 0 && color != water_color(Biome::Forest, false) {
            Effect::Water(color)
        } else {
            Effect::Original
        };
        let Some(sheet) = self
            .compiler
            .ensure_texture(self.cache, Asset::Liquid(id), effect)?
        else {
            self.solid(
                dest,
                Style {
                    light,
                    ..Style::tinted(color)
                },
            );
            return Ok(());
        };
        let x = if sheet.width >= 306 {
            phase.rem_euclid(17) * 18
        } else {
            0
        };
        let rows = (16. * fraction).ceil() as u32;
        let src = if patch.surface {
            Rect::new(x, 0, 16, rows)
        } else {
            Rect::new(x, 8, 16, 8)
        };
        let tint = if id == 14 {
            color
        } else {
            Color {
                a: color.a,
                ..Color::WHITE
            }
        };
        self.sprite(
            sheet,
            src,
            dest,
            Style {
                light,
                ..Style::tinted(tint)
            },
        );
        if id == 14 && patch.surface && sheet.height >= 52 {
            self.sprite(
                sheet,
                Rect::new(x, 36, 16, rows),
                dest,
                Style::tinted(Color::rgba(255, 235, 255, 170)),
            );
        }
        Ok(())
    }
}

fn centered_rect(center: Vec2, tex: Sheet, scale: f32) -> Rect {
    let width = (tex.width as f32 * scale).round() as u32;
    let height = (tex.height as f32 * scale).round() as u32;
    Rect::new(
        (center.x - width as f32 * 0.5).round() as i32,
        (center.y - height as f32 * 0.5).round() as i32,
        width,
        height,
    )
}

impl EntityCanvas for Draw<'_> {
    fn ordinary_npc(&mut self, npc: &NpcVisual) -> io::Result<()> {
        self.npc(npc)
    }

    fn begin_projectiles(&mut self) {
        self.layer = RenderLayer::Projectiles;
    }

    fn paint(&mut self, asset: EntityTexture, layout: impl FnOnce(Rect) -> Pose) -> io::Result<()> {
        let Some(sheet) = self.texture(Asset::Entity(asset))? else {
            if asset == EntityTexture::Dust {
                let pose = layout(Rect::new(0, 0, 4, 4));
                self.solid(pose.dest(&self.camera), Style::tinted(pose.tint));
            }
            return Ok(());
        };
        let p = layout(sheet.bounds());
        let dest = p.dest(&self.camera);
        let light = self.compiler.lights.entity(p.center, p.light);
        let style = Style {
            flip: p.flip,
            light: [light; 4],
            tint: p.tint,
            ..Style::WHITE
        };
        if p.angle == 0. {
            self.sprite(sheet, p.src, dest, style);
        } else if p.angle.is_finite() && !dest.is_empty() {
            // Rotate all atlas pieces around the original unsplit frame pivot.
            let first = self.frame.vertices.len();
            self.sprite_inner(sheet, p.src, dest, style, true);
            let cx = dest.x as f32 + dest.width as f32 * 0.5 + self.frame.viewport.x as f32;
            let cy = dest.y as f32 + dest.height as f32 * 0.5 + self.frame.viewport.y as f32;
            let (s, c) = p.angle.sin_cos();
            for v in &mut self.frame.vertices[first..] {
                let x = v.pos[0] - cx;
                let y = v.pos[1] - cy;
                v.pos = [cx + x * c - y * s, cy + x * s + y * c];
            }
        }
        Ok(())
    }

    fn combat(&mut self, t: &CombatText) -> io::Result<()> {
        let (font, color, outline) = text_style(t);
        let value = t.value.to_string();
        let center = self.camera.world_to_screen(t.position);
        // At most eleven distinct glyphs per font. Never cache an entire
        // damage value or a transient alpha/scale in the persistent atlas.
        let mut glyphs = Vec::with_capacity(value.len());
        let mut width = 0.;
        for ch in value.chars() {
            if let Some(glyph) = self.texture(Asset::Glyph(font, ch))? {
                let advance = glyph.width as f32 * t.scale;
                glyphs.push((glyph, width + advance * 0.5));
                width += advance;
            }
        }
        let r = (2. * t.scale).round().max(1.) as i32;
        let d = (r as f32 * std::f32::consts::FRAC_1_SQRT_2).round() as i32;
        for (dx, dy) in [
            (-r, 0),
            (r, 0),
            (0, -r),
            (0, r),
            (-d, -d),
            (-d, d),
            (d, -d),
            (d, d),
            (0, 0),
        ] {
            let style = Style::tinted(if dx == 0 && dy == 0 { color } else { outline });
            for &(glyph, x) in &glyphs {
                let at = center + Vec2::new(x - width * 0.5 + dx as f32, dy as f32);
                self.full(glyph, centered_rect(at, glyph, t.scale), style);
            }
        }
        Ok(())
    }
}

impl Draw<'_> {
    fn entities(&mut self, scene: &EntityScene) -> io::Result<()> {
        self.layer = RenderLayer::Entities;
        draw_entities(self, scene)?;
        if let Some(hud) = &scene.hud {
            self.layer = RenderLayer::Ui;
            self.hud(hud)?;
        }
        Ok(())
    }

    fn npc(&mut self, npc: &NpcVisual) -> io::Result<()> {
        let Some(sheet) = self.texture(Asset::Entity(EntityTexture::Npc(npc.npc_id)))? else {
            return Ok(());
        };
        let h = sheet
            .height
            .checked_div(u32::from(npc.frame_count))
            .filter(|&h| h > 0)
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "invalid NPC frame count"))?;
        let y = u32::from(npc.frame % npc.frame_count) * h;
        let mut src = Rect::new(0, y as i32, sheet.width, h);
        // Exclude the transparent frame separator from the foot pivot. Read
        // only the bottom rows of the packed frame, never decode another mip.
        let mut bottom = y;
        for piece in &self.compiler.pieces[sheet.first..sheet.end] {
            let Some(area) = piece.source.intersection(src) else {
                continue;
            };
            let r = piece.region;
            let pixels = self.compiler.atlas.page_pixels(r.page).unwrap();
            let stride = self.compiler.atlas.page_width() as usize * 4;
            for row in (area.y..area.bottom() as i32).rev() {
                let start =
                    (r.y as usize + (row - piece.source.y) as usize) * stride + r.x as usize * 4;
                if pixels[start..start + r.width as usize * 4]
                    .chunks_exact(4)
                    .any(|p| p[3] != 0)
                {
                    bottom = bottom.max(row as u32 + 1);
                    break;
                }
            }
        }
        if bottom == y {
            return Ok(());
        }
        src.height = bottom - y;
        let feet = npc.position + Vec2::new(npc.size.x * 0.5, npc.size.y);
        let origin = feet - Vec2::new(src.width as f32 * 0.5, src.height as f32);
        let dest = project(&self.camera, origin, src);
        let style = Style {
            flip: npc.facing_right != (npc.npc_id == 1),
            tint: npc.tint,
            light: [self
                .compiler
                .lights
                .entity(npc.position + npc.size * 0.5, npc.light); 4],
            ..Style::WHITE
        };
        self.sprite(sheet, src, dest, style);
        if let Some(hp) = npc.hp_ratio.filter(|hp| (0.0..1.0).contains(hp)) {
            let bar = self.texture(Asset::Ui("HealthBar2".into()))?;
            let bounds = bar.map_or(Rect::new(0, 0, 36, 6), Sheet::bounds);
            let pos = feet + Vec2::new(-(bounds.width as f32) * 0.5, 2.);
            let dst = project(&self.camera, pos, bounds);
            if let Some(bar) = bar {
                self.full(bar, dst, Style::WHITE);
            } else {
                self.solid(dst, Style::tinted(Color::BLACK));
            }
            let fill = self.texture(Asset::Ui("HealthBar1".into()))?;
            let mut src = fill.map_or(bounds, Sheet::bounds);
            src.width = (src.width as f32 * hp).round() as u32;
            let dst = project(&self.camera, pos, src);
            let style = Style::tinted(Color::rgb(((1. - hp) * 510.) as u8, (hp * 510.) as u8, 0));
            if let Some(fill) = fill {
                self.sprite(fill, src, dst, style);
            } else {
                self.solid(dst, style);
            }
        }
        Ok(())
    }

    fn number(&mut self, value: u16, mut pos: Vec2, scale: f32) -> io::Result<()> {
        for ch in value.to_string().chars() {
            let Some(glyph) = self.texture(Asset::Digit(ch))? else {
                continue;
            };
            let dst = centered_rect(
                pos + Vec2::new(glyph.width as f32 * scale * 0.5, 0.),
                glyph,
                scale,
            );
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)] {
                let tint = if (dx, dy) == (0, 0) {
                    Color::WHITE
                } else {
                    Color::BLACK
                };
                self.full(
                    glyph,
                    Rect::new(dst.x + dx, dst.y + dy, dst.width, dst.height),
                    Style::tinted(tint),
                );
            }
            pos.x += (glyph.width + 1) as f32 * scale;
        }
        Ok(())
    }

    fn hud(&mut self, hud: &VanillaHudState) -> io::Result<()> {
        let viewport = self.camera.viewport;
        let right = viewport.width as f32;
        let scale = (right / 800.).min(1.);
        let mut x = 20. * scale;
        for (i, &slot) in hud.hotbar.iter().enumerate() {
            let selected = i == hud.selected_slot;
            let (name, size, alpha) = if selected {
                ("Inventory_Back14", scale, 255)
            } else {
                ("Inventory_Back", scale * 0.75, 200)
            };
            let bg = self.texture(Asset::Ui(name.into()))?;
            let w = bg.map_or(52, |s| s.width) as f32;
            let center = Vec2::new(x + w * size * 0.5, 46. * scale);
            let dst = if let Some(bg) = bg {
                let dst = centered_rect(center, bg, size);
                self.full(bg, dst, Style::tinted(Color::rgba(255, 255, 255, alpha)));
                dst
            } else {
                let edge = (w * size).round() as u32;
                let dst = Rect::new(
                    x.round() as i32,
                    (center.y - edge as f32 * 0.5).round() as i32,
                    edge,
                    edge,
                );
                let tint = if selected {
                    Color::rgba(182, 145, 57, 220)
                } else {
                    Color::rgba(50, 60, 127, 175)
                };
                self.solid(dst, Style::tinted(tint));
                dst
            };
            x += (w + 4.) * size;
            let label_x = dst.x as f32 + 4. * size;
            if let Some((id, count)) = slot.filter(|&(_, count)| count != 0) {
                if let Some(item) = self.texture(Asset::Entity(EntityTexture::Item(id)))? {
                    let fit = (32. / item.width.max(item.height) as f32).min(1.);
                    self.full(item, centered_rect(center, item, fit * size), Style::WHITE);
                }
                if count > 1 {
                    self.number(
                        count,
                        Vec2::new(label_x, dst.bottom() as f32 - 9. * size),
                        size,
                    )?;
                }
            }
            self.number(
                (i as u16 + 1) % 10,
                Vec2::new(label_x, dst.y as f32 + 10. * size),
                size,
            )?;
        }
        for (mana, current, maximum) in [
            (false, hud.life, hud.max_life),
            (true, hud.mana, hud.max_mana),
        ] {
            for i in 0..(maximum.max(0) as u32).div_ceil(20) {
                let (name, offset) = if mana {
                    ("Mana", Vec2::new(-38., 42. + i as f32 * 28.))
                } else {
                    (
                        if i >= 20 { "Heart2" } else { "Heart" },
                        Vec2::new(-305. + (i % 10) as f32 * 26., 39. + (i / 10) as f32 * 26.),
                    )
                };
                let center = Vec2::new(right, 0.) + offset * scale;
                if center.y - 14. * scale >= viewport.height as f32 {
                    break;
                }
                let Some(icon) = self.texture(Asset::Ui(name.into()))? else {
                    break;
                };
                let fraction = (current.max(0) as u32).saturating_sub(i * 20).min(20) as f32 / 20.;
                let dst = centered_rect(center, icon, scale * (0.75 + 0.25 * fraction));
                self.full(
                    icon,
                    dst,
                    Style::tinted(Color::rgba(
                        255,
                        255,
                        255,
                        (64. + 191. * fraction).round() as u8,
                    )),
                );
            }
        }
        Ok(())
    }
}
