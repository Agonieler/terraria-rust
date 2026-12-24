//! XNA SpriteFont and multi-page DynamicSpriteFont layout and software drawing.

use crate::texture_cache::straight_rgba;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tr_assets::xnb::{self, Asset, SpriteFont};
use tr_core::{Color, Rect};
use tr_render::software::{RgbaImage, Sprite};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum VanillaFont {
    MouseText,
    ItemStack,
    CombatText,
    CombatCrit,
    DeathText,
}

impl VanillaFont {
    fn file_name(self) -> &'static str {
        match self {
            Self::MouseText => "Mouse_Text.xnb",
            Self::ItemStack => "Item_Stack.xnb",
            Self::CombatText => "Combat_Text.xnb",
            Self::CombatCrit => "Combat_Crit.xnb",
            Self::DeathText => "Death_Text.xnb",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GlyphEntry {
    pub page: usize,
    pub source: Rect,
    pub cropping: Rect,
    /// Left bearing, ink width, right bearing, in unscaled pixels.
    pub kerning: [f32; 3],
}

pub struct CachedFont {
    pub pages: Vec<RgbaImage>,
    pub glyphs: HashMap<char, GlyphEntry>,
    pub line_spacing: f32,
    pub spacing: f32,
    pub default_char: Option<char>,
}

impl From<SpriteFont> for CachedFont {
    fn from(font: SpriteFont) -> Self {
        let mut pages = Vec::with_capacity(font.pages.len());
        let mut glyphs = HashMap::new();
        for page in font.pages {
            for (((ch, source), cropping), kerning) in page
                .chars
                .into_iter()
                .zip(page.glyphs)
                .zip(page.cropping)
                .zip(page.kerning)
            {
                glyphs.entry(ch).or_insert(GlyphEntry {
                    page: pages.len(),
                    source,
                    cropping,
                    kerning,
                });
            }
            pages.push(straight_rgba(page.texture));
        }
        Self {
            pages,
            glyphs,
            line_spacing: font.line_spacing as f32,
            spacing: font.spacing,
            default_char: font.default_char,
        }
    }
}

/// The pen includes the signed trailing bearing. The measured extent does
/// not shrink when a negative bearing overlaps the following character.
#[derive(Clone, Copy, Default)]
struct Line {
    pen: f32,
    width: f32,
    height: f32,
    started: bool,
}

impl Line {
    fn place(&mut self, glyph: &GlyphEntry, spacing: f32) -> f32 {
        let [left, width, right] = glyph.kerning;
        let x = if self.started {
            self.pen + spacing + left
        } else {
            left.max(0.)
        };
        self.started = true;
        self.pen = x + width + right;
        self.width = self.width.max(x + width + right.max(0.));
        self.height = self.height.max(glyph.cropping.height as f32);
        x
    }
}

impl CachedFont {
    fn load(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        let Asset::Font(font) = xnb::decode(&bytes).ok()?.asset else {
            return None;
        };
        Some(font.into())
    }

    fn glyph(&self, ch: char) -> (&RgbaImage, &GlyphEntry) {
        if let Some(glyph) = self
            .glyphs
            .get(&ch)
            .or_else(|| self.default_char.and_then(|c| self.glyphs.get(&c)))
        {
            return (&self.pages[glyph.page], glyph);
        }
        let fallback = BITMAP
            .glyphs
            .get(&ch)
            .unwrap_or_else(|| &BITMAP.glyphs[&'?']);
        (&BITMAP.pages[0], fallback)
    }

    fn layout(&self, text: &str, mut emit: impl FnMut(&RgbaImage, Rect, f32, f32)) -> (f32, f32) {
        if text.is_empty() {
            return (0., 0.);
        }
        let mut line = Line::default();
        let mut width = 0_f32;
        let mut y = 0.;
        for ch in text.chars() {
            match ch {
                '\r' => continue,
                '\n' => {
                    width = width.max(line.width);
                    y += self.line_spacing;
                    line = Line::default();
                }
                _ => {
                    let (page, glyph) = self.glyph(ch);
                    let x = line.place(glyph, self.spacing);
                    emit(
                        page,
                        glyph.source,
                        x + glyph.cropping.x as f32,
                        y + glyph.cropping.y as f32,
                    );
                }
            }
        }
        (
            width.max(line.width),
            y + self.line_spacing.max(line.height),
        )
    }

    fn wrap(&self, paragraph: &str, scale: f32, limit: f32, lines: &mut Vec<String>) {
        // Remember the last word boundary. Only rescan a partial word when
        // moving it to the next line. Always consume at least one scalar.
        let mut rest = paragraph.trim();
        if rest.is_empty() {
            lines.push(String::new());
        }
        while !rest.is_empty() {
            let mut line = Line::default();
            let mut boundary = None;
            let mut end = rest.len();
            for (i, ch) in rest.char_indices() {
                if ch.is_whitespace() {
                    boundary = Some(i);
                }
                line.place(self.glyph(ch).1, self.spacing);
                if i != 0 && line.width * scale > limit {
                    end = boundary.unwrap_or(i);
                    break;
                }
            }
            lines.push(rest[..end].trim_end().to_owned());
            rest = rest[end..].trim_start();
        }
    }
}

pub struct FontCache {
    directory: PathBuf,
    fonts: HashMap<VanillaFont, Option<CachedFont>>,
}

#[allow(clippy::too_many_arguments)]
impl FontCache {
    pub fn new(content_dir: impl AsRef<Path>) -> Self {
        Self {
            directory: content_dir.as_ref().join("Fonts"),
            fonts: HashMap::new(),
        }
    }

    /// Load once, including negative results. A new cache sees a new content tree.
    pub fn get(&mut self, font: VanillaFont) -> Option<&CachedFont> {
        self.fonts
            .entry(font)
            .or_insert_with(|| CachedFont::load(&self.directory.join(font.file_name())))
            .as_ref()
    }

    fn face(&mut self, font: VanillaFont) -> &CachedFont {
        self.get(font).unwrap_or_else(|| &BITMAP)
    }

    pub fn measure_text(&mut self, font: VanillaFont, text: &str, scale: f32) -> (f32, f32) {
        if !(scale.is_finite() && scale > 0.) || text.is_empty() {
            return (0., 0.);
        }
        let (w, h) = self.face(font).layout(text, |_, _, _, _| {});
        (w * scale, h * scale)
    }

    pub fn draw_text(
        &mut self,
        dst: &mut RgbaImage,
        font: VanillaFont,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: Color,
    ) {
        self.draw_text_outlined(dst, font, text, x, y, scale, color, Color::TRANSPARENT);
    }

    pub fn draw_text_outlined(
        &mut self,
        dst: &mut RgbaImage,
        font: VanillaFont,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: Color,
        outline_color: Color,
    ) {
        if !(scale > 0. && scale.is_finite() && x.is_finite() && y.is_finite()) || text.is_empty() {
            return;
        }
        let face = self.face(font);
        // Finish every outline before painting any foreground. This keeps
        // tightly kerned neighbors from painting over one another's ink.
        let radius = (2. * scale).round().max(1.);
        let diagonal = (radius * std::f32::consts::FRAC_1_SQRT_2).round();
        let outline = [
            (-radius, 0.),
            (radius, 0.),
            (0., -radius),
            (0., radius),
            (-diagonal, -diagonal),
            (-diagonal, diagonal),
            (diagonal, -diagonal),
            (diagonal, diagonal),
        ];
        for (tint, offsets) in [
            (outline_color, outline.as_slice()),
            (color, &[(0., 0.)][..]),
        ] {
            if tint.a == 0 {
                continue;
            }
            let sprite = Sprite {
                tint,
                ..Sprite::default()
            };
            face.layout(text, |page, src, gx, gy| {
                let left = (x + gx * scale).round();
                let top = (y + gy * scale).round();
                let w = (src.width as f32 * scale).round() as u32;
                let h = (src.height as f32 * scale).round() as u32;
                for &(dx, dy) in offsets {
                    let rect = Rect::new((left + dx) as i32, (top + dy) as i32, w, h);
                    dst.blit_sprite_tinted(page, src, rect, sprite);
                }
            });
        }
    }

    /// Center the measured text block on (x, y), excluding the outline.
    pub fn draw_text_centered_outlined(
        &mut self,
        dst: &mut RgbaImage,
        font: VanillaFont,
        text: &str,
        x: f32,
        y: f32,
        scale: f32,
        color: Color,
        outline_color: Color,
    ) {
        let (w, h) = self.measure_text(font, text, scale);
        self.draw_text_outlined(
            dst,
            font,
            text,
            x - w * 0.5,
            y - h * 0.5,
            scale,
            color,
            outline_color,
        );
    }

    pub fn wrap_text(
        &mut self,
        font: VanillaFont,
        text: &str,
        scale: f32,
        max_width: f32,
    ) -> Vec<String> {
        let face = self.face(font);
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            face.wrap(paragraph, scale, max_width, &mut lines);
        }
        lines
    }
}

/// Stretch the interior, keeping the outermost corner pixels at 1:1 even
/// when the requested panel is smaller than two corners.
pub fn draw_nine_slice(
    dst: &mut RgbaImage,
    sheet: &RgbaImage,
    rect: Rect,
    corner: u32,
    tint: Color,
) {
    if rect.is_empty() || sheet.bounds().is_empty() || tint.a == 0 {
        return;
    }
    // (source offset, source length, destination offset, destination length)
    let cuts = |size: u32, target: u32| {
        let edge = corner.min(size / 2);
        let start = edge.min(target.div_ceil(2));
        let end = edge.min(target - start);
        [
            (0, start, 0, start),
            (edge, (size - edge * 2).max(1), start, target - start - end),
            (size - end, end, target - end, end),
        ]
    };
    let sprite = Sprite {
        tint,
        ..Sprite::default()
    };
    for (sy, sh, dy, dh) in cuts(sheet.height, rect.height) {
        for (sx, sw, dx, dw) in cuts(sheet.width, rect.width) {
            let source = Rect::new(sx as i32, sy as i32, sw, sh);
            let dest = Rect::new(
                rect.x.saturating_add_unsigned(dx),
                rect.y.saturating_add_unsigned(dy),
                dw,
                dh,
            );
            dst.blit_sprite_tinted(sheet, source, dest, sprite);
        }
    }
}

// A small synthetic atlas lets the no-content path share layout, clipping,
// scaling, tint and outline handling with decoded pages.
static BITMAP: LazyLock<CachedFont> = LazyLock::new(|| {
    let mut page = RgbaImage::new(95 * 5, 7);
    let mut glyphs = HashMap::new();
    for (i, ch) in (' '..='~').enumerate() {
        let x = (i * 5) as i32;
        for (y, bits) in bitmap_rows(ch).into_iter().enumerate() {
            for col in 0..5 {
                if bits & (16 >> col) != 0 {
                    page.blend_pixel(x + col, y as i32, Color::WHITE);
                }
            }
        }
        glyphs.insert(
            ch,
            GlyphEntry {
                page: 0,
                source: Rect::new(x, 0, 5, 7),
                cropping: Rect::new(0, 0, 5, 7),
                kerning: [0., 5., 0.],
            },
        );
    }
    CachedFont {
        pages: vec![page],
        glyphs,
        line_spacing: 8.,
        spacing: 1.,
        default_char: Some('?'),
    }
});

#[rustfmt::skip]
fn bitmap_rows(ch: char) -> [u8; 7] {
    match ch {
        'A'=>[14,17,17,31,17,17,17], 'B'=>[30,17,17,30,17,17,30],
        'C'=>[14,17,16,16,16,17,14], 'D'=>[30,17,17,17,17,17,30],
        'E'=>[31,16,16,30,16,16,31], 'F'=>[31,16,16,30,16,16,16],
        'G'=>[14,17,16,23,17,17,15], 'H'=>[17,17,17,31,17,17,17],
        'I'=>[14,4,4,4,4,4,14], 'J'=>[7,2,2,2,2,18,12],
        'K'=>[17,18,20,24,20,18,17], 'L'=>[16,16,16,16,16,16,31],
        'M'=>[17,27,21,21,17,17,17], 'N'=>[17,25,25,21,19,19,17],
        'O'=>[14,17,17,17,17,17,14], 'P'=>[30,17,17,30,16,16,16],
        'Q'=>[14,17,17,17,21,18,13], 'R'=>[30,17,17,30,20,18,17],
        'S'=>[15,16,16,14,1,1,30], 'T'=>[31,4,4,4,4,4,4],
        'U'=>[17,17,17,17,17,17,14], 'V'=>[17,17,17,17,17,10,4],
        'W'=>[17,17,17,21,21,27,17], 'X'=>[17,17,10,4,10,17,17],
        'Y'=>[17,17,10,4,4,4,4], 'Z'=>[31,1,2,4,8,16,31],
        'a'=>[0,0,14,1,15,17,15], 'b'=>[16,16,30,17,17,17,30],
        'c'=>[0,0,15,16,16,16,15], 'd'=>[1,1,15,17,17,17,15],
        'e'=>[0,0,14,17,31,16,14], 'f'=>[6,9,8,28,8,8,8],
        'g'=>[0,0,15,17,15,1,14], 'h'=>[16,16,30,17,17,17,17],
        'i'=>[4,0,12,4,4,4,14], 'j'=>[2,0,6,2,2,18,12],
        'k'=>[16,16,18,20,24,20,18], 'l'=>[12,4,4,4,4,4,14],
        'm'=>[0,0,26,21,21,21,21], 'n'=>[0,0,30,17,17,17,17],
        'o'=>[0,0,14,17,17,17,14], 'p'=>[0,0,30,17,30,16,16],
        'q'=>[0,0,15,17,15,1,1], 'r'=>[0,0,22,25,16,16,16],
        's'=>[0,0,15,16,14,1,30], 't'=>[8,8,28,8,8,9,6],
        'u'=>[0,0,17,17,17,17,15], 'v'=>[0,0,17,17,17,10,4],
        'w'=>[0,0,17,17,21,21,10], 'x'=>[0,0,17,10,4,10,17],
        'y'=>[0,0,17,17,15,1,14], 'z'=>[0,0,31,2,4,8,31],
        '0'=>[14,17,19,21,25,17,14], '1'=>[4,12,4,4,4,4,14],
        '2'=>[14,17,1,2,4,8,31], '3'=>[30,1,1,14,1,1,30],
        '4'=>[2,6,10,18,31,2,2], '5'=>[31,16,16,30,1,1,30],
        '6'=>[14,16,16,30,17,17,14], '7'=>[31,1,2,4,8,8,8],
        '8'=>[14,17,17,14,17,17,14], '9'=>[14,17,17,15,1,1,14],
        ' '=>[0;7], '!'=>[4,4,4,4,4,0,4], '"'=>[10,10,10,0,0,0,0],
        '#'=>[10,10,31,10,31,10,10], '$'=>[4,15,20,14,5,30,4],
        '%'=>[25,25,2,4,8,19,19], '&'=>[12,18,20,8,21,18,13],
        '\''=>[4,4,8,0,0,0,0], '('=>[2,4,8,8,8,4,2], ')'=>[8,4,2,2,2,4,8],
        '*'=>[0,21,14,31,14,21,0], '+'=>[0,4,4,31,4,4,0],
        ','=>[0,0,0,0,0,4,8], '-'=>[0,0,0,31,0,0,0],
        '.'=>[0,0,0,0,0,0,4], '/'=>[1,1,2,4,8,16,16],
        ':'=>[0,4,4,0,4,4,0], ';'=>[0,4,4,0,4,4,8],
        '<'=>[2,4,8,16,8,4,2], '='=>[0,0,31,0,31,0,0],
        '>'=>[8,4,2,1,2,4,8], '@'=>[14,17,23,21,23,16,14],
        '['=>[14,8,8,8,8,8,14], '\\'=>[16,16,8,4,2,1,1],
        ']'=>[14,2,2,2,2,2,14], '^'=>[4,10,17,0,0,0,0],
        '_'=>[0,0,0,0,0,0,31], '\x60'=>[8,4,0,0,0,0,0],
        '{'=>[3,4,4,8,4,4,3], '|'=>[4;7], '}'=>[24,4,4,2,4,4,24],
        '~'=>[0,0,8,21,2,0,0], _=>[14,17,1,2,4,0,4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use VanillaFont::MouseText;
    use tr_assets::xnb::{FontPage, SurfaceFormat, Texture2D};

    #[test]
    #[ignore = "requires the private 1.4.6.2 Content tree"]
    fn release_329_fonts_decode_measure_and_render() {
        let root = Path::new("/home/antigravity/terraria_ref/1.4.6.2/data/noarch/game/Content");
        for font in [
            MouseText,
            VanillaFont::ItemStack,
            VanillaFont::CombatText,
            VanillaFont::CombatCrit,
            VanillaFont::DeathText,
        ] {
            // Drop large atlases before decoding the next font.
            let mut cache = FontCache::new(root);
            let face = cache
                .get(font)
                .unwrap_or_else(|| panic!("failed to load {font:?}"));
            assert!(face.pages.len() > 1 && !face.glyphs.is_empty());
            assert!(face.pages.iter().all(|page| !page.bounds().is_empty()
                && page.pixels.len() == page.width as usize * page.height as usize * 4));
            let text = "Ag 123";
            assert!(text.chars().all(|ch| face.glyphs.contains_key(&ch)));
            let (w, h) = cache.measure_text(font, text, 1.);
            assert!(w.is_finite() && w > 0. && h.is_finite() && h > 0.);
            let mut dst = RgbaImage::new(w.ceil() as u32, h.ceil() as u32);
            cache.draw_text(&mut dst, font, text, 0., 0., 1., Color::WHITE);
            let ink = dst.pixels.chunks_exact(4).filter(|p| p[3] != 0).count();
            assert!(ink > 0, "{font:?} rendered no ink");
            eprintln!("{font:?}: {w} x {h}, {ink} covered pixels");
        }
    }

    fn synthetic() -> FontCache {
        let texture = |pixels: Vec<Color>| Texture2D {
            format: SurfaceFormat::Color,
            width: pixels.len() as u32,
            height: 1,
            mips: vec![pixels],
        };
        let half = Color::rgba(128, 128, 128, 128);
        let font = SpriteFont {
            pages: vec![
                FontPage {
                    texture: texture(vec![Color::TRANSPARENT, Color::WHITE]),
                    glyphs: vec![Rect::new(1, 0, 1, 1), Rect::new(0, 0, 1, 1)],
                    cropping: vec![Rect::new(-1, 1, 1, 6), Rect::new(0, 0, 1, 6)],
                    chars: vec!['A', ' '],
                    kerning: vec![[1., 3., -1.], [0., 2., 0.]],
                },
                FontPage {
                    texture: texture(vec![half, half]),
                    glyphs: vec![Rect::new(0, 0, 2, 1)],
                    cropping: vec![Rect::new(0, 2, 2, 10)],
                    chars: vec!['β'],
                    kerning: vec![[-1., 2., 1.]],
                },
            ],
            line_spacing: 8,
            spacing: 0.5,
            default_char: Some('A'),
        };
        let mut cache = FontCache::new("unused");
        cache.fonts.insert(MouseText, Some(font.into()));
        cache
    }

    fn pixel(image: &RgbaImage, x: u32, y: u32) -> Color {
        let i = ((image.width * y + x) * 4) as usize;
        Color::from(<[u8; 4]>::try_from(&image.pixels[i..i + 4]).unwrap())
    }

    #[test]
    fn measures_signed_bearings_spacing_and_final_line_height() {
        let mut cache = synthetic();
        let mut size = |text| cache.measure_text(MouseText, text, 2.);
        assert_eq!(size(""), (0., 0.));
        assert_eq!(size("A"), (8., 16.));
        assert_eq!(size("β"), (6., 20.));
        assert_eq!(size("Aβ"), (11., 20.));
        assert_eq!(size("Aβ\r\nA"), (11., 32.));
        assert_eq!(size("A\nβ"), (8., 36.));
        assert_eq!(size("A\n"), (8., 32.));
        assert_eq!(size("missing"), size("AAAAAAA"));
        assert_eq!(cache.measure_text(MouseText, "A", 0.), (0., 0.));
    }

    #[test]
    fn uses_page_crop_tint_and_signed_advance_before_rounding() {
        let mut cache = synthetic();
        let mut dst = RgbaImage::new(12, 20);
        let tint = Color::rgba(140, 60, 10, 128);
        cache.draw_text(&mut dst, MouseText, "Aβ\nA", -1., 0., 2., tint);
        assert_eq!(pixel(&dst, 0, 2), tint);
        assert_eq!(pixel(&dst, 1, 2), Color::TRANSPARENT);
        assert_eq!(pixel(&dst, 3, 4), Color::TRANSPARENT);
        assert_eq!(pixel(&dst, 4, 4), Color::rgba(140, 60, 10, 64));
        assert_eq!(pixel(&dst, 7, 5), pixel(&dst, 4, 4));
        assert_eq!(pixel(&dst, 0, 18), tint);
        cache.draw_text(&mut dst, MouseText, "A", f32::MAX, -1., 1., tint);
    }

    #[test]
    fn wraps_at_words_and_splits_overlong_utf8_without_dropping_lines() {
        let mut cache = synthetic();
        assert_eq!(
            cache.wrap_text(MouseText, "AA AA\r\n\nAAA\n", 2., 15.),
            ["AA", "AA", "", "AA", "A", ""]
        );
        assert_eq!(cache.wrap_text(MouseText, "Aβ", 2., 11.), ["Aβ"]);
        assert_eq!(cache.wrap_text(MouseText, "βββ", 1., 0.), ["β", "β", "β"]);
    }

    #[test]
    fn outlines_and_centers_the_whole_block() {
        let mut cache = synthetic();
        let mut dst = RgbaImage::new(11, 11);
        cache.draw_text_centered_outlined(
            &mut dst,
            MouseText,
            "A",
            7.,
            8.,
            1.,
            Color::WHITE,
            Color::BLACK,
        );
        assert_eq!(pixel(&dst, 5, 5), Color::WHITE);
        for (x, y) in [(3, 5), (7, 5), (5, 3), (5, 7), (4, 4), (6, 6)] {
            assert_eq!(pixel(&dst, x, y), Color::BLACK);
        }
        assert_eq!(pixel(&dst, 2, 5), Color::TRANSPARENT);
        let mut tiny = RgbaImage::new(4, 4);
        cache.draw_text_outlined(
            &mut tiny,
            MouseText,
            "A",
            1.,
            0.,
            0.5,
            Color::WHITE,
            Color::BLACK,
        );
        assert_eq!(pixel(&tiny, 1, 1), Color::WHITE);
        assert_eq!(pixel(&tiny, 0, 1), Color::BLACK);
        assert_eq!(pixel(&tiny, 3, 1), Color::TRANSPARENT);
    }

    #[test]
    fn absent_font_and_missing_default_use_the_bitmap_atlas() {
        let mut cache = FontCache::new("unused");
        assert_eq!(cache.measure_text(MouseText, "A?", 1.), (11., 8.));
        assert!(matches!(cache.fonts.get(&MouseText), Some(None)));
        let mut dst = RgbaImage::new(11, 8);
        cache.draw_text(&mut dst, MouseText, "A🦀", 0., 0., 1., Color::WHITE);
        assert_eq!(pixel(&dst, 2, 0), Color::WHITE);
        assert_eq!(pixel(&dst, 8, 6), Color::WHITE);
        assert_eq!(pixel(&dst, 5, 0), Color::TRANSPARENT);
        let mut cache = synthetic();
        cache
            .fonts
            .get_mut(&MouseText)
            .unwrap()
            .as_mut()
            .unwrap()
            .default_char = None;
        assert_eq!(cache.measure_text(MouseText, "B", 1.), (5., 8.));
    }

    #[test]
    fn nine_slice_preserves_corners_stretches_interior_and_clips() {
        let mut sheet = RgbaImage::new(5, 5);
        for y in 0..5 {
            for x in 0..5 {
                sheet.blend_pixel(x, y, Color::rgb(x as u8, y as u8, 255));
            }
        }
        let mut dst = RgbaImage::new(9, 7);
        let tint = Color::rgba(255, 255, 88, 128);
        draw_nine_slice(&mut dst, &sheet, Rect::new(0, 0, 9, 7), 2, tint);
        for (y, sy) in [0, 1, 2, 2, 2, 3, 4].into_iter().enumerate() {
            for (x, sx) in [0, 1, 2, 2, 2, 2, 2, 3, 4].into_iter().enumerate() {
                assert_eq!(
                    pixel(&dst, x as u32, y as u32),
                    Color::rgba(sx, sy, 88, 128)
                );
            }
        }
        let mut tiny = RgbaImage::new(2, 1);
        draw_nine_slice(&mut tiny, &sheet, Rect::new(-1, 0, 3, 1), 2, Color::WHITE);
        assert_eq!(pixel(&tiny, 0, 0), pixel(&sheet, 1, 0));
        assert_eq!(pixel(&tiny, 1, 0), pixel(&sheet, 4, 0));
        draw_nine_slice(&mut tiny, &sheet, Rect::new(1, 0, 0, 1), u32::MAX, tint);
        assert_eq!(pixel(&tiny, 1, 0), pixel(&sheet, 4, 0));
    }
}
