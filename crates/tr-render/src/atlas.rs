//! GPU-ready skyline texture atlas packer and flat vertex/index frame compiler.

use std::collections::HashMap;
use std::fmt;

use tr_core::{Color, Rect, Vec2};

use crate::batch::{Camera2D, DrawList, RenderLayer, TexturedQuad};
use crate::lighting::{LightBuffer, LightingMode};

/// Default square atlas page size in pixels.
pub const DEFAULT_PAGE_SIZE: u32 = 2048;

/// Border thickness (in texels) extruded around every packed sprite.
pub const PADDING: u32 = 1;

/// Number of bytes in one serialized [`GpuVertex`].
pub const GPU_VERTEX_SIZE: usize = 44;

/// Logical texture source key for an atlas entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AtlasKey {
    /// Tile sprite identifier.
    Tile(u16),
    /// Wall sprite identifier.
    Wall(u16),
    /// NPC sprite identifier.
    Npc(u16),
    /// Item sprite identifier.
    Item(u16),
    /// Projectile sprite identifier.
    Projectile(u16),
    /// Tree top sprite identifier.
    TreeTop(u16),
    /// Tree branch sprite identifier.
    TreeBranch(u16),
    /// Caller-defined texture identifier.
    Custom(u32),
}

/// Normalized texture coordinates in the `[0.0, 1.0]` range.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UvRect {
    /// Minimum horizontal texture coordinate.
    pub u_min: f32,
    /// Minimum vertical texture coordinate.
    pub v_min: f32,
    /// Maximum horizontal texture coordinate.
    pub u_max: f32,
    /// Maximum vertical texture coordinate.
    pub v_max: f32,
}

impl UvRect {
    /// Construct a normalized UV rectangle.
    pub const fn new(u_min: f32, v_min: f32, u_max: f32, v_max: f32) -> Self {
        Self {
            u_min,
            v_min,
            u_max,
            v_max,
        }
    }

    /// Minimum corner as a [`Vec2`].
    pub const fn uv_min(&self) -> Vec2 {
        Vec2::new(self.u_min, self.v_min)
    }

    /// Maximum corner as a [`Vec2`].
    pub const fn uv_max(&self) -> Vec2 {
        Vec2::new(self.u_max, self.v_max)
    }

    /// Alias for [`Self::uv_min`].
    pub const fn min(&self) -> Vec2 {
        self.uv_min()
    }

    /// Alias for [`Self::uv_max`].
    pub const fn max(&self) -> Vec2 {
        self.uv_max()
    }

    /// Normalized width of the UV rectangle.
    pub fn width(&self) -> f32 {
        self.u_max - self.u_min
    }

    /// Normalized height of the UV rectangle.
    pub fn height(&self) -> f32 {
        self.v_max - self.v_min
    }

    /// Whether the UV rectangle has zero area.
    pub fn is_empty(&self) -> bool {
        self.u_max <= self.u_min || self.v_max <= self.v_min
    }
}

impl From<UvRect> for (Vec2, Vec2) {
    fn from(uv: UvRect) -> Self {
        (uv.uv_min(), uv.uv_max())
    }
}

/// Location and UV bounds of one packed sprite on an atlas page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AtlasRegion {
    /// Zero-based atlas page index.
    pub page: u16,
    /// Content left edge in page pixels (excluding the extruded border).
    pub x: u32,
    /// Content top edge in page pixels (excluding the extruded border).
    pub y: u32,
    /// Content width in pixels.
    pub width: u32,
    /// Content height in pixels.
    pub height: u32,
    /// Normalized UV bounds covering the content area.
    pub uv: UvRect,
}

impl AtlasRegion {
    /// Minimum content UV coordinate.
    pub const fn uv_min(&self) -> Vec2 {
        self.uv.uv_min()
    }

    /// Maximum content UV coordinate.
    pub const fn uv_max(&self) -> Vec2 {
        self.uv.uv_max()
    }
}

/// Errors produced while packing sprites into a [`TextureAtlas`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtlasError {
    /// The atlas page dimensions were zero or too large to allocate.
    InvalidPageSize {
        /// Requested page width.
        width: u32,
        /// Requested page height.
        height: u32,
    },
    /// A sprite had a zero width or height.
    InvalidSpriteSize {
        /// Requested sprite width.
        width: u32,
        /// Requested sprite height.
        height: u32,
    },
    /// The RGBA buffer length did not match `width * height * 4`.
    BufferLengthMismatch {
        /// Required byte length.
        expected: usize,
        /// Supplied byte length.
        actual: usize,
    },
    /// The sprite plus its extruded padding does not fit on an empty page.
    SpriteTooLarge {
        /// Requested sprite width.
        width: u32,
        /// Requested sprite height.
        height: u32,
        /// Atlas page width.
        page_width: u32,
        /// Atlas page height.
        page_height: u32,
    },
    /// The key was already packed into this atlas.
    DuplicateKey(AtlasKey),
    /// No more atlas pages can be addressed with a `u16` page index.
    PageLimitReached,
}

impl fmt::Display for AtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPageSize { width, height } => {
                write!(f, "invalid atlas page size {width}x{height}")
            }
            Self::InvalidSpriteSize { width, height } => {
                write!(f, "invalid sprite size {width}x{height}")
            }
            Self::BufferLengthMismatch { expected, actual } => write!(
                f,
                "sprite RGBA buffer length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::SpriteTooLarge {
                width,
                height,
                page_width,
                page_height,
            } => write!(
                f,
                "sprite {width}x{height} plus padding does not fit in {page_width}x{page_height} page"
            ),
            Self::DuplicateKey(key) => write!(f, "atlas key already packed: {key:?}"),
            Self::PageLimitReached => write!(f, "atlas reached the maximum of 65536 pages"),
        }
    }
}

impl std::error::Error for AtlasError {}

/// Conversion trait allowing [`TextureAtlas::new`] to accept either a square
/// size (`u32`) or explicit `(width, height)` / `[width, height]` dimensions.
pub trait IntoAtlasPageSize {
    /// Convert into `(width, height)`.
    fn into_atlas_page_size(self) -> (u32, u32);
}

impl IntoAtlasPageSize for u32 {
    fn into_atlas_page_size(self) -> (u32, u32) {
        (self, self)
    }
}

impl IntoAtlasPageSize for (u32, u32) {
    fn into_atlas_page_size(self) -> (u32, u32) {
        self
    }
}

