//! Tile, wall, and sprite batching with stable draw ordering.

use tr_core::{Color, Rect, Vec2};

/// Width and height of one world tile in pixels.
pub const TILE_SIZE: i32 = 16;

/// Width and height of one world tile in pixels as a floating-point value.
pub const TILE_SIZE_PX: f32 = 16.0;

/// A 2D camera mapping world pixels to viewport screen pixels.
///
/// `position` is the world-space pixel shown at the center of `viewport`.
/// Screen coordinates include the viewport origin, so a viewport starting at
/// `(0, 0)` maps the camera center to `(width / 2, height / 2)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2D {
    /// World-space pixel shown at the center of the viewport.
    pub position: Vec2,
    /// Uniform zoom factor. Non-finite or non-positive values act as `1.0`.
    pub zoom: f32,
    /// Screen-space viewport rectangle in pixels.
    pub viewport: Rect,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            zoom: 1.0,
            viewport: Rect::new(0, 0, 0, 0),
        }
    }
}

impl Camera2D {
    /// Construct a camera looking at `position` with the given zoom and viewport.
    pub const fn new(position: Vec2, zoom: f32, viewport: Rect) -> Self {
        Self {
            position,
            zoom,
            viewport,
        }
    }

    /// Zoom used by transforms, falling back to `1.0` for invalid input.
    pub fn effective_zoom(&self) -> f32 {
        if self.zoom.is_finite() && self.zoom > 0.0 {
            self.zoom
        } else {
            1.0
        }
    }

    /// Screen-space pixel at the center of the viewport.
    pub fn viewport_center(&self) -> Vec2 {
        Vec2::new(
            self.viewport.x as f32 + self.viewport.width as f32 * 0.5,
            self.viewport.y as f32 + self.viewport.height as f32 * 0.5,
        )
    }

    /// Map a world-space pixel position to an absolute screen-space pixel.
    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        let center = self.viewport_center();
        let zoom = self.effective_zoom();
        Vec2::new(
            center.x + (world.x - self.position.x) * zoom,
            center.y + (world.y - self.position.y) * zoom,
        )
    }

    /// Map an absolute screen-space pixel back to world space.
    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        let center = self.viewport_center();
        let zoom = self.effective_zoom();
        Vec2::new(
            self.position.x + (screen.x - center.x) / zoom,
            self.position.y + (screen.y - center.y) / zoom,
        )
    }

    /// Half-open bounds of the 16-by-16 pixel tiles touched by the viewport.
    ///
    /// The result is in world tile coordinates and expanded by `padding`
    /// tiles on every side. An empty viewport yields an empty rectangle.
    pub fn visible_tile_bounds(&self, padding: i32) -> Rect {
        self.visible_tile_bounds_for_size(TILE_SIZE_PX, padding)
    }

    /// Half-open tile bounds for an arbitrary tile size in pixels.
    ///
    /// `tile_size_px` falls back to 16 pixels when non-finite or non-positive.
    pub fn visible_tile_bounds_for_size(&self, tile_size_px: f32, padding: i32) -> Rect {
        if self.viewport.is_empty() {
            return Rect::new(0, 0, 0, 0);
        }

        let zoom = self.effective_zoom();
        let half_width = self.viewport.width as f32 * 0.5 / zoom;
        let half_height = self.viewport.height as f32 * 0.5 / zoom;
        let left = self.position.x - half_width;
        let top = self.position.y - half_height;
        let right = self.position.x + half_width;
        let bottom = self.position.y + half_height;

        let tile_size = if tile_size_px.is_finite() && tile_size_px > 0.0 {
            tile_size_px
        } else {
            TILE_SIZE_PX
        };

        let min_x = ((left / tile_size).floor() as i32).saturating_sub(padding);
        let min_y = ((top / tile_size).floor() as i32).saturating_sub(padding);
        let max_x = ((right / tile_size).ceil() as i32).saturating_add(padding);
        let max_y = ((bottom / tile_size).ceil() as i32).saturating_add(padding);
        let width = max_x.saturating_sub(min_x).max(0) as u32;
        let height = max_y.saturating_sub(min_y).max(0) as u32;
        Rect::new(min_x, min_y, width, height)
    }
}

