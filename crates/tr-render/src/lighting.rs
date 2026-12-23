//! Light map upload and shader inputs.

use tr_core::{IVec2, Rect, Vec2};

use crate::batch::{Camera2D, TILE_SIZE_PX};

/// Display transform applied when sampling or packing light colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LightingMode {
    /// Full RGB light colors.
    #[default]
    Color,
    /// Monochrome light using Rec. 709 luminance.
    White,
    /// RGB channels quantized to 4-bit levels per channel.
    Retro,
    /// RGB channels cyclically rotated by tile coordinate.
    Trippy,
}

impl LightingMode {
    /// Transform one RGB light sample for this mode and tile coordinate.
    pub fn apply(self, rgb: [f32; 3], x: u32, y: u32) -> [f32; 3] {
        let [r, g, b] = clamp_brightness(rgb, 1.0);
        match self {
            Self::Color => [r, g, b],
            Self::White => {
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                [luma, luma, luma]
            }
            Self::Retro => [quantize_4bit(r), quantize_4bit(g), quantize_4bit(b)],
            Self::Trippy => match ((x % 3) + (y % 3)) % 3 {
                0 => [r, g, b],
                1 => [g, b, r],
                _ => [b, r, g],
            },
        }
    }
}

fn quantize_4bit(channel: f32) -> f32 {
    (channel.clamp(0.0, 1.0) * 15.0).round() / 15.0
}

/// Clamp each RGB channel to `0.0..=max_brightness`.
///
/// The upper bound is itself clamped to `0.0..=1.0`, and NaN channels become
/// zero so results are safe for texture upload.
pub fn clamp_brightness(rgb: [f32; 3], max_brightness: f32) -> [f32; 3] {
    let upper = if max_brightness.is_nan() || max_brightness <= 0.0 {
        0.0
    } else if max_brightness > 1.0 {
        1.0
    } else {
        max_brightness
    };
    rgb.map(|channel| {
        if channel.is_nan() {
            0.0
        } else {
            channel.clamp(0.0, upper)
        }
    })
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn to_u8(channel: f32) -> u8 {
    let clamped = if channel.is_nan() {
        0.0
    } else {
        channel.clamp(0.0, 1.0)
    };
    (clamped * 255.0).round() as u8
}

/// A row-major grid of RGB light values in tile units.
///
/// `origin` is the world-space tile coordinate of the top-left grid sample.
/// Stored values are not clamped until sampled, explicitly clamped, or packed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LightBuffer {
    /// World tile coordinate of the top-left grid sample.
    pub origin: IVec2,
    /// Grid width in tiles.
    pub width: u32,
    /// Grid height in tiles.
    pub height: u32,
    /// Row-major RGB values, `width * height` entries when well formed.
    pub values: Vec<[f32; 3]>,
}

