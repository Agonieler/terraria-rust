//! XNA 4.0 content readers. Texture pixels retain the channel values stored
//! in the asset, including any alpha premultiplication applied by its builder.

use crate::{Error, Reader, Result, lzx};
use tr_core::{Color, Rect};

/// Borrowed view of a decoded RGBA texture level, in row-major order.
pub struct TextureLevel<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [Color],
}

#[derive(Debug)]
pub struct Xnb {
    pub platform: u8,
    pub flags: u8,
    pub readers: Vec<TypeReader>,
    pub asset: Asset,
    pub shared: Vec<Asset>,
}

#[derive(Debug)]
pub struct TypeReader {
    pub name: String,
    pub version: i32,
}

#[derive(Debug)]
pub enum Asset {
    Texture(Texture2D),
    Sound(SoundEffect),
    Font(SpriteFont),
    /// Bytes after the reader index, including any reader-specific length.
    Raw {
        reader: String,
        bytes: Vec<u8>,
    },
}

fn reader_kind(name: &str) -> &str {
    let ty = name.split(',').next().unwrap();
    if ty == "ReLogic.Graphics.DynamicSpriteFontReader" {
        "DynamicSpriteFontReader"
    } else {
        ty.strip_prefix("Microsoft.Xna.Framework.Content.")
            .unwrap_or(ty)
    }
}

impl Reader<'_> {
    fn varint(&mut self) -> Result<usize> {
        let mut value = 0;
        for shift in (0..=28).step_by(7) {
            let b = self.byte()?;
            if shift == 28 && b > 7 {
                return Err(Error("XNB 7-bit integer overflow"));
            }
            value |= ((b & 127) as usize) << shift;
            if b < 128 {
                return Ok(value);
            }
        }
        Err(Error("invalid XNB integer"))
    }

    fn string(&mut self) -> Result<String> {
        let n = self.varint()?;
        let s = std::str::from_utf8(self.take(n)?).map_err(|_| Error("invalid XNB string"))?;
        Ok(s.to_owned())
    }

    fn character(&mut self) -> Result<char> {
        let len = match self.0.first() {
            Some(0..=127) => 1,
            Some(194..=223) => 2,
            Some(224..=239) => 3,
            _ => return Err(Error("invalid XNA Char")),
        };
        std::str::from_utf8(self.take(len)?)
            .ok()
            .and_then(|s| s.chars().next())
            .ok_or(Error("invalid UTF-8 character"))
    }

    fn float(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn reader<'a>(&mut self, table: &'a [TypeReader]) -> Result<&'a str> {
        let index = self.varint()?;
        table
            .get(index.wrapping_sub(1))
            .map(|r| r.name.as_str())
            .ok_or(Error("invalid XNB reader index"))
    }

    fn object(&mut self, table: &[TypeReader], last: bool) -> Result<Asset> {
        let name = self.reader(table)?;
        let kind = reader_kind(name);
        match kind {
            "Texture2DReader" => Ok(Asset::Texture(texture(self)?)),
            "SoundEffectReader" => Ok(Asset::Sound(sound(self)?)),
            "SpriteFontReader" | "DynamicSpriteFontReader" => Ok(Asset::Font(font(
                self,
                table,
                kind == "DynamicSpriteFontReader",
            )?)),
            "EffectReader" => {
                let start = self.0;
                let size = self.u32()? as usize;
                self.take(size)?;
                Ok(Asset::Raw {
                    reader: name.to_owned(),
                    bytes: start[..start.len() - self.0.len()].to_vec(),
                })
            }
            // An unknown reader has no generic size prefix. Its end is
            // unambiguous only for the final object in the payload.
            _ if last => Ok(Asset::Raw {
                reader: name.to_owned(),
                bytes: self.take(self.0.len())?.to_vec(),
            }),
            _ => Err(Error("unknown XNB reader before shared resources")),
        }
    }
}