/// Ordered draw layers from back to front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum RenderLayer {
    /// Sky and parallax background artwork.
    #[default]
    Background = 0,
    /// Background walls.
    Walls = 1,
    /// Liquids drawn behind tiles.
    LiquidsBack = 2,
    /// Solid tiles and slopes.
    Tiles = 3,
    /// Players, NPCs, and other entities.
    Entities = 4,
    /// Projectiles and combat effects.
    Projectiles = 5,
    /// Liquids drawn in front of tiles.
    LiquidsFront = 6,
    /// Light-map overlay geometry.
    LightingOverlay = 7,
    /// HUD and menu elements.
    Ui = 8,
}

impl RenderLayer {
    /// All layers in draw order.
    pub const ALL: [Self; 9] = [
        Self::Background,
        Self::Walls,
        Self::LiquidsBack,
        Self::Tiles,
        Self::Entities,
        Self::Projectiles,
        Self::LiquidsFront,
        Self::LightingOverlay,
        Self::Ui,
    ];

    /// Dense index from `0` (background) through `8` (UI).
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// A textured, tinted, optionally rotated screen-aligned quad in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexturedQuad {
    /// Destination bounds in world pixels before rotation around the center.
    pub dest: Rect,
    /// Minimum texture coordinate.
    pub uv_min: Vec2,
    /// Maximum texture coordinate.
    pub uv_max: Vec2,
    /// Straight-alpha tint multiplied with the sampled texel.
    pub tint: Color,
    /// Draw layer.
    pub layer: RenderLayer,
    /// Stable secondary ordering key within the layer.
    pub sort_key: i32,
    /// Mirror texture coordinates horizontally.
    pub flip_x: bool,
    /// Mirror texture coordinates vertically.
    pub flip_y: bool,
    /// Rotation around the center of `dest`, in radians.
    pub rotation_rad: f32,
}

impl Default for TexturedQuad {
    fn default() -> Self {
        Self {
            dest: Rect::new(0, 0, 0, 0),
            uv_min: Vec2::ZERO,
            uv_max: Vec2::new(1.0, 1.0),
            tint: Color::WHITE,
            layer: RenderLayer::Background,
            sort_key: 0,
            flip_x: false,
            flip_y: false,
            rotation_rad: 0.0,
        }
    }
}

impl TexturedQuad {
    /// Create an unflipped, unrotated white-tinted quad with sort key zero.
    pub const fn new(dest: Rect, uv_min: Vec2, uv_max: Vec2, layer: RenderLayer) -> Self {
        Self {
            dest,
            uv_min,
            uv_max,
            tint: Color::WHITE,
            layer,
            sort_key: 0,
            flip_x: false,
            flip_y: false,
            rotation_rad: 0.0,
        }
    }

    /// Set the straight-alpha tint.
    pub const fn with_tint(mut self, tint: Color) -> Self {
        self.tint = tint;
        self
    }

    /// Set the secondary ordering key within the layer.
    pub const fn with_sort_key(mut self, sort_key: i32) -> Self {
        self.sort_key = sort_key;
        self
    }

    /// Set horizontal and vertical UV mirroring.
    pub const fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    /// Set the rotation around the center of the destination bounds.
    pub const fn with_rotation(mut self, rotation_rad: f32) -> Self {
        self.rotation_rad = rotation_rad;
        self
    }

    fn uv_edges(&self) -> (f32, f32, f32, f32) {
        let u0 = if self.flip_x {
            self.uv_max.x
        } else {
            self.uv_min.x
        };
        let u1 = if self.flip_x {
            self.uv_min.x
        } else {
            self.uv_max.x
        };
        let v0 = if self.flip_y {
            self.uv_max.y
        } else {
            self.uv_min.y
        };
        let v1 = if self.flip_y {
            self.uv_min.y
        } else {
            self.uv_max.y
        };
        (u0, u1, v0, v1)
    }