impl IntoAtlasPageSize for [u32; 2] {
    fn into_atlas_page_size(self) -> (u32, u32) {
        (self[0], self[1])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SkylineSegment {
    x: u32,
    y: u32,
    width: u32,
}

#[derive(Clone, Debug)]
struct AtlasPage {
    #[cfg(feature = "gpu")]
    revision: std::sync::Arc<()>,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    skyline: Vec<SkylineSegment>,
}

impl AtlasPage {
    fn new(width: u32, height: u32) -> Self {
        let pixel_count = width as usize * height as usize;
        Self {
            #[cfg(feature = "gpu")]
            revision: std::sync::Arc::default(),
            width,
            height,
            pixels: vec![0; pixel_count.saturating_mul(4)],
            skyline: vec![SkylineSegment { x: 0, y: 0, width }],
        }
    }

    /// Find the lowest, then leftmost, free rectangle that fits `w` by `h`.
    fn find_position(&self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0 || h == 0 || w > self.width || h > self.height {
            return None;
        }

        let mut best: Option<(u32, u32)> = None;
        for (index, segment) in self.skyline.iter().enumerate() {
            let x = segment.x;
            let Some(x_end) = x.checked_add(w) else {
                continue;
            };
            if x_end > self.width {
                continue;
            }

            let mut y = 0u32;
            for other in &self.skyline[index..] {
                if other.x >= x_end {
                    break;
                }
                y = y.max(other.y);
            }

            let Some(top) = y.checked_add(h) else {
                continue;
            };
            if top > self.height {
                continue;
            }

            let candidate = (x, y);
            best = match best {
                Some((bx, by)) if (by, bx) <= (y, x) => Some((bx, by)),
                _ => Some(candidate),
            };
        }
        best
    }

    /// Reserve a placed rectangle and update the skyline profile.
    fn reserve(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let x_end = x + w;
        let top = y + h;
        let mut updated = Vec::with_capacity(self.skyline.len() + 2);

        for segment in &self.skyline {
            let seg_end = segment.x + segment.width;
            if seg_end <= x {
                push_merged_segment(&mut updated, *segment);
            } else if segment.x < x {
                push_merged_segment(
                    &mut updated,
                    SkylineSegment {
                        x: segment.x,
                        y: segment.y,
                        width: x - segment.x,
                    },
                );
            }
        }

        push_merged_segment(
            &mut updated,
            SkylineSegment {
                x,
                y: top,
                width: w,
            },
        );

        for segment in &self.skyline {
            let seg_end = segment.x + segment.width;
            if segment.x >= x_end {
                push_merged_segment(&mut updated, *segment);
            } else if seg_end > x_end {
                push_merged_segment(
                    &mut updated,
                    SkylineSegment {
                        x: x_end,
                        y: segment.y,
                        width: seg_end - x_end,
                    },
                );
            }
        }

        self.skyline = updated;
    }

    /// Copy a sprite and its 1px extruded border into this page.
    fn blit_sprite(
        &mut self,
        content_x: u32,
        content_y: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let page_width = self.width as usize;
        let dst_x0 = content_x as usize - PADDING as usize;
        let dst_y0 = content_y as usize - PADDING as usize;
        let src_w = width as usize;
        let src_h = height as usize;

        for by in 0..src_h + 2 * PADDING as usize {
            let src_y = by.saturating_sub(PADDING as usize).min(src_h - 1);
            let dst_row = (dst_y0 + by) * page_width + dst_x0;
            for bx in 0..src_w + 2 * PADDING as usize {
                let src_x = bx.saturating_sub(PADDING as usize).min(src_w - 1);
                let src_offset = (src_y * src_w + src_x) * 4;
                let dst_offset = (dst_row + bx) * 4;
                self.pixels[dst_offset..dst_offset + 4]
                    .copy_from_slice(&rgba[src_offset..src_offset + 4]);
            }
        }
    }
}

fn push_merged_segment(segments: &mut Vec<SkylineSegment>, segment: SkylineSegment) {
    if segment.width == 0 {
        return;
    }
    if let Some(last) = segments.last_mut() {
        if last.y == segment.y && last.x + last.width == segment.x {
            last.width += segment.width;
            return;
        }
    }
    segments.push(segment);
}

/// A dynamic, multi-page RGBA8 texture atlas using a skyline packer.
#[derive(Clone, Debug)]
pub struct TextureAtlas {
    page_width: u32,
    page_height: u32,
    pages: Vec<AtlasPage>,
    entries: HashMap<AtlasKey, AtlasRegion>,
    dirty_pages: Vec<u16>,
}

impl Default for TextureAtlas {
    fn default() -> Self {
        Self::new(DEFAULT_PAGE_SIZE)
    }
}

impl TextureAtlas {
    /// Create an empty atlas with square pages of `page_size` pixels.
    ///
    /// Explicit dimensions can also be passed as `(width, height)` or
    /// `[width, height]`.
    pub fn new(size: impl IntoAtlasPageSize) -> Self {
        let (width, height) = size.into_atlas_page_size();
        Self::try_with_dimensions(width, height).expect("invalid texture atlas page size")
    }

    /// Create an empty atlas with square pages of `page_size` pixels.
    pub fn with_page_size(page_size: u32) -> Self {
        Self::new(page_size)
    }

    /// Create an empty atlas with explicit page dimensions.
    pub fn with_dimensions(width: u32, height: u32) -> Self {
        Self::try_with_dimensions(width, height).expect("invalid texture atlas page dimensions")
    }

    /// Fallible constructor with explicit page dimensions.
    pub fn try_with_dimensions(width: u32, height: u32) -> Result<Self, AtlasError> {
        if width == 0 || height == 0 {
            return Err(AtlasError::InvalidPageSize { width, height });
        }
        let valid = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4))
            .is_some();
        if !valid {
            return Err(AtlasError::InvalidPageSize { width, height });
        }
        Ok(Self {
            page_width: width,
            page_height: height,
            pages: Vec::new(),
            entries: HashMap::new(),
            dirty_pages: Vec::new(),
        })
    }

    /// Page width in pixels.
    pub const fn page_width(&self) -> u32 {
        self.page_width
    }

    /// Page height in pixels.
    pub const fn page_height(&self) -> u32 {
        self.page_height
    }

    /// Page dimensions as `(width, height)`.
    pub const fn page_dimensions(&self) -> (u32, u32) {
        (self.page_width, self.page_height)
    }