pub fn decode(bytes: &[u8]) -> Result<Xnb> {
    let mut header = Reader(bytes);
    if header.take(3)? != b"XNB" {
        return Err(Error("bad XNB magic"));
    }
    let platform = header.byte()?;
    if header.byte()? != 5 {
        return Err(Error("unsupported XNB version"));
    }
    let flags = header.byte()?;
    if flags & !0x81 != 0 || header.u32()? as usize != bytes.len() {
        return Err(Error("invalid XNB flags or size"));
    }
    let unpacked;
    let mut r = if flags & 0x80 != 0 {
        let size = header.u32()? as usize;
        unpacked = lzx::decompress(header.0, size)?;
        Reader(&unpacked)
    } else {
        header
    };
    let count = r.varint()?;
    let mut readers = Vec::new();
    for _ in 0..count {
        readers.push(TypeReader {
            name: r.string()?,
            version: r.u32()? as i32,
        });
    }
    let n = r.varint()?;
    let asset = r.object(&readers, n == 0)?;
    let mut shared = Vec::new();
    for i in 0..n {
        shared.push(r.object(&readers, i + 1 == n)?);
    }
    if !r.0.is_empty() {
        return Err(Error("trailing XNB object bytes"));
    }
    Ok(Xnb {
        platform,
        flags,
        readers,
        asset,
        shared,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceFormat {
    Color,
    Dxt1,
    Dxt3,
    Dxt5,
}

#[derive(Debug)]
pub struct Texture2D {
    pub format: SurfaceFormat,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Vec<Color>>,
}

impl Texture2D {
    pub fn level(&self, index: usize) -> Option<TextureLevel<'_>> {
        Some(TextureLevel {
            pixels: self.mips.get(index)?,
            width: (self.width >> index).max(1),
            height: (self.height >> index).max(1),
        })
    }
}

fn texture(r: &mut Reader<'_>) -> Result<Texture2D> {
    let format = match r.u32()? {
        0 => SurfaceFormat::Color,
        4 => SurfaceFormat::Dxt1,
        5 => SurfaceFormat::Dxt3,
        6 => SurfaceFormat::Dxt5,
        _ => return Err(Error("unsupported XNB surface format")),
    };
    let width = r.u32()?;
    let height = r.u32()?;
    let levels = r.u32()?;
    if width == 0 || height == 0 || levels == 0 || levels > 32 - width.max(height).leading_zeros() {
        return Err(Error("invalid XNB texture dimensions or levels"));
    }
    let mut mips = Vec::new();
    for i in 0..levels {
        let w = (width >> i).max(1) as usize;
        let h = (height >> i).max(1) as usize;
        let size = r.u32()? as usize;
        let data = r.take(size)?;
        let expected = match format {
            SurfaceFormat::Color => w.checked_mul(h).and_then(|n| n.checked_mul(4)),
            _ => w
                .div_ceil(4)
                .checked_mul(h.div_ceil(4))
                .and_then(|n| n.checked_mul(if format == SurfaceFormat::Dxt1 { 8 } else { 16 })),
        };
        if expected != Some(size) {
            return Err(Error("invalid texture mip length"));
        }
        let pixels = if format == SurfaceFormat::Color {
            data.chunks_exact(4)
                .map(|p| Color::rgba(p[0], p[1], p[2], p[3]))
                .collect()
        } else {
            dxt(data, format, w, h)
        };
        mips.push(pixels);
    }
    Ok(Texture2D {
        format,
        width,
        height,
        mips,
    })
}

fn rgb565(v: u16) -> Color {
    let r = (v >> 11) as u8;
    let g = ((v >> 5) & 63) as u8;
    let b = (v & 31) as u8;
    Color::rgb(r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2)
}

fn blend(a: u8, b: u8, i: u16, n: u16) -> u8 {
    ((a as u16 * (n - i) + b as u16 * i) / n) as u8
}

fn palette(a: u16, b: u16, transparent: bool) -> [Color; 4] {
    let (a, b) = (rgb565(a), rgb565(b));
    let mix = |i, n| {
        Color::rgb(
            blend(a.r, b.r, i, n),
            blend(a.g, b.g, i, n),
            blend(a.b, b.b, i, n),
        )
    };
    if transparent {
        [a, b, mix(1, 2), Color::TRANSPARENT]
    } else {
        [a, b, mix(1, 3), mix(2, 3)]
    }
}

fn dxt(data: &[u8], format: SurfaceFormat, width: usize, height: usize) -> Vec<Color> {
    let mut pixels = vec![Color::TRANSPARENT; width * height];
    let stride = if format == SurfaceFormat::Dxt1 { 8 } else { 16 };
    let cols = width.div_ceil(4);
    for (i, block) in data.chunks_exact(stride).enumerate() {
        let c = &block[stride - 8..];
        let a = u16::from_le_bytes([c[0], c[1]]);
        let b = u16::from_le_bytes([c[2], c[3]]);
        let colors = palette(a, b, stride == 8 && a <= b);
        let alpha = u64::from_le_bytes(block[..8].try_into().unwrap());
        let (x0, y0) = (i % cols * 4, i / cols * 4);
        for y in 0..4.min(height - y0) {
            for x in 0..4.min(width - x0) {
                let mut color = colors[(c[4 + y] >> (x * 2) & 3) as usize];
                let index = y * 4 + x;
                color.a = match format {
                    SurfaceFormat::Dxt3 => ((alpha >> (index * 4)) as u8 & 15) * 17,
                    SurfaceFormat::Dxt5 => {
                        let (a, b) = (block[0], block[1]);
                        match ((alpha >> (16 + index * 3)) & 7) as u16 {
                            0 => a,
                            1 => b,
                            k if a > b => blend(a, b, k - 1, 7),
                            6 => 0,
                            7 => 255,
                            k => blend(a, b, k - 1, 5),
                        }
                    }
                    _ => color.a,
                };
                pixels[(y0 + y) * width + x0 + x] = color;
            }
        }
    }
    pixels
}

#[derive(Debug)]
pub struct WaveFormat {
    pub tag: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bytes_per_second: u32,
    pub block_align: u16,
    pub bits_per_sample: u16,
    pub extra: Vec<u8>,
}

#[derive(Debug)]
pub struct SoundEffect {
    pub format: WaveFormat,
    pub data: Vec<u8>,
    pub loop_start: u32,
    pub loop_length: u32,
    pub duration_ms: u32,
}

fn sound(r: &mut Reader<'_>) -> Result<SoundEffect> {
    let size = r.u32()? as usize;
    let mut f = Reader(r.take(size)?);
    let tag = f.u16()?;
    let channels = f.u16()?;
    let sample_rate = f.u32()?;
    let bytes_per_second = f.u32()?;
    let block_align = f.u16()?;
    let bits_per_sample = f.u16()?;
    if channels == 0
        || sample_rate == 0
        || block_align == 0
        || (!f.0.is_empty() && f.u16()? as usize != f.0.len())
    {
        return Err(Error("invalid WAVEFORMATEX"));
    }
    let format = WaveFormat {
        tag,
        channels,
        sample_rate,
        bytes_per_second,
        block_align,
        bits_per_sample,
        extra: f.0.to_vec(),
    };
    let size = r.u32()? as usize;
    let data = r.take(size)?;
    let loop_start = r.u32()?;
    let loop_length = r.u32()?;
    let duration_ms = r.u32()?;
    if tag == 1
        && (size % block_align as usize != 0
            || u32::from(channels) * u32::from(bits_per_sample) != u32::from(block_align) * 8
            || sample_rate.checked_mul(block_align.into()) != Some(bytes_per_second)
            || u64::from(loop_start) + u64::from(loop_length)
                > (size / block_align as usize) as u64)
    {
        return Err(Error("invalid PCM format or loop"));
    }
    Ok(SoundEffect {
        format,
        data: data.to_vec(),
        loop_start,
        loop_length,
        duration_ms,
    })
}

/// Standard SpriteFont has one page. ReLogic dynamic fonts have a global
/// header followed by multiple independently packed glyph atlases.
#[derive(Debug)]
pub struct SpriteFont {
    pub pages: Vec<FontPage>,
    pub line_spacing: i32,
    pub spacing: f32,
    pub default_char: Option<char>,
}

#[derive(Debug)]
pub struct FontPage {
    pub texture: Texture2D,
    pub glyphs: Vec<Rect>,
    pub cropping: Vec<Rect>,
    pub chars: Vec<char>,
    pub kerning: Vec<[f32; 3]>,
}

fn list<T>(
    r: &mut Reader<'_>,
    table: &[TypeReader],
    element: &str,
    mut read: impl FnMut(&mut Reader<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let name = r.reader(table)?;
    if !name.contains("ListReader") || !name.contains(element) {
        return Err(Error("wrong SpriteFont list reader"));
    }
    let count = r.u32()?;
    let mut values = Vec::new();
    for _ in 0..count {
        values.push(read(r)?);
    }
    Ok(values)
}

fn rect(r: &mut Reader<'_>) -> Result<Rect> {
    Ok(Rect::new(
        r.u32()? as i32,
        r.u32()? as i32,
        r.u32()?,
        r.u32()?,
    ))
}

fn font(r: &mut Reader<'_>, table: &[TypeReader], dynamic: bool) -> Result<SpriteFont> {
    let mut font = SpriteFont {
        pages: Vec::new(),
        line_spacing: 0,
        spacing: 0.,
        default_char: None,
    };
    let pages = if dynamic {
        font.spacing = r.float()?;
        font.line_spacing = r.u32()? as i32;
        font.default_char = Some(r.character()?);
        r.u32()?
    } else {
        1
    };
    if pages == 0 {
        return Err(Error("empty SpriteFont"));
    }
    for _ in 0..pages {
        if !r
            .reader(table)?
            .split(',')
            .next()
            .unwrap()
            .ends_with("Texture2DReader")
        {
            return Err(Error("missing SpriteFont texture"));
        }
        let texture = texture(r)?;
        let glyphs = list(r, table, "Rectangle", rect)?;
        let cropping = list(r, table, "Rectangle", rect)?;
        let chars = list(r, table, "Char", |r| r.character())?;
        if !dynamic {
            font.line_spacing = r.u32()? as i32;
            font.spacing = r.float()?;
        }
        let kerning = list(r, table, "Vector3", |r| {
            Ok([r.float()?, r.float()?, r.float()?])
        })?;
        if !dynamic {
            font.default_char = match r.byte()? {
                0 => None,
                1 => Some(r.character()?),
                _ => return Err(Error("invalid SpriteFont default character flag")),
            };
        }
        if glyphs.len() != chars.len()
            || cropping.len() != chars.len()
            || kerning.len() != chars.len()
            || glyphs.iter().any(|g| {
                g.x < 0
                    || g.y < 0
                    || g.right() > texture.width.into()
                    || g.bottom() > texture.height.into()
            })
        {
            return Err(Error("invalid SpriteFont glyphs"));
        }
        font.pages.push(FontPage {
            texture,
            glyphs,
            cropping,
            chars,
            kerning,
        });
    }
    Ok(font)
}