    /// World positions of the corners ordered top-left, top-right, bottom-right,
    /// bottom-left, transformed by rotation and then by `camera`.
    fn screen_corners(&self, camera: &Camera2D) -> [Vec2; 4] {
        let width = self.dest.width as f32;
        let height = self.dest.height as f32;
        let center_x = self.dest.x as f32 + width * 0.5;
        let center_y = self.dest.y as f32 + height * 0.5;
        let half_width = width * 0.5;
        let half_height = height * 0.5;

        let (sin, cos) = if self.rotation_rad.is_finite() {
            self.rotation_rad.sin_cos()
        } else {
            (0.0, 1.0)
        };

        let rotate = |local_x: f32, local_y: f32| {
            let world = Vec2::new(
                center_x + local_x * cos - local_y * sin,
                center_y + local_x * sin + local_y * cos,
            );
            camera.world_to_screen(world)
        };

        [
            rotate(-half_width, -half_height),
            rotate(half_width, -half_height),
            rotate(half_width, half_height),
            rotate(-half_width, half_height),
        ]
    }
}

/// A screen-space vertex emitted for a batched quad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct QuadVertex {
    /// Screen-space position in viewport pixels.
    pub position: Vec2,
    /// Sampled texture coordinate.
    pub uv: Vec2,
    /// Straight RGBA tint normalized to `0.0..=1.0`.
    pub color: [f32; 4],
}

fn tint_to_f32(color: Color) -> [f32; 4] {
    [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        f32::from(color.a) / 255.0,
    ]
}

/// CPU-side ordered quad list ready for vertex and index expansion.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    quads: Vec<TexturedQuad>,
}

/// Equivalent name for [`DrawList`] emphasizing its batched-quad role.
pub type QuadBatch = DrawList;

impl DrawList {
    /// Create an empty draw list.
    pub const fn new() -> Self {
        Self { quads: Vec::new() }
    }

