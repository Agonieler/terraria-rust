//! Straight-alpha software rasterization and lossless RGBA8 PNG output.

use crate::TileSlope;
use tr_core::{Color, Rect};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    /// Row-major, straight-alpha RGBA8, with no row padding.
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Clip {
    #[default]
    Full,
    HalfBrick,
    Slope(TileSlope),
}

impl Clip {
    fn contains(self, u: f32, v: f32) -> bool {
        match self {
            Self::Full => true,
            Self::HalfBrick => v >= 0.5,
            Self::Slope(TileSlope::TopLeft) => u + v <= 1.0,
            Self::Slope(TileSlope::TopRight) => u >= v,
            Self::Slope(TileSlope::BottomLeft) => u <= v,
            Self::Slope(TileSlope::BottomRight) => u + v >= 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Sprite {
    pub flip_x: bool,
    pub flip_y: bool,
    pub tint: Color,
    /// RGB multipliers in clockwise order from the destination's top left.
    pub light: [[f32; 3]; 4],
    pub clip: Clip,
}

impl Default for Sprite {
    fn default() -> Self {
        Self {
            flip_x: false,
            flip_y: false,
            tint: Color::WHITE,
            light: [[1.0; 3]; 4],
            clip: Clip::Full,
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        let size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .expect("image dimensions overflow");
        Self {
            width,
            height,
            pixels: vec![0; size],
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// Replace the image, including alpha, with a vertical gradient.
    pub fn fill_gradient(&mut self, top: Color, bottom: Color) {
        if self.bounds().is_empty() {
            return;
        }
        let (a, b) = (top.to_rgba8(), bottom.to_rgba8());
        for (y, row) in self
            .pixels
            .chunks_exact_mut(self.width as usize * 4)
            .enumerate()
        {
            let t = y as f32 / (self.height - 1).max(1) as f32;
            let color: [u8; 4] =
                std::array::from_fn(|i| lerp(a[i] as f32, b[i] as f32, t).round() as u8);
            for pixel in row.chunks_exact_mut(4) {
                pixel.copy_from_slice(&color);
            }
        }
    }

    /// Source over destination. Keep the unrounded alpha for normalization.
    pub fn blend_pixel(&mut self, x: i32, y: i32, source: Color) {
        if source.a == 0 || x as u32 >= self.width || y as u32 >= self.height {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let dst = &mut self.pixels[i..i + 4];
        if source.a == 255 || dst[3] == 0 {
            dst.copy_from_slice(&source.to_rgba8());
            return;
        }
        let fg = u32::from(source.a) * 255;
        let bg = u32::from(dst[3]) * (255 - u32::from(source.a));
        let sum = fg + bg;
        for (d, s) in dst.iter_mut().zip([source.r, source.g, source.b]) {
            *d = ((u32::from(s) * fg + u32::from(*d) * bg + sum / 2) / sum) as u8;
        }
        dst[3] = ((sum + 127) / 255) as u8;
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let Some(r) = self.bounds().intersection(rect) else {
            return;
        };
        for y in r.y..r.bottom() as i32 {
            for x in r.x..r.right() as i32 {
                self.blend_pixel(x, y, color);
            }
        }
    }

    /// Sample at pixel centers. Flips affect the texture only. Samples outside
    /// the texture are transparent, and clipping never stretches the sprite.
    pub fn blit_sprite_tinted(&mut self, texture: &Self, src: Rect, dest: Rect, sprite: Sprite) {
        let Some(r) = self.bounds().intersection(dest) else {
            return;
        };
        if src.is_empty() {
            return;
        }
        let sample = |start: i32, size: u32, t: f32, flip: bool| {
            let k = ((t * size as f32) as u32).min(size - 1);
            i64::from(start) + i64::from(if flip { size - k - 1 } else { k })
        };
        let [tl, tr, br, bl] = sprite.light;
        let tint = sprite.tint.to_rgba8();
        for y in r.y..r.bottom() as i32 {
            let v = (y.abs_diff(dest.y) as f32 + 0.5) / dest.height as f32;
            let sy = sample(src.y, src.height, v, sprite.flip_y);
            if !(0..i64::from(texture.height)).contains(&sy) {
                continue;
            }
            for x in r.x..r.right() as i32 {
                let u = (x.abs_diff(dest.x) as f32 + 0.5) / dest.width as f32;
                if !sprite.clip.contains(u, v) {
                    continue;
                }
                let sx = sample(src.x, src.width, u, sprite.flip_x);
                if !(0..i64::from(texture.width)).contains(&sx) {
                    continue;
                }
                let i = (sy as usize * texture.width as usize + sx as usize) * 4;
                let texel = &texture.pixels[i..i + 4];
                let alpha = (u16::from(texel[3]) * u16::from(tint[3]) + 127) / 255;
                if alpha == 0 {
                    continue;
                }
                let channel = |c: usize| {
                    let light = lerp(lerp(tl[c], tr[c], u), lerp(bl[c], br[c], u), v);
                    (texel[c] as f32 * tint[c] as f32 * light / 255.0).round() as u8
                };
                self.blend_pixel(
                    x,
                    y,
                    Color::rgba(channel(0), channel(1), channel(2), alpha as u8),
                );
            }
        }
    }
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut bit = 0;
        while bit < 8 {
            c = (c >> 1) ^ if c & 1 != 0 { 0xedb8_8320 } else { 0 };
            bit += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |crc, &b| {
        (crc >> 8) ^ CRC_TABLE[usize::from(crc as u8 ^ b)]
    })
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // Reduce often enough to keep both accumulators within u32.
    for chunk in bytes.chunks(4096) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&out[start..]).to_be_bytes());
}

/// Encode a nonempty, tightly packed RGBA image using filter 0 and stored
/// DEFLATE blocks. Each IDAT carries part of the same zlib stream.
pub fn encode_png(image: &RgbaImage) -> Vec<u8> {
    assert!(!image.bounds().is_empty());
    let stride = image.width as usize * 4;
    assert_eq!(image.pixels.len(), stride * image.height as usize);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&image.width.to_be_bytes());
    header[4..8].copy_from_slice(&image.height.to_be_bytes());
    header[8..10].copy_from_slice(&[8, 6]);
    chunk(&mut out, b"IHDR", &header);

    let mut raw = Vec::with_capacity(image.pixels.len() + image.height as usize);
    for row in image.pixels.chunks_exact(stride) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(u16::MAX as usize).peekable();
    while let Some(block) = blocks.next() {
        let len = block.len() as u16;
        zlib.push(u8::from(blocks.peek().is_none()));
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
        if zlib.len() >= 1024 * 1024 {
            chunk(&mut out, b"IDAT", &zlib);
            zlib.clear();
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_alpha_and_clipped_fill() {
        let mut image = RgbaImage::new(2, 1);
        image.fill_rect(Rect::new(-1, 0, 2, 1), Color::rgba(255, 0, 0, 128));
        image.blend_pixel(0, 0, Color::rgba(0, 0, 255, 128));
        image.blend_pixel(0, 0, Color::TRANSPARENT);
        assert_eq!(image.pixels, [85, 0, 170, 192, 0, 0, 0, 0]);
    }

    #[test]
    fn clipped_nearest_crop_flips_tint_and_corner_light() {
        let mut src = RgbaImage::new(3, 2);
        src.blend_pixel(2, 1, Color::rgba(200, 100, 50, 128));
        let mut out = RgbaImage::new(3, 4);
        out.blit_sprite_tinted(
            &src,
            Rect::new(1, 0, 2, 2),
            Rect::new(-1, 0, 4, 4),
            Sprite {
                flip_x: true,
                flip_y: true,
                clip: Clip::Full,
                tint: Color::rgba(128, 255, 255, 128),
                light: [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
            },
        );
        assert_eq!(&out.pixels[..8], &[100, 38, 6, 64, 0, 0, 0, 0]);
        assert_eq!(&out.pixels[12..16], &[100, 38, 19, 64]);
        assert_eq!(&out.pixels[24..], &[0; 24]);
    }

    #[test]
    fn clips_each_solid_corner_and_lower_half() {
        use TileSlope::*;
        let mut src = RgbaImage::new(1, 1);
        src.fill_gradient(Color::WHITE, Color::BLACK);
        for (clip, expected) in [
            (Clip::HalfBrick, [0, 0, 255, 255]),
            (Clip::Slope(TopLeft), [255, 255, 255, 0]),
            (Clip::Slope(TopRight), [255, 255, 0, 255]),
            (Clip::Slope(BottomLeft), [255, 0, 255, 255]),
            (Clip::Slope(BottomRight), [0, 255, 255, 255]),
        ] {
            let mut out = RgbaImage::new(2, 2);
            out.blit_sprite_tinted(
                &src,
                src.bounds(),
                out.bounds(),
                Sprite {
                    clip,
                    ..Sprite::default()
                },
            );
            assert_eq!(
                out.pixels.iter().step_by(4).copied().collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn png_chunks_and_stored_blocks_round_trip() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let mut image = RgbaImage::new(512, 513);
        image.fill_gradient(Color::BLACK, Color::WHITE);
        let png = encode_png(&image);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let be = |v: &[u8]| u32::from_be_bytes(v[..4].try_into().unwrap());
        let mut input = &png[8..];
        let mut stream = Vec::new();
        let mut kinds = Vec::new();
        while !input.is_empty() {
            let len = be(input) as usize;
            let (chunk, tail) = input.split_at(12 + len);
            input = tail;
            assert_eq!(crc32(&chunk[4..8 + len]), be(&chunk[8 + len..]));
            let data = &chunk[8..8 + len];
            kinds.push(&chunk[4..8]);
            match &chunk[4..8] {
                b"IHDR" => {
                    assert_eq!((be(data), be(&data[4..])), (512, 513));
                    assert_eq!(&data[8..], &[8, 6, 0, 0, 0]);
                }
                b"IDAT" => stream.extend_from_slice(data),
                b"IEND" => assert!(data.is_empty()),
                _ => panic!("unexpected chunk"),
            }
        }
        assert_eq!(kinds, [b"IHDR", b"IDAT", b"IDAT", b"IEND"]);
        assert_eq!(&stream[..2], &[0x78, 0x01]);
        let mut input = &stream[2..];
        let mut raw = Vec::new();
        loop {
            let flag = input[0];
            let len = u16::from_le_bytes([input[1], input[2]]);
            assert_eq!(!len, u16::from_le_bytes([input[3], input[4]]));
            raw.extend_from_slice(&input[5..5 + len as usize]);
            input = &input[5 + len as usize..];
            if flag == 1 {
                break;
            }
            assert_eq!(flag, 0);
        }
        assert_eq!(input, adler32(&raw).to_be_bytes());
        assert_eq!(raw.len(), 2049 * 513);
        for (row, expected) in raw.chunks_exact(2049).zip(image.pixels.chunks_exact(2048)) {
            assert_eq!(row[0], 0);
            assert_eq!(&row[1..], expected);
        }
    }
}