    /// Number of allocated pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Whether no pages have been allocated yet.
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Borrow the raw row-major RGBA8 pixels of one page.
    pub fn page_pixels(&self, page: u16) -> Option<&[u8]> {
        self.pages
            .get(usize::from(page))
            .map(|p| p.pixels.as_slice())
    }

    /// Read one RGBA8 pixel from a page.
    pub fn pixel(&self, page: u16, x: u32, y: u32) -> Option<[u8; 4]> {
        let atlas_page = self.pages.get(usize::from(page))?;
        if x >= atlas_page.width || y >= atlas_page.height {
            return None;
        }
        let offset = (y as usize * atlas_page.width as usize + x as usize) * 4;
        let pixels = &atlas_page.pixels;
        Some([
            pixels[offset],
            pixels[offset + 1],
            pixels[offset + 2],
            pixels[offset + 3],
        ])
    }

    /// Pages modified since the last [`Self::take_dirty_pages`], sorted and unique.
    pub fn dirty_pages(&self) -> &[u16] {
        &self.dirty_pages
    }

    /// Return and clear the sorted list of pages modified since the last call.
    pub fn take_dirty_pages(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.dirty_pages)
    }

    /// Look up a previously packed region by key.
    pub fn get(&self, key: AtlasKey) -> Option<&AtlasRegion> {
        self.entries.get(&key)
    }

    /// Look up a previously packed region by key, copied by value.
    pub fn get_region(&self, key: AtlasKey) -> Option<AtlasRegion> {
        self.entries.get(&key).copied()
    }

    /// All packed key/region pairs.
    pub fn entries(&self) -> impl Iterator<Item = (AtlasKey, AtlasRegion)> + '_ {
        self.entries.iter().map(|(key, region)| (*key, *region))
    }

    // Each renderer can detect stale pages even after another renderer has
    // consumed the dirty list, or when swapping between same-sized atlases.
    #[cfg(feature = "gpu")]
    pub(crate) fn page_revision(&self, page: u16) -> &std::sync::Arc<()> {
        &self.pages[usize::from(page)].revision
    }

    fn mark_dirty(&mut self, page: u16) {
        #[cfg(feature = "gpu")]
        std::sync::Arc::make_mut(&mut self.pages[usize::from(page)].revision);
        if let Err(index) = self.dirty_pages.binary_search(&page) {
            self.dirty_pages.insert(index, page);
        }
    }

    fn uv_rect(&self, x: u32, y: u32, width: u32, height: u32) -> UvRect {
        let page_w = self.page_width as f32;
        let page_h = self.page_height as f32;
        UvRect::new(
            x as f32 / page_w,
            y as f32 / page_h,
            x.saturating_add(width) as f32 / page_w,
            y.saturating_add(height) as f32 / page_h,
        )
    }

    /// Pack an RGBA8 sprite, allocating a new page when existing pages are full.
    ///
    /// The returned region coordinates point to the sprite content. A 1-pixel
    /// border around the content is filled with copies of the sprite's edge
    /// texels on every page.
    pub fn pack_rgba(
        &mut self,
        key: AtlasKey,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<AtlasRegion, AtlasError> {
        if width == 0 || height == 0 {
            return Err(AtlasError::InvalidSpriteSize { width, height });
        }

        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|count| count.checked_mul(4))
            .ok_or(AtlasError::InvalidSpriteSize { width, height })?;
        if rgba.len() != expected {
            return Err(AtlasError::BufferLengthMismatch {
                expected,
                actual: rgba.len(),
            });
        }
        if self.entries.contains_key(&key) {
            return Err(AtlasError::DuplicateKey(key));
        }

        let footprint_w = width.saturating_add(2 * PADDING);
        let footprint_h = height.saturating_add(2 * PADDING);
        if footprint_w > self.page_width || footprint_h > self.page_height {
            return Err(AtlasError::SpriteTooLarge {
                width,
                height,
                page_width: self.page_width,
                page_height: self.page_height,
            });
        }

        let mut chosen: Option<(usize, u32, u32)> = None;
        for (page_index, page) in self.pages.iter().enumerate() {
            if let Some((slot_x, slot_y)) = page.find_position(footprint_w, footprint_h) {
                chosen = Some((page_index, slot_x, slot_y));
                break;
            }
        }

        let (page_index, slot_x, slot_y) = match chosen {
            Some((page_index, slot_x, slot_y)) => {
                let page = &mut self.pages[page_index];
                page.reserve(slot_x, slot_y, footprint_w, footprint_h);
                (page_index, slot_x, slot_y)
            }
            None => {
                if self.pages.len() > usize::from(u16::MAX) {
                    return Err(AtlasError::PageLimitReached);
                }
                let mut page = AtlasPage::new(self.page_width, self.page_height);
                let Some((slot_x, slot_y)) = page.find_position(footprint_w, footprint_h) else {
                    return Err(AtlasError::SpriteTooLarge {
                        width,
                        height,
                        page_width: self.page_width,
                        page_height: self.page_height,
                    });
                };
                page.reserve(slot_x, slot_y, footprint_w, footprint_h);
                let page_index = self.pages.len();
                self.pages.push(page);
                (page_index, slot_x, slot_y)
            }
        };

        let page_u16 = u16::try_from(page_index).map_err(|_| AtlasError::PageLimitReached)?;
        let content_x = slot_x + PADDING;
        let content_y = slot_y + PADDING;
        let page = &mut self.pages[page_index];
        page.blit_sprite(content_x, content_y, width, height, rgba);
        let uv = self.uv_rect(content_x, content_y, width, height);
        let region = AtlasRegion {
            page: page_u16,
            x: content_x,
            y: content_y,
            width,
            height,
            uv,
        };
        self.entries.insert(key, region);
        self.mark_dirty(page_u16);
        Ok(region)
    }

    /// Compute normalized UVs for a sub-rectangle of a packed region.
    ///
    /// `src_x`, `src_y`, `src_w`, and `src_h` are pixel offsets inside the
    /// sprite content. Rectangles extending past the region are clamped.
    pub fn sub_uv(
        &self,
        region: &AtlasRegion,
        src_x: u32,
        src_y: u32,
        src_w: u32,
        src_h: u32,
    ) -> UvRect {
        let local_x = src_x.min(region.width);
        let local_y = src_y.min(region.height);
        let local_w = src_w.min(region.width - local_x);
        let local_h = src_h.min(region.height - local_y);
        self.uv_rect(
            region.x.saturating_add(local_x),
            region.y.saturating_add(local_y),
            local_w,
            local_h,
        )
    }
}