    /// Create an empty draw list with reserved quad capacity.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            quads: Vec::with_capacity(capacity),
        }
    }

    /// Append one quad at the end of the list.
    pub fn push(&mut self, quad: TexturedQuad) {
        self.quads.push(quad);
    }

    /// Append all quads from an iterator.
    pub fn extend<I: IntoIterator<Item = TexturedQuad>>(&mut self, quads: I) {
        self.quads.extend(quads);
    }

    /// Borrow the queued quads in their current order.
    pub fn quads(&self) -> &[TexturedQuad] {
        &self.quads
    }

    /// Number of queued quads.
    pub fn len(&self) -> usize {
        self.quads.len()
    }

    /// Whether the list contains no quads.
    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }

    /// Remove every queued quad.
    pub fn clear(&mut self) {
        self.quads.clear();
    }

    /// Sort stably by `(layer, sort_key)`, preserving insertion order on ties.
    pub fn sort_by_layer(&mut self) {
        self.quads.sort_by_key(|quad| (quad.layer, quad.sort_key));
    }

    /// Expand quads into screen-space vertices and triangle indices.
    ///
    /// Each quad emits four vertices and six `u32` indices.
    pub fn expand(&self, camera: &Camera2D) -> (Vec<QuadVertex>, Vec<u32>) {
        let mut vertices = Vec::with_capacity(self.quads.len() * 4);
        let mut indices = Vec::with_capacity(self.quads.len() * 6);
        self.expand_into(camera, &mut vertices, &mut indices);
        (vertices, indices)
    }

    /// Append expanded vertices and indices to existing buffers.
    ///
    /// Indices are relative to the combined vertex buffer, including vertices
    /// already present before this call.
    pub fn expand_into(
        &self,
        camera: &Camera2D,
        vertices: &mut Vec<QuadVertex>,
        indices: &mut Vec<u32>,
    ) {
        vertices.reserve(self.quads.len() * 4);
        indices.reserve(self.quads.len() * 6);

        for quad in &self.quads {
            let base = vertices.len() as u32;
            let corners = quad.screen_corners(camera);
            let (u0, u1, v0, v1) = quad.uv_edges();
            let color = tint_to_f32(quad.tint);
            let uvs = [
                Vec2::new(u0, v0),
                Vec2::new(u1, v0),
                Vec2::new(u1, v1),
                Vec2::new(u0, v1),
            ];

            for (position, uv) in corners.into_iter().zip(uvs) {
                vertices.push(QuadVertex {
                    position,
                    uv,
                    color,
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
}

/// Half-brick orientation used by tile UV clipping helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HalfBrick {
    /// The top half of the tile sprite and destination bounds.
    Top,
    /// The bottom half of the tile sprite and destination bounds.
    Bottom,
}

/// Clip a texture UV rectangle to the top or bottom half of a tile.
pub fn half_brick_uv_clip(uv_min: Vec2, uv_max: Vec2, half: HalfBrick) -> (Vec2, Vec2) {
    let mid_v = uv_min.y + (uv_max.y - uv_min.y) * 0.5;
    match half {
        HalfBrick::Top => (uv_min, Vec2::new(uv_max.x, mid_v)),
        HalfBrick::Bottom => (Vec2::new(uv_min.x, mid_v), uv_max),
    }
}

/// Clip destination bounds and UVs to a half-brick tile.
///
/// The top slice owns `height / 2` pixels and the bottom slice owns the
/// remaining pixels, with UVs split at the same proportion.
pub fn half_brick_split(
    dest: Rect,
    uv_min: Vec2,
    uv_max: Vec2,
    half: HalfBrick,
) -> (Rect, Vec2, Vec2) {
    let top_height = dest.height / 2;
    let bottom_height = dest.height - top_height;
    let ratio = if dest.height == 0 {
        0.0
    } else {
        top_height as f32 / dest.height as f32
    };
    let mid_v = uv_min.y + (uv_max.y - uv_min.y) * ratio;
    match half {
        HalfBrick::Top => (
            Rect::new(dest.x, dest.y, dest.width, top_height),
            uv_min,
            Vec2::new(uv_max.x, mid_v),
        ),
        HalfBrick::Bottom => {
            let y = dest
                .y
                .saturating_add(top_height.min(i32::MAX as u32) as i32);
            (
                Rect::new(dest.x, y, dest.width, bottom_height),
                Vec2::new(uv_min.x, mid_v),
                uv_max,
            )
        }
    }
}

/// Return a copy of `quad` clipped to the top or bottom half-brick slice.
pub fn half_brick_quad(quad: TexturedQuad, half: HalfBrick) -> TexturedQuad {
    let (dest, uv_min, uv_max) = half_brick_split(quad.dest, quad.uv_min, quad.uv_max, half);
    TexturedQuad {
        dest,
        uv_min,
        uv_max,
        ..quad
    }
}

/// Diagonal triangle shape of a sloped tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TileSlope {
    /// Triangle filling the top-left side, right angle at the top-left corner.
    TopLeft,
    /// Triangle filling the top-right side, right angle at the top-right corner.
    TopRight,
    /// Triangle filling the bottom-left side, right angle at the bottom-left corner.
    BottomLeft,
    /// Triangle filling the bottom-right side, right angle at the bottom-right corner.
    BottomRight,
}

/// A clipped tile vertex with normalized local coordinates and matching UV.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileVertex {
    /// Normalized geometry position within the tile, each axis in `0.0..=1.0`.
    pub local: Vec2,
    /// Texture coordinate corresponding to `local` inside the source UV rect.
    pub uv: Vec2,
}

fn local_to_uv(uv_min: Vec2, uv_max: Vec2, local: Vec2) -> Vec2 {
    Vec2::new(
        uv_min.x + (uv_max.x - uv_min.x) * local.x,
        uv_min.y + (uv_max.y - uv_min.y) * local.y,
    )
}

/// Build the three vertices of a sloped tile triangle with clipped UVs.
///
/// Vertices are ordered with consistent winding in y-down screen space. Each
/// local vertex maps linearly into `[uv_min, uv_max]`.
pub fn slope_uv_triangle(uv_min: Vec2, uv_max: Vec2, slope: TileSlope) -> [TileVertex; 3] {
    let locals = match slope {
        TileSlope::TopLeft => [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ],
        TileSlope::TopRight => [
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 0.0),
        ],
        TileSlope::BottomLeft => [
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
        ],
        TileSlope::BottomRight => [
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
        ],
    };
    locals.map(|local| TileVertex {
        local,
        uv: local_to_uv(uv_min, uv_max, local),
    })
}