impl LightBuffer {
    /// Allocate a black light grid covering `width` by `height` tiles.
    pub fn new(origin: IVec2, width: u32, height: u32) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        Self {
            origin,
            width,
            height,
            values: vec![[0.0; 3]; count],
        }
    }

    /// Allocate a black light grid matching a half-open tile rectangle.
    pub fn from_tile_bounds(bounds: Rect) -> Self {
        Self::new(IVec2::new(bounds.x, bounds.y), bounds.width, bounds.height)
    }

    /// Allocate a black light grid matching a camera's visible tile bounds.
    pub fn from_camera(camera: &Camera2D, padding: i32) -> Self {
        Self::from_tile_bounds(camera.visible_tile_bounds(padding))
    }

    /// Half-open tile rectangle covered by this grid.
    pub fn tile_bounds(&self) -> Rect {
        Rect::new(self.origin.x, self.origin.y, self.width, self.height)
    }

    /// Fill every entry with `rgb` verbatim.
    pub fn fill(&mut self, rgb: [f32; 3]) {
        self.values.fill(rgb);
    }

    /// Row-major index for local grid coordinates.
    pub fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(y as usize * self.width as usize + x as usize)
    }

    /// Read one local grid entry.
    pub fn get(&self, x: u32, y: u32) -> Option<[f32; 3]> {
        self.index(x, y)
            .and_then(|index| self.values.get(index).copied())
    }

    /// Write one local grid entry, returning whether it was in bounds.
    pub fn set(&mut self, x: u32, y: u32, rgb: [f32; 3]) -> bool {
        let Some(index) = self.index(x, y) else {
            return false;
        };
        let Some(slot) = self.values.get_mut(index) else {
            return false;
        };
        *slot = rgb;
        true
    }

    fn local_coords(&self, tile_x: i32, tile_y: i32) -> Option<(u32, u32)> {
        let local_x = i64::from(tile_x) - i64::from(self.origin.x);
        let local_y = i64::from(tile_y) - i64::from(self.origin.y);
        let local_x = u32::try_from(local_x).ok()?;
        let local_y = u32::try_from(local_y).ok()?;
        (local_x < self.width && local_y < self.height).then_some((local_x, local_y))
    }

    /// Read a grid entry by absolute world tile coordinate.
    pub fn get_world(&self, tile_x: i32, tile_y: i32) -> Option<[f32; 3]> {
        let (x, y) = self.local_coords(tile_x, tile_y)?;
        self.get(x, y)
    }

    /// Write a grid entry by absolute world tile coordinate.
    pub fn set_world(&mut self, tile_x: i32, tile_y: i32, rgb: [f32; 3]) -> bool {
        let Some((x, y)) = self.local_coords(tile_x, tile_y) else {
            return false;
        };
        self.set(x, y, rgb)
    }

    /// Clamp every stored light entry to `0.0..=max_brightness`.
    pub fn clamp_brightness(&mut self, max_brightness: f32) {
        for rgb in &mut self.values {
            *rgb = clamp_brightness(*rgb, max_brightness);
        }
    }

    fn sample_index(&self, x: i64, y: i64) -> [f32; 3] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 3];
        }
        let max_x = i64::from(self.width) - 1;
        let max_y = i64::from(self.height) - 1;
        let cx = x.clamp(0, max_x) as usize;
        let cy = y.clamp(0, max_y) as usize;
        let index = cy * self.width as usize + cx;
        self.values
            .get(index)
            .copied()
            .map_or([0.0; 3], |rgb| clamp_brightness(rgb, 1.0))
    }

    /// Bilinearly sample local grid coordinates where integer values are grid
    /// points: `(0, 0)` is the top-left entry and `(width - 1, height - 1)` the
    /// bottom-right entry. Out-of-range coordinates clamp to the nearest edge.
    pub fn sample_local(&self, local_x: f32, local_y: f32) -> [f32; 3] {
        if !local_x.is_finite() || !local_y.is_finite() || self.width == 0 || self.height == 0 {
            return [0.0; 3];
        }

        let x_floor = local_x.floor();
        let y_floor = local_y.floor();
        let tx = local_x - x_floor;
        let ty = local_y - y_floor;
        let x0 = x_floor as i64;
        let y0 = y_floor as i64;
        let x1 = x0.saturating_add(1);
        let y1 = y0.saturating_add(1);

        let c00 = self.sample_index(x0, y0);
        let c10 = self.sample_index(x1, y0);
        let c01 = self.sample_index(x0, y1);
        let c11 = self.sample_index(x1, y1);
        let top = lerp_rgb(c00, c10, tx);
        let bottom = lerp_rgb(c01, c11, tx);
        clamp_brightness(lerp_rgb(top, bottom, ty), 1.0)
    }

    /// Bilinearly sample absolute world tile coordinates.
    pub fn sample_tile(&self, tile_x: f32, tile_y: f32) -> [f32; 3] {
        self.sample_local(tile_x - self.origin.x as f32, tile_y - self.origin.y as f32)
    }

    /// Bilinearly sample a world pixel position (16 pixels per tile).
    pub fn sample_world_px(&self, world_px: Vec2) -> [f32; 3] {
        self.sample_tile(world_px.x / TILE_SIZE_PX, world_px.y / TILE_SIZE_PX)
    }

    /// Sample the four grid corners of the tile at absolute tile coordinates.
    ///
    /// Order is top-left, top-right, bottom-right, bottom-left.
    pub fn sample_tile_corners(&self, tile_x: i32, tile_y: i32) -> [[f32; 3]; 4] {
        let local_x = (i64::from(tile_x) - i64::from(self.origin.x)) as f32;
        let local_y = (i64::from(tile_y) - i64::from(self.origin.y)) as f32;
        [
            self.sample_local(local_x, local_y),
            self.sample_local(local_x + 1.0, local_y),
            self.sample_local(local_x + 1.0, local_y + 1.0),
            self.sample_local(local_x, local_y + 1.0),
        ]
    }

    /// Sample lighting at the four world-space corners of a destination quad.
    ///
    /// Corners are ordered top-left, top-right, bottom-right, bottom-left.
    pub fn sample_quad_corners(&self, dest: Rect) -> [[f32; 3]; 4] {
        let left = dest.x as f32;
        let top = dest.y as f32;
        let right = dest.right() as f32;
        let bottom = dest.bottom() as f32;
        [
            self.sample_world_px(Vec2::new(left, top)),
            self.sample_world_px(Vec2::new(right, top)),
            self.sample_world_px(Vec2::new(right, bottom)),
            self.sample_world_px(Vec2::new(left, bottom)),
        ]
    }

    /// Pack the grid as row-major RGBA8 texels for GPU upload.
    ///
    /// Alpha is always `255`. Each cell applies `mode` before clamping to
    /// `[0.0, 1.0]` and rounding to 8-bit channels. The output always contains
    /// `width * height * 4` bytes; missing entries pack as black.
    pub fn pack_rgba8(&self, mode: LightingMode) -> Vec<u8> {
        let count = (self.width as usize).saturating_mul(self.height as usize);
        let mut packed = Vec::with_capacity(count.saturating_mul(4));
        for y in 0..self.height {
            for x in 0..self.width {
                let rgb = self.get(x, y).unwrap_or([0.0; 3]);
                let [r, g, b] = mode.apply(rgb, x, y);
                packed.push(to_u8(r));
                packed.push(to_u8(g));
                packed.push(to_u8(b));
                packed.push(255);
            }
        }
        packed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rgb_close(actual: [f32; 3], expected: [f32; 3]) {
        for (channel, (got, want)) in actual.into_iter().zip(expected).enumerate() {
            assert!(
                (got - want).abs() <= 1e-5,
                "channel {channel}: expected {want}, got {got}"
            );
        }
    }

    #[test]
    fn buffer_tracks_origin_bounds_and_world_access() {
        let mut buffer = LightBuffer::from_tile_bounds(Rect::new(-3, 4, 2, 3));
        assert_eq!(buffer.origin, IVec2::new(-3, 4));
        assert_eq!(buffer.tile_bounds(), Rect::new(-3, 4, 2, 3));
        assert_eq!(buffer.values.len(), 6);
        assert!(buffer.values.iter().all(|rgb| *rgb == [0.0; 3]));

        assert!(buffer.set(0, 0, [1.0, 0.0, 0.0]));
        assert!(buffer.set(1, 2, [0.0, 0.5, 1.0]));
        assert!(!buffer.set(2, 0, [1.0; 3]));
        assert_eq!(buffer.get(0, 0), Some([1.0, 0.0, 0.0]));
        assert_eq!(buffer.get(2, 0), None);

        assert_eq!(buffer.get_world(-3, 4), Some([1.0, 0.0, 0.0]));
        assert_eq!(buffer.get_world(-2, 6), Some([0.0, 0.5, 1.0]));
        assert_eq!(buffer.get_world(-4, 4), None);
        assert!(buffer.set_world(-2, 5, [0.25, 0.5, 0.75]));
        assert!(!buffer.set_world(-2, 7, [1.0; 3]));

        buffer.fill([0.125, 0.25, 0.5]);
        assert!(buffer.values.iter().all(|rgb| *rgb == [0.125, 0.25, 0.5]));

        let camera = Camera2D::new(Vec2::new(160.0, 90.0), 1.0, Rect::new(0, 0, 320, 180));
        let visible = LightBuffer::from_camera(&camera, 2);
        assert_eq!(visible.origin, IVec2::new(-2, -2));
        assert_eq!(visible.tile_bounds(), Rect::new(-2, -2, 24, 16));
        assert_eq!(visible.values.len(), 24 * 16);
    }

    #[test]
    fn bilinear_sampling_blends_four_corners_and_clamps_edges() {
        let mut buffer = LightBuffer::new(IVec2::new(0, 0), 2, 2);
        assert!(buffer.set(0, 0, [1.0, 0.0, 0.0]));
        assert!(buffer.set(1, 0, [0.0, 1.0, 0.0]));
        assert!(buffer.set(0, 1, [0.0, 0.0, 1.0]));
        assert!(buffer.set(1, 1, [1.0, 1.0, 1.0]));

        assert_rgb_close(buffer.sample_local(0.0, 0.0), [1.0, 0.0, 0.0]);
        assert_rgb_close(buffer.sample_local(1.0, 0.0), [0.0, 1.0, 0.0]);
        assert_rgb_close(buffer.sample_local(0.5, 0.0), [0.5, 0.5, 0.0]);
        assert_rgb_close(buffer.sample_local(0.5, 0.5), [0.5, 0.5, 0.5]);
        assert_rgb_close(buffer.sample_local(0.25, 0.5), [0.5, 0.25, 0.5]);
        assert_rgb_close(buffer.sample_local(-4.0, -4.0), [1.0, 0.0, 0.0]);
        assert_rgb_close(buffer.sample_local(9.0, 9.0), [1.0, 1.0, 1.0]);
        assert_rgb_close(buffer.sample_local(f32::NAN, 0.0), [0.0; 3]);
    }

    #[test]
    fn world_sampling_accounts_for_origin_and_tile_size() {
        let mut buffer = LightBuffer::new(IVec2::new(-3, 4), 2, 2);
        assert!(buffer.set(0, 0, [1.0, 0.0, 0.0]));
        assert!(buffer.set(1, 0, [0.0, 1.0, 0.0]));
        assert!(buffer.set(0, 1, [0.0, 0.0, 1.0]));
        assert!(buffer.set(1, 1, [1.0, 1.0, 1.0]));

        assert_rgb_close(buffer.sample_tile(-2.5, 4.5), [0.5, 0.5, 0.5]);
        assert_rgb_close(
            buffer.sample_world_px(Vec2::new(-2.5 * TILE_SIZE_PX, 4.5 * TILE_SIZE_PX)),
            [0.5, 0.5, 0.5],
        );

        let corners = buffer.sample_tile_corners(-3, 4);
        assert_rgb_close(corners[0], [1.0, 0.0, 0.0]);
        assert_rgb_close(corners[1], [0.0, 1.0, 0.0]);
        assert_rgb_close(corners[2], [1.0, 1.0, 1.0]);
        assert_rgb_close(corners[3], [0.0, 0.0, 1.0]);

        let quad_corners = buffer.sample_quad_corners(Rect::new(-3 * 16, 4 * 16, 32, 32));
        assert_rgb_close(quad_corners[0], [1.0, 0.0, 0.0]);
        assert_rgb_close(quad_corners[1], [0.0, 1.0, 0.0]);
        assert_rgb_close(quad_corners[2], [1.0, 1.0, 1.0]);
        assert_rgb_close(quad_corners[3], [0.0, 0.0, 1.0]);
    }

    #[test]
    fn sampling_clamps_oversized_and_invalid_values() {
        let mut buffer = LightBuffer::new(IVec2::new(0, 0), 2, 1);
        assert!(buffer.set(0, 0, [4.0, -2.0, 0.5]));
        assert!(buffer.set(1, 0, [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]));

        assert_rgb_close(buffer.sample_local(0.0, 0.0), [1.0, 0.0, 0.5]);
        assert_rgb_close(buffer.sample_local(1.0, 0.0), [0.0, 1.0, 0.0]);

        let mut clamped = buffer.clone();
        clamped.clamp_brightness(0.5);
        assert_rgb_close(clamped.get(0, 0).unwrap(), [0.5, 0.0, 0.5]);
        assert_rgb_close(clamped.get(1, 0).unwrap(), [0.0, 0.5, 0.0]);

        assert_rgb_close(clamp_brightness([2.0, -1.0, 0.25], 1.0), [1.0, 0.0, 0.25]);
        assert_rgb_close(clamp_brightness([0.8, 0.4, 0.2], 0.5), [0.5, 0.4, 0.2]);
        assert_rgb_close(clamp_brightness([0.8, 0.4, 0.2], 5.0), [0.8, 0.4, 0.2]);
        assert_rgb_close(clamp_brightness([0.8, 0.4, 0.2], -1.0), [0.0; 3]);
        assert_rgb_close(clamp_brightness([f32::NAN, 1.0, 0.0], 1.0), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn empty_grid_samples_black_and_packs_empty() {
        let buffer = LightBuffer::default();
        assert_eq!(buffer.sample_local(0.0, 0.0), [0.0; 3]);
        assert_eq!(buffer.sample_world_px(Vec2::ZERO), [0.0; 3]);
        assert!(buffer.pack_rgba8(LightingMode::Color).is_empty());
    }

    #[test]
    fn packing_color_mode_produces_row_major_rgba8() {
        let mut buffer = LightBuffer::new(IVec2::new(2, 3), 2, 2);
        assert!(buffer.set(0, 0, [1.0, 0.5, 0.0]));
        assert!(buffer.set(1, 0, [0.0, 0.0, 1.0]));
        assert!(buffer.set(0, 1, [0.25, 0.75, 0.5]));
        assert!(buffer.set(1, 1, [0.0, 1.0, 0.0]));

        let packed = buffer.pack_rgba8(LightingMode::Color);
        assert_eq!(packed.len(), 16);
        assert_eq!(&packed[0..4], &[255, 128, 0, 255]);
        assert_eq!(&packed[4..8], &[0, 0, 255, 255]);
        assert_eq!(&packed[8..12], &[64, 191, 128, 255]);
        assert_eq!(&packed[12..16], &[0, 255, 0, 255]);
    }

    #[test]
    fn packing_applies_lighting_modes_deterministically() {
        let mut buffer = LightBuffer::new(IVec2::new(0, 0), 3, 2);
        for y in 0..2 {
            for x in 0..3 {
                assert!(buffer.set(x, y, [1.0, 0.0, 0.0]));
            }
        }

        let white = buffer.pack_rgba8(LightingMode::White);
        let luma = (0.2126_f32 * 255.0).round() as u8;
        assert_eq!(&white[0..4], &[luma, luma, luma, 255]);

        let retro = buffer.pack_rgba8(LightingMode::Retro);
        assert_eq!(&retro[0..4], &[255, 0, 0, 255]);

        let mut retro_input = LightBuffer::new(IVec2::new(0, 0), 1, 1);
        assert!(retro_input.set(0, 0, [0.5, 0.51, 1.0]));
        let retro = retro_input.pack_rgba8(LightingMode::Retro);
        assert_eq!(retro, vec![136, 136, 255, 255]);

        let trippy = buffer.pack_rgba8(LightingMode::Trippy);
        assert_eq!(&trippy[0..4], &[255, 0, 0, 255]);
        assert_eq!(&trippy[4..8], &[0, 0, 255, 255]);
        assert_eq!(&trippy[8..12], &[0, 255, 0, 255]);
        assert_eq!(&trippy[12..16], &[0, 0, 255, 255]);
        assert_eq!(&trippy[16..20], &[0, 255, 0, 255]);
        assert_eq!(&trippy[20..24], &[255, 0, 0, 255]);
    }

    #[test]
    fn pack_handles_out_of_range_and_missing_values() {
        let mut buffer = LightBuffer::new(IVec2::new(0, 0), 2, 1);
        buffer.values[0] = [5.0, f32::NAN, -3.0];
        buffer.values.pop();

        let packed = buffer.pack_rgba8(LightingMode::Color);
        assert_eq!(packed, vec![255, 0, 0, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn retro_quantization_boundaries_round_to_fifteen_levels() {
        assert!((quantize_4bit(0.0) - 0.0).abs() <= 1e-6);
        assert!((quantize_4bit(1.0) - 1.0).abs() <= 1e-6);
        assert!((quantize_4bit(0.5) - 8.0 / 15.0).abs() <= 1e-6);
        assert!((quantize_4bit(0.04) - 1.0 / 15.0).abs() <= 1e-6);
    }
}