/// A GPU vertex ready for a flat interleaved vertex buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuVertex {
    /// Viewport-space position in pixels.
    pub pos: [f32; 2],
    /// Normalized atlas texture coordinate.
    pub uv: [f32; 2],
    /// Straight RGBA tint normalized to `0.0..=1.0`.
    pub color: [f32; 4],
    /// Per-corner RGB light value.
    pub light: [f32; 3],
}

impl GpuVertex {
    /// Serialized vertex size in bytes (11 `f32` values).
    pub const SIZE_BYTES: usize = GPU_VERTEX_SIZE;
    /// Interleaved vertex buffer stride in bytes.
    pub const STRIDE: usize = GPU_VERTEX_SIZE;

    /// Serialize fields in order as little-endian bytes without `unsafe`.
    pub fn to_le_bytes(&self) -> [u8; GPU_VERTEX_SIZE] {
        let fields = [
            self.pos[0],
            self.pos[1],
            self.uv[0],
            self.uv[1],
            self.color[0],
            self.color[1],
            self.color[2],
            self.color[3],
            self.light[0],
            self.light[1],
            self.light[2],
        ];
        let mut out = [0u8; GPU_VERTEX_SIZE];
        for (index, value) in fields.into_iter().enumerate() {
            let offset = index * 4;
            out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        out
    }

    /// Alias for [`Self::to_le_bytes`] returning a byte array by value.
    pub fn as_bytes(&self) -> [u8; GPU_VERTEX_SIZE] {
        self.to_le_bytes()
    }

    /// Append this vertex's little-endian bytes to `out`.
    pub fn write_le_bytes(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

/// Pack all vertices as little-endian bytes for GPU buffer upload.
pub fn pack_vertices_le(vertices: &[GpuVertex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vertices.len().saturating_mul(GPU_VERTEX_SIZE));
    for vertex in vertices {
        vertex.write_le_bytes(&mut out);
    }
    out
}

/// Pack all indices as little-endian `u32` bytes for GPU buffer upload.
pub fn pack_indices_le(indices: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(indices.len().saturating_mul(4));
    for index in indices {
        out.extend_from_slice(&index.to_le_bytes());
    }
    out
}

/// One contiguous run of indices sharing a render layer and atlas page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuDrawBatch {
    /// Draw layer for all quads in this batch.
    pub layer: RenderLayer,
    /// Atlas page texture bound for this batch.
    pub atlas_page: u16,
    /// First index in the compiled index buffer.
    pub index_offset: u32,
    /// Number of indices in this batch (a multiple of 6).
    pub index_count: u32,
}

impl GpuDrawBatch {
    /// Exclusive end offset in the compiled index buffer.
    pub const fn index_end(&self) -> u32 {
        self.index_offset.saturating_add(self.index_count)
    }

    /// Index range covered by this batch.
    pub const fn index_range(&self) -> std::ops::Range<u32> {
        self.index_offset..self.index_end()
    }
}

/// A complete flattened frame ready for GPU upload and batched draw calls.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledFrame {
    /// Screen viewport rectangle in pixels.
    pub viewport: Rect,
    /// Normalized RGBA clear color.
    pub clear_color: [f32; 4],
    /// Interleaved vertex data.
    pub vertices: Vec<GpuVertex>,
    /// Triangle-list indices into `vertices`.
    pub indices: Vec<u32>,
    /// Coalesced draw batches ordered by `(layer, atlas_page)`.
    pub batches: Vec<GpuDrawBatch>,
    /// Width of the optional packed light texture in texels.
    pub light_tex_width: u32,
    /// Height of the optional packed light texture in texels.
    pub light_tex_height: u32,
    /// Row-major RGBA8 light texture bytes, or empty when unlit.
    pub light_rgba8: Vec<u8>,
}

impl CompiledFrame {
    /// Compile a [`DrawList`] into one flat GPU-ready frame.
    ///
    /// Quads are stably sorted by `(layer, atlas_page)` and contiguous runs are
    /// coalesced into [`GpuDrawBatch`] entries. `page_for_texture` receives the
    /// zero-based quad index in `list` and returns its atlas page. Quad
    /// destinations are treated as viewport-space pixels (identity camera).
    pub fn from_draw_list(
        viewport: Rect,
        clear_color: Color,
        list: &DrawList,
        page_for_texture: impl Fn(u32) -> u16,
        lights: Option<&LightBuffer>,
    ) -> Self {
        Self::compile(
            viewport,
            clear_color,
            list,
            page_for_texture,
            lights,
            |world| world,
        )
    }

    /// Compile a [`DrawList`] through an explicit camera transform.
    ///
    /// Uses `camera.viewport` as the frame viewport and maps all quad corners
    /// through [`Camera2D::world_to_screen`].
    pub fn from_draw_list_with_camera(
        camera: &Camera2D,
        clear_color: Color,
        list: &DrawList,
        page_for_texture: impl Fn(u32) -> u16,
        lights: Option<&LightBuffer>,
    ) -> Self {
        Self::compile(
            camera.viewport,
            clear_color,
            list,
            page_for_texture,
            lights,
            |world| camera.world_to_screen(world),
        )
    }