/// Return only the clipped UVs of [`slope_uv_triangle`].
pub fn slope_uv_clip(uv_min: Vec2, uv_max: Vec2, slope: TileSlope) -> [Vec2; 3] {
    slope_uv_triangle(uv_min, uv_max, slope).map(|vertex| vertex.uv)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_vec_close(actual: Vec2, expected: Vec2) {
        assert_close(actual.x, expected.x);
        assert_close(actual.y, expected.y);
    }

    #[test]
    fn camera_transforms_round_trip_with_offset_viewport() {
        let camera = Camera2D::new(Vec2::new(100.0, 200.0), 2.0, Rect::new(10, 20, 400, 300));
        assert_vec_close(camera.viewport_center(), Vec2::new(210.0, 170.0));

        let world = Vec2::new(150.0, 250.0);
        let screen = camera.world_to_screen(world);
        assert_vec_close(screen, Vec2::new(310.0, 270.0));
        assert_vec_close(camera.screen_to_world(screen), world);

        let center_screen = camera.world_to_screen(camera.position);
        assert_vec_close(center_screen, Vec2::new(210.0, 170.0));
    }

    #[test]
    fn camera_recovers_from_invalid_zoom() {
        for zoom in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            let camera = Camera2D::new(Vec2::ZERO, zoom, Rect::new(0, 0, 100, 100));
            assert_close(camera.effective_zoom(), 1.0);
            let screen = camera.world_to_screen(Vec2::new(10.0, 20.0));
            assert_vec_close(screen, Vec2::new(60.0, 70.0));
        }
    }

    #[test]
    fn visible_tile_bounds_follow_camera_zoom_and_padding() {
        let camera = Camera2D::new(Vec2::new(160.0, 90.0), 1.0, Rect::new(0, 0, 320, 180));
        assert_eq!(camera.visible_tile_bounds(0), Rect::new(0, 0, 20, 12));
        assert_eq!(camera.visible_tile_bounds(2), Rect::new(-2, -2, 24, 16));

        let zoomed = Camera2D::new(Vec2::new(160.0, 90.0), 2.0, Rect::new(0, 0, 320, 180));
        assert_eq!(zoomed.visible_tile_bounds(0), Rect::new(5, 2, 10, 7));

        let centered = Camera2D::new(Vec2::ZERO, 1.0, Rect::new(0, 0, 16, 16));
        assert_eq!(centered.visible_tile_bounds(0), Rect::new(-1, -1, 2, 2));

        let empty = Camera2D::new(Vec2::ZERO, 1.0, Rect::new(4, 4, 0, 10));
        assert_eq!(empty.visible_tile_bounds(3), Rect::new(0, 0, 0, 0));

        let invalid_size = Camera2D::new(Vec2::new(160.0, 90.0), 1.0, Rect::new(0, 0, 320, 180));
        assert_eq!(
            invalid_size.visible_tile_bounds_for_size(-1.0, 0),
            Rect::new(0, 0, 20, 12)
        );
    }

    #[test]
    fn layers_are_ordered_back_to_front() {
        for pair in RenderLayer::ALL.windows(2) {
            assert!(pair[0] < pair[1]);
        }
        assert_eq!(RenderLayer::Background.index(), 0);
        assert_eq!(RenderLayer::Ui.index(), 8);
        assert_eq!(RenderLayer::default(), RenderLayer::Background);
    }

    #[test]
    fn quad_expansion_emits_expected_vertices_and_indices() {
        let quad = TexturedQuad::new(
            Rect::new(100, 200, 32, 16),
            Vec2::new(0.0, 0.25),
            Vec2::new(1.0, 0.75),
            RenderLayer::Tiles,
        )
        .with_tint(Color::rgba(255, 128, 0, 255));
        let mut list = DrawList::new();
        list.push(quad);

        let camera = Camera2D::new(Vec2::new(116.0, 208.0), 2.0, Rect::new(0, 0, 320, 180));
        let (vertices, indices) = list.expand(&camera);
        assert_eq!(vertices.len(), 4);
        assert_eq!(indices, vec![0, 1, 2, 0, 2, 3]);

        assert_vec_close(vertices[0].position, Vec2::new(128.0, 74.0));
        assert_vec_close(vertices[1].position, Vec2::new(192.0, 74.0));
        assert_vec_close(vertices[2].position, Vec2::new(192.0, 106.0));
        assert_vec_close(vertices[3].position, Vec2::new(128.0, 106.0));

        assert_vec_close(vertices[0].uv, Vec2::new(0.0, 0.25));
        assert_vec_close(vertices[1].uv, Vec2::new(1.0, 0.25));
        assert_vec_close(vertices[2].uv, Vec2::new(1.0, 0.75));
        assert_vec_close(vertices[3].uv, Vec2::new(0.0, 0.75));

        assert_close(vertices[0].color[0], 1.0);
        assert_close(vertices[0].color[1], 128.0 / 255.0);
        assert_close(vertices[0].color[2], 0.0);
        assert_close(vertices[0].color[3], 1.0);
    }

    #[test]
    fn flip_mirrors_uvs_without_moving_vertices() {
        let quad = TexturedQuad::new(
            Rect::new(0, 0, 16, 16),
            Vec2::new(0.1, 0.2),
            Vec2::new(0.9, 0.8),
            RenderLayer::Entities,
        )
        .with_flip(true, true);
        let mut list = DrawList::new();
        list.push(quad);

        let camera = Camera2D::new(Vec2::new(8.0, 8.0), 1.0, Rect::new(0, 0, 100, 100));
        let (vertices, _) = list.expand(&camera);

        assert_vec_close(vertices[0].uv, Vec2::new(0.9, 0.8));
        assert_vec_close(vertices[1].uv, Vec2::new(0.1, 0.8));
        assert_vec_close(vertices[2].uv, Vec2::new(0.1, 0.2));
        assert_vec_close(vertices[3].uv, Vec2::new(0.9, 0.2));
        assert_vec_close(vertices[0].position, Vec2::new(42.0, 42.0));
    }

    #[test]
    fn rotation_happens_around_dest_center() {
        let quad = TexturedQuad::new(
            Rect::new(0, 0, 16, 16),
            Vec2::ZERO,
            Vec2::new(1.0, 1.0),
            RenderLayer::Tiles,
        )
        .with_rotation(std::f32::consts::FRAC_PI_2);
        let mut list = DrawList::new();
        list.push(quad);

        let camera = Camera2D::new(Vec2::ZERO, 1.0, Rect::new(0, 0, 100, 100));
        let (vertices, _) = list.expand(&camera);
        assert_vec_close(vertices[0].position, Vec2::new(66.0, 50.0));
        assert_vec_close(vertices[1].position, Vec2::new(66.0, 66.0));
        assert_vec_close(vertices[2].position, Vec2::new(50.0, 66.0));
        assert_vec_close(vertices[3].position, Vec2::new(50.0, 50.0));
    }

    #[test]
    fn non_finite_rotation_is_treated_as_zero() {
        let quad = TexturedQuad::new(
            Rect::new(0, 0, 16, 16),
            Vec2::ZERO,
            Vec2::new(1.0, 1.0),
            RenderLayer::Tiles,
        )
        .with_rotation(f32::NAN);
        let mut list = DrawList::new();
        list.push(quad);

        let camera = Camera2D::new(Vec2::new(8.0, 8.0), 1.0, Rect::new(0, 0, 100, 100));
        let (vertices, _) = list.expand(&camera);
        assert_vec_close(vertices[0].position, Vec2::new(42.0, 42.0));
    }

    #[test]
    fn sorting_is_stable_by_layer_and_sort_key() {
        let make = |layer, sort_key, x| {
            TexturedQuad::new(
                Rect::new(x, 0, 4, 4),
                Vec2::ZERO,
                Vec2::new(1.0, 1.0),
                layer,
            )
            .with_sort_key(sort_key)
        };
        let mut list = DrawList::new();
        list.push(make(RenderLayer::Entities, 5, 1));
        list.push(make(RenderLayer::Tiles, 2, 2));
        list.push(make(RenderLayer::Entities, 5, 3));
        list.push(make(RenderLayer::Ui, 0, 4));
        list.push(make(RenderLayer::Tiles, 1, 5));
        list.push(make(RenderLayer::Background, 9, 6));

        list.sort_by_layer();
        let order: Vec<i32> = list.quads().iter().map(|quad| quad.dest.x).collect();
        assert_eq!(order, vec![6, 5, 2, 1, 3, 4]);
    }

    #[test]
    fn expansion_into_existing_buffers_offsets_indices() {
        let mut list = DrawList::new();
        list.push(TexturedQuad::new(
            Rect::new(0, 0, 16, 16),
            Vec2::ZERO,
            Vec2::new(1.0, 1.0),
            RenderLayer::Tiles,
        ));
        let camera = Camera2D::new(Vec2::new(8.0, 8.0), 1.0, Rect::new(0, 0, 64, 64));
        let mut vertices = vec![QuadVertex::default()];
        let mut indices = Vec::new();

        list.expand_into(&camera, &mut vertices, &mut indices);
        assert_eq!(vertices.len(), 5);
        assert_eq!(indices, vec![1, 2, 3, 1, 3, 4]);
    }

    #[test]
    fn clear_and_metadata_work() {
        let mut list = DrawList::with_capacity(2);
        assert!(list.is_empty());
        list.push(TexturedQuad::default());
        assert_eq!(list.len(), 1);
        list.clear();
        assert!(list.is_empty());
        list.extend([TexturedQuad::default()]);
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn half_brick_helpers_split_destination_and_uvs() {
        let dest = Rect::new(10, 20, 16, 16);
        let (top_dest, top_min, top_max) = half_brick_split(
            dest,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            HalfBrick::Top,
        );
        assert_eq!(top_dest, Rect::new(10, 20, 16, 8));
        assert_vec_close(top_min, Vec2::new(0.0, 0.0));
        assert_vec_close(top_max, Vec2::new(1.0, 0.5));

        let (bottom_dest, bottom_min, bottom_max) = half_brick_split(
            dest,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            HalfBrick::Bottom,
        );
        assert_eq!(bottom_dest, Rect::new(10, 28, 16, 8));
        assert_vec_close(bottom_min, Vec2::new(0.0, 0.5));
        assert_vec_close(bottom_max, Vec2::new(1.0, 1.0));

        let (uv_min, uv_max) =
            half_brick_uv_clip(Vec2::new(0.25, 0.2), Vec2::new(0.75, 0.8), HalfBrick::Top);
        assert_vec_close(uv_min, Vec2::new(0.25, 0.2));
        assert_vec_close(uv_max, Vec2::new(0.75, 0.5));

        let odd_dest = Rect::new(0, 0, 8, 15);
        let (odd_bottom, odd_min, _) = half_brick_split(
            odd_dest,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            HalfBrick::Bottom,
        );
        assert_eq!(odd_bottom, Rect::new(0, 7, 8, 8));
        assert_vec_close(odd_min, Vec2::new(0.0, 7.0 / 15.0));

        let quad = TexturedQuad::new(
            dest,
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            RenderLayer::Tiles,
        );
        let clipped = half_brick_quad(quad, HalfBrick::Top);
        assert_eq!(clipped.dest, Rect::new(10, 20, 16, 8));
        assert_vec_close(clipped.uv_max, Vec2::new(1.0, 0.5));
        assert_eq!(clipped.layer, RenderLayer::Tiles);
    }

    #[test]
    fn slope_helpers_clip_uvs_to_triangles() {
        let uv_min = Vec2::new(0.25, 0.5);
        let uv_max = Vec2::new(0.75, 1.0);

        let top_left = slope_uv_triangle(uv_min, uv_max, TileSlope::TopLeft);
        let local: Vec<Vec2> = top_left.iter().map(|vertex| vertex.local).collect();
        assert_eq!(
            local,
            vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0)
            ]
        );
        assert_vec_close(top_left[0].uv, Vec2::new(0.25, 0.5));
        assert_vec_close(top_left[1].uv, Vec2::new(0.75, 0.5));
        assert_vec_close(top_left[2].uv, Vec2::new(0.25, 1.0));

        for slope in [
            TileSlope::TopLeft,
            TileSlope::TopRight,
            TileSlope::BottomLeft,
            TileSlope::BottomRight,
        ] {
            let triangle = slope_uv_triangle(uv_min, uv_max, slope);
            let uvs = slope_uv_clip(uv_min, uv_max, slope);
            for (vertex, uv) in triangle.iter().zip(uvs) {
                assert_vec_close(vertex.uv, uv);
                assert!(vertex.local.x >= 0.0 && vertex.local.x <= 1.0);
                assert!(vertex.local.y >= 0.0 && vertex.local.y <= 1.0);
            }
        }

        let top_right = slope_uv_triangle(uv_min, uv_max, TileSlope::TopRight);
        assert_vec_close(top_right[0].local, Vec2::new(1.0, 0.0));
        assert_vec_close(top_right[1].local, Vec2::new(1.0, 1.0));
        assert_vec_close(top_right[2].local, Vec2::new(0.0, 0.0));
    }
}