    fn compile<F>(
        viewport: Rect,
        clear_color: Color,
        list: &DrawList,
        page_for_texture: impl Fn(u32) -> u16,
        lights: Option<&LightBuffer>,
        world_to_screen: F,
    ) -> Self
    where
        F: Fn(Vec2) -> Vec2,
    {
        let clear_color = color_to_f32(clear_color);
        let quad_capacity = list.len();

        let mut pending: Vec<(RenderLayer, u16, &TexturedQuad)> = Vec::with_capacity(quad_capacity);
        for (quad_index, quad) in list.quads().iter().enumerate() {
            let page = page_for_texture(quad_index as u32);
            pending.push((quad.layer, page, quad));
        }
        // Stable sort keeps insertion order within each (layer, page) run.
        pending.sort_by_key(|(layer, page, _)| (*layer, *page));

        let mut vertices = Vec::with_capacity(quad_capacity.saturating_mul(4));
        let mut indices = Vec::with_capacity(quad_capacity.saturating_mul(6));
        let mut batches = Vec::new();
        let mut current_batch: Option<GpuDrawBatch> = None;

        for (layer, atlas_page, quad) in pending {
            let base_vertex = vertices.len() as u32;
            let index_offset = indices.len() as u32;
            let corners = quad_world_corners(quad);
            let (u0, u1, v0, v1) = quad_uv_edges(quad);
            let uvs = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
            let color = color_to_f32(quad.tint);

            for (world, uv) in corners.into_iter().zip(uvs) {
                let screen = world_to_screen(world);
                let light = lights.map_or([1.0; 3], |buffer| buffer.sample_world_px(world));
                vertices.push(GpuVertex {
                    pos: [screen.x, screen.y],
                    uv,
                    color,
                    light,
                });
            }

            indices.extend_from_slice(&[
                base_vertex,
                base_vertex + 1,
                base_vertex + 2,
                base_vertex,
                base_vertex + 2,
                base_vertex + 3,
            ]);

            let added_indices = 6u32;
            match current_batch {
                Some(batch)
                    if batch.layer == layer
                        && batch.atlas_page == atlas_page
                        && batch.index_end() == index_offset =>
                {
                    current_batch = Some(GpuDrawBatch {
                        index_count: batch.index_count + added_indices,
                        ..batch
                    });
                }
                _ => {
                    if let Some(batch) = current_batch.take() {
                        batches.push(batch);
                    }
                    current_batch = Some(GpuDrawBatch {
                        layer,
                        atlas_page,
                        index_offset,
                        index_count: added_indices,
                    });
                }
            }
        }

        if let Some(batch) = current_batch {
            batches.push(batch);
        }

        let (light_tex_width, light_tex_height, light_rgba8) = match lights {
            Some(buffer) => (
                buffer.width,
                buffer.height,
                buffer.pack_rgba8(LightingMode::Color),
            ),
            None => (0, 0, Vec::new()),
        };

        Self {
            viewport,
            clear_color,
            vertices,
            indices,
            batches,
            light_tex_width,
            light_tex_height,
            light_rgba8,
        }
    }

    /// Whether this frame has no vertices.
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    /// Number of emitted vertices.
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Number of emitted quads.
    pub fn quad_count(&self) -> usize {
        self.vertices.len() / 4
    }

    /// Number of emitted indices.
    pub fn index_count(&self) -> usize {
        self.indices.len()
    }

    /// Serialize the vertex buffer as little-endian bytes.
    pub fn vertex_bytes(&self) -> Vec<u8> {
        pack_vertices_le(&self.vertices)
    }

    /// Serialize the index buffer as little-endian `u32` bytes.
    pub fn index_bytes(&self) -> Vec<u8> {
        pack_indices_le(&self.indices)
    }
}

fn color_to_f32(color: Color) -> [f32; 4] {
    [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        f32::from(color.a) / 255.0,
    ]
}

fn quad_uv_edges(quad: &TexturedQuad) -> (f32, f32, f32, f32) {
    let u0 = if quad.flip_x {
        quad.uv_max.x
    } else {
        quad.uv_min.x
    };
    let u1 = if quad.flip_x {
        quad.uv_min.x
    } else {
        quad.uv_max.x
    };
    let v0 = if quad.flip_y {
        quad.uv_max.y
    } else {
        quad.uv_min.y
    };
    let v1 = if quad.flip_y {
        quad.uv_min.y
    } else {
        quad.uv_max.y
    };
    (u0, u1, v0, v1)
}

fn quad_world_corners(quad: &TexturedQuad) -> [Vec2; 4] {
    let width = quad.dest.width as f32;
    let height = quad.dest.height as f32;
    let center_x = quad.dest.x as f32 + width * 0.5;
    let center_y = quad.dest.y as f32 + height * 0.5;
    let half_width = width * 0.5;
    let half_height = height * 0.5;

    let (sin, cos) = if quad.rotation_rad.is_finite() {
        quad.rotation_rad.sin_cos()
    } else {
        (0.0, 1.0)
    };

    let rotate = |local_x: f32, local_y: f32| {
        Vec2::new(
            center_x + local_x * cos - local_y * sin,
            center_y + local_x * sin + local_y * cos,
        )
    };

    [
        rotate(-half_width, -half_height),
        rotate(half_width, -half_height),
        rotate(half_width, half_height),
        rotate(-half_width, half_height),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::TexturedQuad;
    use tr_core::IVec2;

    fn sample_color(tag: u8, x: u32, y: u32) -> [u8; 4] {
        [
            tag.wrapping_mul(37)
                .wrapping_add((x as u8).wrapping_mul(17))
                .wrapping_add(1),
            tag.wrapping_mul(53)
                .wrapping_add((y as u8).wrapping_mul(29))
                .wrapping_add(2),
            tag.wrapping_mul(11)
                .wrapping_add((x as u8).wrapping_mul(7))
                .wrapping_add((y as u8).wrapping_mul(13)),
            255u8.wrapping_sub(
                tag.wrapping_mul(3)
                    .wrapping_add((x as u8).wrapping_add(y as u8)),
            ),
        ]
    }

    fn sprite_rgba(tag: u8, width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                out.extend_from_slice(&sample_color(tag, x, y));
            }
        }
        out
    }

    fn make_quad(x: i32, y: i32, w: u32, h: u32, layer: RenderLayer) -> TexturedQuad {
        TexturedQuad::new(
            Rect::new(x, y, w, h),
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 1.0),
            layer,
        )
    }

    #[test]
    fn pack_varied_sprites_no_overlap_and_border_extrusion() {
        let page_size = 64u32;
        let sizes = [
            (1, 1),
            (3, 2),
            (8, 8),
            (16, 4),
            (5, 13),
            (20, 10),
            (7, 7),
            (4, 9),
            (12, 6),
        ];
        let mut atlas = TextureAtlas::new(page_size);
        let mut packed = Vec::new();

        for (index, &(width, height)) in sizes.iter().enumerate() {
            let tag = index as u8 + 1;
            let rgba = sprite_rgba(tag, width, height);
            let region = atlas
                .pack_rgba(AtlasKey::Tile(index as u16), width, height, &rgba)
                .unwrap();
            assert_eq!(region.page, 0);
            assert_eq!((region.width, region.height), (width, height));
            assert_eq!(atlas.get(AtlasKey::Tile(index as u16)), Some(&region));
            packed.push((region, width, height, rgba, tag));
        }

        assert_eq!(atlas.page_count(), 1);
        assert_eq!(atlas.dirty_pages(), &[0]);
        assert_eq!(atlas.take_dirty_pages(), vec![0]);
        assert!(atlas.dirty_pages().is_empty());

        // Packed padded footprints must not overlap and must stay in bounds.
        for (i, (a, width, height, _, _)) in packed.iter().enumerate() {
            assert!(a.x >= 1 && a.y >= 1);
            assert_eq!(*width, a.width);
            assert_eq!(*height, a.height);
            assert!(a.x + a.width < page_size);
            assert!(a.y + a.height < page_size);
            let a_x0 = a.x - 1;
            let a_y0 = a.y - 1;
            let a_x1 = a.x + a.width + 1;
            let a_y1 = a.y + a.height + 1;
            for (b, _, _, _, _) in packed.iter().skip(i + 1) {
                let b_x0 = b.x - 1;
                let b_y0 = b.y - 1;
                let b_x1 = b.x + b.width + 1;
                let b_y1 = b.y + b.height + 1;
                let separated = a_x1 <= b_x0 || b_x1 <= a_x0 || a_y1 <= b_y0 || b_y1 <= a_y0;
                assert!(separated, "overlap between {a:?} and {b:?}");
            }
        }

        let pixels = atlas.page_pixels(0).unwrap();
        let pixel_at = |x: u32, y: u32| -> [u8; 4] {
            let offset = (y as usize * page_size as usize + x as usize) * 4;
            [
                pixels[offset],
                pixels[offset + 1],
                pixels[offset + 2],
                pixels[offset + 3],
            ]
        };

        for (region, width, height, rgba, tag) in &packed {
            for y in 0..*height {
                for x in 0..*width {
                    let expected = sample_color(*tag, x, y);
                    assert_eq!(pixel_at(region.x + x, region.y + y), expected);
                    let src = ((y * width + x) * 4) as usize;
                    assert_eq!(&rgba[src..src + 4], &expected);
                }
            }

            // Every padded border texel must duplicate its clamped edge texel.
            for by in 0..height + 2 {
                let sy = by.saturating_sub(1).min(height - 1);
                for bx in 0..width + 2 {
                    let sx = bx.saturating_sub(1).min(width - 1);
                    let actual = pixel_at(region.x + bx - 1, region.y + by - 1);
                    assert_eq!(
                        actual,
                        sample_color(*tag, sx, sy),
                        "border mismatch for {region:?} at ({bx}, {by})"
                    );
                }
            }
        }
    }

    #[test]
    fn atlas_allocates_pages_and_tracks_dirty_pages() {
        let mut atlas = TextureAtlas::new(16);
        assert!(atlas.is_empty());
        assert_eq!(atlas.page_count(), 0);

        let rgba8 = sprite_rgba(1, 8, 8);
        let r0 = atlas.pack_rgba(AtlasKey::Tile(1), 8, 8, &rgba8).unwrap();
        assert_eq!(r0.page, 0);
        assert_eq!(atlas.dirty_pages(), &[0]);

        let r1 = atlas.pack_rgba(AtlasKey::Wall(1), 8, 8, &rgba8).unwrap();
        let r2 = atlas.pack_rgba(AtlasKey::Npc(1), 8, 8, &rgba8).unwrap();
        assert_eq!((r1.page, r2.page), (1, 2));
        assert_eq!(atlas.page_count(), 3);
        assert_eq!(atlas.dirty_pages(), &[0, 1, 2]);
        assert_eq!(atlas.take_dirty_pages(), vec![0, 1, 2]);
        assert!(atlas.dirty_pages().is_empty());

        // A small sprite reuses the remaining strip of the first page.
        let small = sprite_rgba(2, 4, 4);
        let rs = atlas.pack_rgba(AtlasKey::Item(1), 4, 4, &small).unwrap();
        assert_eq!(rs.page, 0);
        assert_eq!(atlas.page_count(), 3);
        assert_eq!(atlas.dirty_pages(), &[0]);
        assert_eq!(atlas.take_dirty_pages(), vec![0]);

        // A sprite too large for any partially used page allocates a new one,
        // and only that new page is reported dirty.
        let rs1 = atlas.pack_rgba(AtlasKey::TreeTop(1), 8, 8, &rgba8).unwrap();
        assert_eq!(rs1.page, 3);
        assert_eq!(atlas.page_count(), 4);
        assert_eq!(atlas.take_dirty_pages(), vec![3]);
        assert!(atlas.dirty_pages().is_empty());
    }

    #[test]
    fn sub_uv_computes_exact_normalized_coordinates() {
        let mut atlas = TextureAtlas::new((128, 64));
        assert_eq!(atlas.page_dimensions(), (128, 64));

        let rgba = sprite_rgba(3, 32, 16);
        let region = atlas.pack_rgba(AtlasKey::Custom(7), 32, 16, &rgba).unwrap();
        assert_eq!(
            (region.x, region.y, region.width, region.height),
            (1, 1, 32, 16)
        );
        assert_eq!(
            region.uv,
            UvRect::new(1.0 / 128.0, 1.0 / 64.0, 33.0 / 128.0, 17.0 / 64.0)
        );

        assert_eq!(atlas.sub_uv(&region, 0, 0, 32, 16), region.uv);
        assert_eq!(
            atlas.sub_uv(&region, 16, 8, 16, 8),
            UvRect::new(17.0 / 128.0, 9.0 / 64.0, 33.0 / 128.0, 17.0 / 64.0)
        );

        // Overhanging sub-rectangles clamp to the sprite bounds.
        assert_eq!(
            atlas.sub_uv(&region, 28, 12, 10, 10),
            UvRect::new(29.0 / 128.0, 13.0 / 64.0, 33.0 / 128.0, 17.0 / 64.0)
        );
        assert_eq!(
            atlas.sub_uv(&region, 40, 20, 5, 5),
            UvRect::new(33.0 / 128.0, 17.0 / 64.0, 33.0 / 128.0, 17.0 / 64.0)
        );

        let rgba2 = sprite_rgba(4, 10, 10);
        let region2 = atlas
            .pack_rgba(AtlasKey::Projectile(2), 10, 10, &rgba2)
            .unwrap();
        assert_eq!((region2.x, region2.y), (35, 1));
        assert_eq!(
            atlas.sub_uv(&region2, 2, 3, 5, 4),
            UvRect::new(37.0 / 128.0, 4.0 / 64.0, 42.0 / 128.0, 8.0 / 64.0)
        );
    }

    #[test]
    fn pack_rejects_invalid_input() {
        let mut atlas = TextureAtlas::new(16);
        assert_eq!(atlas.page_count(), 0);

        assert_eq!(
            atlas.pack_rgba(AtlasKey::Tile(1), 0, 4, &[]),
            Err(AtlasError::InvalidSpriteSize {
                width: 0,
                height: 4
            })
        );

        let rgba = vec![0u8; 4 * 4 * 4];
        assert_eq!(
            atlas.pack_rgba(AtlasKey::Tile(1), 4, 4, &rgba[..10]),
            Err(AtlasError::BufferLengthMismatch {
                expected: 64,
                actual: 10,
            })
        );
        assert!(matches!(
            atlas.pack_rgba(AtlasKey::Tile(2), 16, 4, &vec![0u8; 16 * 4 * 4]),
            Err(AtlasError::SpriteTooLarge { .. })
        ));
        assert_eq!(atlas.page_count(), 0);

        let region = atlas.pack_rgba(AtlasKey::Tile(3), 4, 4, &rgba).unwrap();
        assert_eq!(atlas.get(AtlasKey::Tile(3)), Some(&region));
        assert_eq!(
            atlas.pack_rgba(AtlasKey::Tile(3), 4, 4, &rgba),
            Err(AtlasError::DuplicateKey(AtlasKey::Tile(3)))
        );

        assert!(matches!(
            TextureAtlas::try_with_dimensions(0, 16),
            Err(AtlasError::InvalidPageSize { .. })
        ));
        assert_eq!(atlas.pixel(0, region.x, region.y), Some([0, 0, 0, 0]));
        assert_eq!(atlas.pixel(0, 100, 0), None);
        assert_eq!(atlas.page_pixels(9), None);
    }

    #[test]
    fn compiled_frame_coalesces_batches_and_orders_layers() {
        let mut list = DrawList::new();
        list.push(make_quad(10, 20, 4, 4, RenderLayer::Entities)); // idx 0, page 1
        list.push(make_quad(20, 40, 4, 4, RenderLayer::Background)); // idx 1, page 0
        list.push(make_quad(30, 60, 4, 4, RenderLayer::Entities)); // idx 2, page 0
        list.push(make_quad(40, 80, 4, 4, RenderLayer::Entities)); // idx 3, page 1
        list.push(make_quad(50, 100, 4, 4, RenderLayer::Background)); // idx 4, page 0
        list.push(make_quad(60, 120, 4, 4, RenderLayer::Ui)); // idx 5, page 2

        let pages = [1u16, 0, 0, 1, 0, 2];
        let viewport = Rect::new(0, 0, 800, 600);
        let clear = Color {
            r: 10,
            g: 20,
            b: 30,
            a: 40,
        };
        let frame = CompiledFrame::from_draw_list(
            viewport,
            clear,
            &list,
            |quad_index| pages[quad_index as usize],
            None,
        );

        assert_eq!(frame.viewport, viewport);
        let expected_clear = [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0, 40.0 / 255.0];
        for (got, want) in frame.clear_color.into_iter().zip(expected_clear) {
            assert!((got - want).abs() <= 1e-6);
        }

        assert_eq!(frame.vertices.len(), 24);
        assert_eq!(frame.indices.len(), 36);
        assert_eq!(frame.quad_count(), 6);
        assert_eq!(frame.vertex_count(), 24);
        assert_eq!(frame.index_count(), 36);

        let expected_batches = vec![
            GpuDrawBatch {
                layer: RenderLayer::Background,
                atlas_page: 0,
                index_offset: 0,
                index_count: 12,
            },
            GpuDrawBatch {
                layer: RenderLayer::Entities,
                atlas_page: 0,
                index_offset: 12,
                index_count: 6,
            },
            GpuDrawBatch {
                layer: RenderLayer::Entities,
                atlas_page: 1,
                index_offset: 18,
                index_count: 12,
            },
            GpuDrawBatch {
                layer: RenderLayer::Ui,
                atlas_page: 2,
                index_offset: 30,
                index_count: 6,
            },
        ];
        assert_eq!(frame.batches, expected_batches);

        let mut cursor = 0u32;
        for batch in &frame.batches {
            assert_eq!(batch.index_offset, cursor);
            assert_eq!(batch.index_count % 6, 0);
            cursor = batch.index_end();
        }
        assert_eq!(cursor as usize, frame.indices.len());

        // Sorted quad order by (layer, page), stable within each group.
        let expected_x = [20.0f32, 50.0, 30.0, 10.0, 40.0, 60.0];
        let expected_y = [40.0f32, 100.0, 60.0, 20.0, 80.0, 120.0];
        for quad_index in 0..6 {
            let base = quad_index * 4;
            let vertex = &frame.vertices[base];
            assert_eq!(vertex.pos, [expected_x[quad_index], expected_y[quad_index]]);
            let expected_indices = [
                base as u32,
                base as u32 + 1,
                base as u32 + 2,
                base as u32,
                base as u32 + 2,
                base as u32 + 3,
            ];
            assert_eq!(
                &frame.indices[quad_index * 6..quad_index * 6 + 6],
                &expected_indices
            );
        }
        for &index in &frame.indices {
            assert!((index as usize) < frame.vertices.len());
        }

        let empty = CompiledFrame::from_draw_list(viewport, clear, &DrawList::new(), |_| 0, None);
        assert!(empty.is_empty());
        assert!(empty.batches.is_empty());
        assert!(empty.indices.is_empty());
    }

    #[test]
    fn compiled_frame_matches_draw_list_expansion() {
        let viewport = Rect::new(0, 0, 800, 600);
        let camera = Camera2D::new(Vec2::new(400.0, 300.0), 1.0, viewport);
        let mut list = DrawList::new();
        list.push(
            TexturedQuad::new(
                Rect::new(10, 20, 32, 48),
                Vec2::new(0.1, 0.2),
                Vec2::new(0.4, 0.7),
                RenderLayer::Tiles,
            )
            .with_tint(Color {
                r: 255,
                g: 128,
                b: 64,
                a: 200,
            })
            .with_flip(true, false)
            .with_rotation(0.5),
        );
        list.push(
            TexturedQuad::new(
                Rect::new(-15, 8, 16, 16),
                Vec2::new(0.5, 0.5),
                Vec2::new(0.75, 0.9),
                RenderLayer::Tiles,
            )
            .with_tint(Color {
                r: 12,
                g: 34,
                b: 56,
                a: 78,
            })
            .with_flip(false, true)
            .with_rotation(-1.25),
        );
        list.push(
            TexturedQuad::new(
                Rect::new(100, 50, 8, 12),
                Vec2::new(0.0, 0.0),
                Vec2::new(0.25, 0.5),
                RenderLayer::Tiles,
            )
            .with_flip(true, true)
            .with_rotation(f32::NAN),
        );

        let (expected_vertices, expected_indices) = list.expand(&camera);
        let frame = CompiledFrame::from_draw_list(viewport, Color::WHITE, &list, |_| 0, None);
        assert_eq!(frame.indices, expected_indices);
        assert_eq!(frame.vertices.len(), expected_vertices.len());
        for (got, want) in frame.vertices.iter().zip(&expected_vertices) {
            assert!((got.pos[0] - want.position.x).abs() <= 1e-4);
            assert!((got.pos[1] - want.position.y).abs() <= 1e-4);
            assert_eq!(got.uv, [want.uv.x, want.uv.y]);
            assert_eq!(got.color, want.color);
            assert_eq!(got.light, [1.0, 1.0, 1.0]);
        }

        let moved_camera = Camera2D::new(Vec2::new(120.0, -40.0), 1.75, viewport);
        let (moved_vertices, moved_indices) = list.expand(&moved_camera);
        let moved_frame = CompiledFrame::from_draw_list_with_camera(
            &moved_camera,
            Color::WHITE,
            &list,
            |_| 0,
            None,
        );
        assert_eq!(moved_frame.viewport, viewport);
        assert_eq!(moved_frame.indices, moved_indices);
        for (got, want) in moved_frame.vertices.iter().zip(&moved_vertices) {
            assert!((got.pos[0] - want.position.x).abs() <= 1e-4);
            assert!((got.pos[1] - want.position.y).abs() <= 1e-4);
            assert_eq!(got.uv, [want.uv.x, want.uv.y]);
            assert_eq!(got.color, want.color);
        }
    }

    #[test]
    fn compiled_frame_serializes_vertices_and_packs_lights() {
        let viewport = Rect::new(0, 0, 64, 64);
        let mut list = DrawList::new();
        list.push(
            TexturedQuad::new(
                Rect::new(0, 0, 32, 32),
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 1.0),
                RenderLayer::Tiles,
            )
            .with_tint(Color {
                r: 255,
                g: 128,
                b: 64,
                a: 200,
            }),
        );

        let mut lights = LightBuffer::new(IVec2::new(0, 0), 4, 3);
        for y in 0..3 {
            for x in 0..4 {
                lights.set(x, y, [x as f32 / 3.0, y as f32 / 2.0, 0.25]);
            }
        }

        let frame =
            CompiledFrame::from_draw_list(viewport, Color::WHITE, &list, |_| 0, Some(&lights));
        assert_eq!(frame.light_tex_width, 4);
        assert_eq!(frame.light_tex_height, 3);
        assert_eq!(frame.light_rgba8, lights.pack_rgba8(LightingMode::Color));
        assert_eq!(frame.light_rgba8.len(), 4 * 3 * 4);
        for texel in frame.light_rgba8.chunks_exact(4) {
            assert_eq!(texel[3], 255);
        }
        assert_eq!(&frame.light_rgba8[0..4], &[0, 0, 64, 255]);
        let last = frame.light_rgba8.len() - 4;
        assert_eq!(&frame.light_rgba8[last..], &[255, 255, 64, 255]);

        let corners = [
            Vec2::new(0.0, 0.0),
            Vec2::new(32.0, 0.0),
            Vec2::new(32.0, 32.0),
            Vec2::new(0.0, 32.0),
        ];
        for (index, corner) in corners.iter().enumerate() {
            assert_eq!(frame.vertices[index].light, lights.sample_world_px(*corner));
        }
        assert_ne!(frame.vertices[0].light, [1.0, 1.0, 1.0]);
        assert_eq!(
            frame.vertices[0].color,
            [1.0, 128.0 / 255.0, 64.0 / 255.0, 200.0 / 255.0]
        );

        assert_eq!(std::mem::size_of::<GpuVertex>(), GPU_VERTEX_SIZE);
        assert_eq!(GpuVertex::SIZE_BYTES, 44);
        assert_eq!(GpuVertex::STRIDE, 44);
        assert_eq!(std::mem::align_of::<GpuVertex>(), 4);

        let vertex = GpuVertex {
            pos: [1.5, -2.25],
            uv: [0.125, 0.75],
            color: [1.0, 0.5, 0.25, 0.0],
            light: [0.3, 0.6, 0.9],
        };
        let bytes = vertex.to_le_bytes();
        assert_eq!(bytes.len(), 44);
        assert_eq!(vertex.as_bytes(), bytes);
        let expected_fields = [
            1.5f32, -2.25, 0.125, 0.75, 1.0, 0.5, 0.25, 0.0, 0.3, 0.6, 0.9,
        ];
        for (index, expected) in expected_fields.iter().enumerate() {
            let mut chunk = [0u8; 4];
            chunk.copy_from_slice(&bytes[index * 4..index * 4 + 4]);
            assert_eq!(f32::from_le_bytes(chunk), *expected);
        }

        let raw_vertices = frame.vertex_bytes();
        assert_eq!(raw_vertices.len(), frame.vertices.len() * 44);
        assert_eq!(&raw_vertices[..44], &frame.vertices[0].to_le_bytes());
        let raw_indices = frame.index_bytes();
        assert_eq!(raw_indices.len(), frame.indices.len() * 4);
        for (index, expected) in frame.indices.iter().enumerate() {
            let mut chunk = [0u8; 4];
            chunk.copy_from_slice(&raw_indices[index * 4..index * 4 + 4]);
            assert_eq!(u32::from_le_bytes(chunk), *expected);
        }

        let unlit = CompiledFrame::from_draw_list(viewport, Color::WHITE, &list, |_| 0, None);
        assert_eq!(unlit.light_tex_width, 0);
        assert_eq!(unlit.light_tex_height, 0);
        assert!(unlit.light_rgba8.is_empty());
        assert!(
            unlit
                .vertices
                .iter()
                .all(|vertex| vertex.light == [1.0, 1.0, 1.0])
        );

        let mut written = Vec::new();
        vertex.write_le_bytes(&mut written);
        assert_eq!(written, bytes.to_vec());
    }
}
