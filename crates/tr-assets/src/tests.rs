//! Small, independently constructed streams. No filesystem or installed game.

use crate::{
    localization, lzx,
    manifest::{Entry, Kind, Manifest, fnv1a64},
    xnb::{self, Asset, SurfaceFormat},
    xwb::{self, Codec},
};
use tr_core::{Color, Rect};

fn words(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|n| n.to_le_bytes()));
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn put(&mut self, n: usize, bits: u32) {
        self.0.extend((0..bits).rev().map(|i| ((n >> i) & 1) as u8));
    }

    fn finish(self) -> Vec<u8> {
        self.0
            .chunks(16)
            .flat_map(|chunk| {
                let mut word = 0u16;
                for (i, b) in chunk.iter().enumerate() {
                    word |= (*b as u16) << (15 - i);
                }
                word.to_le_bytes()
            })
            .collect()
    }
}

fn framed(size: usize, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    if size != 32768 {
        v.push(255);
        v.extend((size as u16).to_be_bytes());
    }
    v.extend((body.len() as u16).to_be_bytes());
    v.extend(body);
    v
}

fn raw_block(data: &[u8], size: usize, e8: bool) -> Vec<u8> {
    let mut w = Writer::default();
    w.put(e8 as usize, 1);
    if e8 {
        w.put(1024, 32);
    }
    w.put(3, 3);
    w.put(size, 24);
    let mut bytes = w.finish();
    words(&mut bytes, &[1, 1, 1]);
    bytes.extend(data);
    if data.len() % 2 == 1 {
        bytes.push(0);
    }
    framed(data.len(), &bytes)
}

// A two-symbol pre-tree (unchanged or set a single new length).
fn lengths(w: &mut Writer, count: usize, width: usize, nonzero: &[usize]) {
    for i in 0..20 {
        w.put(usize::from(i == 0 || i == 17 - width), 4);
    }
    for i in 0..count {
        w.put(usize::from(nonzero.contains(&i)), 1);
    }
}

fn coded(aligned: bool, literals: usize) -> Vec<u8> {
    let mut w = Writer::default();
    w.put(0, 1);
    w.put(if aligned { 2 } else { 1 }, 3);
    w.put(literals + 12, 24);
    if aligned {
        for _ in 0..8 {
            w.put(3, 3);
        }
    }
    // Main codes 00=A, 01=B, 10=R0 with length extension, 11=slot 8.
    lengths(&mut w, 256, 2, &[65, 66]);
    lengths(&mut w, 256, 2, &[7, 64]);
    lengths(&mut w, 249, 1, &[0, 1]);
    for i in 0..literals {
        w.put(i & 1, 2);
    }
    w.put(3, 2);
    w.put(1, 3); // distance 14 + 1
    w.put(2, 2);
    w.put(1, 1); // length 9 + 1
    framed(literals + 12, &w.finish())
}

#[test]
fn verbatim_and_aligned_matches() {
    for aligned in [false, true] {
        assert_eq!(
            lzx::decompress(&coded(aligned, 16), 28).unwrap(),
            b"ABABABABABABABABBABABABABABA"
        );
        assert!(lzx::decompress(&coded(aligned, 2), 14).is_err());
    }
}

#[test]
fn block_crosses_short_and_extended_frames() {
    let mut packed = raw_block(&vec![13; 32768], 32772, false);
    packed.extend(framed(4, b"tail"));
    packed.extend([0; 5]);
    let decoded = lzx::decompress(&packed, 32772).unwrap();
    assert!(decoded[..32768].iter().all(|&v| v == 13));
    assert_eq!(&decoded[32768..], b"tail");
}

#[test]
fn intel_calls_translate_only_inside_frame() {
    let mut data = vec![0; 25];
    data[1..6].copy_from_slice(&[232, 50, 0, 0, 0]);
    data[6..11].copy_from_slice(&[232, 255, 255, 255, 255]);
    data[15..20].copy_from_slice(&[232, 40, 0, 0, 0]);
    let decoded = lzx::decompress(&raw_block(&data, 25, true), 25).unwrap();
    data[2] = 49;
    data[7..11].copy_from_slice(&1023i32.to_le_bytes());
    assert_eq!(decoded, data);
}

#[test]
fn malformed_lzx_streams() {
    let packed = coded(false, 16);
    for i in 0..packed.len() {
        assert!(lzx::decompress(&packed[..i], 28).is_err());
    }
    for size in [0, 27, 29, usize::MAX] {
        assert!(lzx::decompress(&packed, size).is_err());
    }
    assert!(lzx::decompress(&framed(3, &[0; 6]), 3).is_err());
    assert!(lzx::decompress(&raw_block(b"bad", 4, false), 3).is_err());
}

fn xnb_file(flags: u8, readers: &[&str], data: &[u8]) -> Vec<u8> {
    let mut body = vec![readers.len() as u8];
    for name in readers {
        if name.len() >= 128 {
            body.extend([name.len() as u8 | 128, (name.len() >> 7) as u8]);
        } else {
            body.push(name.len() as u8);
        }
        body.extend(name.as_bytes());
        words(&mut body, &[0]);
    }
    body.extend([0, 1]);
    body.extend(data);
    let mut file = b"XNBw\x05".to_vec();
    file.push(flags);
    words(&mut file, &[0]);
    if flags & 128 != 0 {
        words(&mut file, &[body.len() as u32]);
        file.extend(raw_block(&body, body.len(), false));
    } else {
        file.extend(body);
    }
    let len = file.len() as u32;
    file[6..10].copy_from_slice(&len.to_le_bytes());
    file
}

fn texture(format: u32, width: u32, height: u32, mips: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    words(&mut bytes, &[format, width, height, mips.len() as u32]);
    for level in mips {
        words(&mut bytes, &[level.len() as u32]);
        bytes.extend(*level);
    }
    bytes
}

#[test]
fn color_mips_and_profiles() {
    let data = texture(0, 2, 1, &[&[1, 2, 3, 4, 5, 6, 7, 8], &[9, 10, 11, 12]]);
    for flags in [0, 1, 128, 129] {
        let file = xnb_file(flags, &["Texture2DReader"], &data);
        let decoded = xnb::decode(&file).unwrap();
        assert_eq!(decoded.flags, flags);
        let Asset::Texture(t) = decoded.asset else {
            panic!()
        };
        assert_eq!(t.format, SurfaceFormat::Color);
        assert_eq!(
            t.level(0).unwrap().pixels,
            [Color::rgba(1, 2, 3, 4), Color::rgba(5, 6, 7, 8)]
        );
        let mip = t.level(1).unwrap();
        assert_eq!((mip.width, mip.height), (1, 1));
        assert_eq!(mip.pixels, [Color::rgba(9, 10, 11, 12)]);
        assert!(t.level(2).is_none());
    }
}

fn dxt(format: u32, width: u32, data: &[u8]) -> Vec<Color> {
    let file = xnb_file(0, &["Texture2DReader"], &texture(format, width, 1, &[data]));
    let Asset::Texture(mut t) = xnb::decode(&file).unwrap().asset else {
        panic!()
    };
    t.mips.remove(0)
}

#[test]
fn dxt1_palette_and_clipped_blocks() {
    let pixels = dxt(
        4,
        5,
        &[0, 0, 255, 255, 0xe4, 0, 0, 0, 0, 248, 0, 0, 0, 0, 0, 0],
    );
    assert_eq!(
        pixels,
        [
            Color::BLACK,
            Color::WHITE,
            Color::rgb(127, 127, 127),
            Color::TRANSPARENT,
            Color::rgb(255, 0, 0)
        ]
    );
}

#[test]
fn dxt3_explicit_alpha_four_color_mode() {
    assert_eq!(
        dxt(
            5,
            4,
            &[0x10, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 0xe4, 0, 0, 0]
        ),
        [
            Color::TRANSPARENT,
            Color::rgba(255, 255, 255, 17),
            Color::rgba(85, 85, 85, 238),
            Color::rgb(170, 170, 170)
        ]
    );
}

#[test]
fn dxt5_both_alpha_tables() {
    for (a, b, expected) in [(0, 100, [0, 20, 0, 255]), (70, 0, [70, 60, 20, 10])] {
        let mut block = [0; 16];
        block[0] = a;
        block[1] = b;
        block[2..4].copy_from_slice(&(2u16 << 3 | 6 << 6 | 7 << 9).to_le_bytes());
        assert_eq!(
            dxt(6, 4, &block).iter().map(|c| c.a).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn malformed_textures_and_xnb_headers() {
    for data in [
        texture(0, 0, 1, &[&[]]),
        texture(1, 1, 1, &[&[0; 4]]),
        texture(4, 4, 4, &[&[0; 7]]),
        texture(0, u32::MAX, u32::MAX, &[&[]]),
        texture(6, 1, 1, &[&[0; 16], &[0; 16]]),
    ] {
        assert!(xnb::decode(&xnb_file(0, &["Texture2DReader"], &data)).is_err());
    }
    let file = xnb_file(0, &["Reader"], &[0; 6]);
    for i in 0..file.len() {
        assert!(xnb::decode(&file[..i]).is_err());
    }
    for (idx, b) in [(0, 0), (4, 4), (5, 2), (6, 0), (10, 0)] {
        let mut corrupt = file.clone();
        corrupt[idx] = b;
        assert!(xnb::decode(&corrupt).is_err());
    }
    let mut corrupt = file;
    corrupt[11..16].fill(255);
    assert!(xnb::decode(&corrupt).is_err());
}

#[test]
fn pcm_and_loop_bounds() {
    let mut sound = Vec::new();
    words(&mut sound, &[18, 0x10001, 8000, 16000, 0x100002]);
    sound.extend([0, 0]);
    words(&mut sound, &[4, 0x04030201, 1, 1, 5]);
    for flags in [1, 129] {
        let file = xnb_file(flags, &["SoundEffectReader"], &sound);
        let Asset::Sound(s) = xnb::decode(&file).unwrap().asset else {
            panic!()
        };
        assert_eq!(s.data, [1, 2, 3, 4]);
        assert_eq!((s.loop_start, s.loop_length, s.duration_ms), (1, 1, 5));
        assert_eq!(
            (
                s.format.channels,
                s.format.sample_rate,
                s.format.bits_per_sample
            ),
            (1, 8000, 16)
        );
    }
    sound[34] = 2;
    assert!(xnb::decode(&xnb_file(1, &["SoundEffectReader"], &sound)).is_err());
}

fn font_file(dynamic: bool, flags: u8) -> Vec<u8> {
    let mut body = Vec::new();
    if dynamic {
        words(&mut body, &[0.5f32.to_bits(), 19]);
        body.push(b'?');
        words(&mut body, &[2]);
    }
    for _ in 0..if dynamic { 2 } else { 1 } {
        body.push(2);
        body.extend(texture(0, 1, 1, &[&[255; 4]]));
        for x in [0, u32::MAX] {
            body.push(3);
            words(&mut body, &[1, x, 0, 1, 1]);
        }
        body.push(4);
        words(&mut body, &[1]);
        body.extend("猫".as_bytes());
        if !dynamic {
            words(&mut body, &[19, 0.5f32.to_bits()]);
        }
        body.push(5);
        words(&mut body, &[1, 0, 2f32.to_bits(), 0]);
        if !dynamic {
            body.extend([1, b'?']);
        }
    }
    xnb_file(
        flags,
        &[
            if dynamic {
                "ReLogic.Graphics.DynamicSpriteFontReader"
            } else {
                "SpriteFontReader"
            },
            "Texture2DReader",
            "ListReader`1[[Rectangle]]",
            "ListReader`1[[Char]]",
            "ListReader`1[[Vector3]]",
        ],
        &body,
    )
}

#[test]
fn standard_and_dynamic_font_pages() {
    for flags in [0, 128] {
        for dynamic in [false, true] {
            let Asset::Font(font) = xnb::decode(&font_file(dynamic, flags)).unwrap().asset else {
                panic!()
            };
            assert_eq!(font.pages.len(), 1 + usize::from(dynamic));
            assert_eq!(
                (font.spacing, font.line_spacing, font.default_char),
                (0.5, 19, Some('?'))
            );
            for page in font.pages {
                assert_eq!(page.texture.mips[0], [Color::WHITE]);
                assert_eq!(page.chars, ['猫']);
                assert_eq!(page.glyphs, [Rect::new(0, 0, 1, 1)]);
                assert_eq!(page.cropping, [Rect::new(-1, 0, 1, 1)]);
                assert_eq!(page.kerning, [[0., 2., 0.]]);
            }
        }
    }
}

#[test]
fn effects_and_unknown_reader_names_and_bytes() {
    for reader in [
        "EffectReader".to_owned(),
        format!("CustomReader, {}", "a".repeat(150)),
    ] {
        let data = [3, 0, 0, 0, 5, 6, 7];
        let file = xnb_file(129, &[&reader], &data);
        let x = xnb::decode(&file).unwrap();
        assert_eq!(x.readers[0].name, reader);
        let Asset::Raw {
            reader: name,
            bytes,
        } = x.asset
        else {
            panic!()
        };
        assert_eq!(reader, name);
        assert_eq!(bytes, data);
    }
}

const PCM: u32 = 1 << 31 | 4 << 23 | 44100 << 5 | 2 << 2;

fn bank(compact: bool) -> Vec<u8> {
    let mut out = b"WBND".to_vec();
    let stride = if compact { 4 } else { 24 };
    let names = 148 + 2 * stride;
    words(
        &mut out,
        &[
            46,
            44,
            52,
            96,
            148,
            stride * 2,
            0,
            0,
            names,
            8,
            names + 8,
            16,
        ],
    );
    words(&mut out, &[if compact { 0x30000 } else { 0x10000 }, 2]);
    out.extend(b"Test");
    out.resize(124, 0);
    words(&mut out, &[stride, 4, 8, PCM, 0, 0]);
    if compact {
        words(&mut out, &[4 << 21, 1]);
    } else {
        words(&mut out, &[0x11, PCM, 0, 4, 0, 1, 0x20, PCM, 8, 8, 1, 1]);
    }
    out.extend(b"one\0two\0");
    out.extend(0..16);
    out
}

#[test]
fn standard_and_compact_wave_regions() {
    for compact in [false, true] {
        let bytes = bank(compact);
        let b = xwb::decode(&bytes).unwrap();
        assert_eq!(
            (b.version, b.header_version, b.name, b.entries.len()),
            (46, 44, "Test", 2)
        );
        assert_eq!(b.entries[0].data, [0, 1, 2, 3]);
        let e = &b.entries[1];
        assert_eq!(e.name, Some("two"));
        assert_eq!(e.offset, 8);
        assert_eq!(e.data, [8, 9, 10, 11, 12, 13, 14, 15]);
        assert_eq!(
            (
                e.format.codec,
                e.format.channels,
                e.format.sample_rate,
                e.format.bits_per_sample
            ),
            (Codec::Pcm, 2, 44100, 16)
        );
        if !compact {
            assert_eq!(b.entries[0].flags, 1);
            assert_eq!(
                (e.duration_samples, e.loop_start, e.loop_length),
                (Some(2), 1, 1)
            );
        }
    }
}

#[test]
fn mini_formats() {
    let raw = 48000 << 5 | 2 << 2;
    for (word, codec, align) in [
        (raw | 1, Codec::Xma, 4),
        (raw | 2 | 42 << 23, Codec::Adpcm, 128),
        (raw | 3, Codec::Wma, 929),
    ] {
        let f = xwb::MiniFormat::decode(word).unwrap();
        assert_eq!(
            (f.codec, f.block_align, f.sample_rate),
            (codec, align, 48000)
        );
    }
    assert!(xwb::MiniFormat::decode(0).is_err());
}

#[test]
fn wave_bank_truncation_offsets_and_stride() {
    for compact in [true, false] {
        let bytes = bank(compact);
        for i in 0..bytes.len() {
            assert!(xwb::decode(&bytes[..i]).is_err());
        }
        for offset in [
            0,
            12,
            20,
            44,
            48,
            56,
            124,
            128,
            if compact { 148 } else { 156 },
        ] {
            let mut broken = bytes.clone();
            broken[offset..offset + 4].fill(255);
            assert!(xwb::decode(&broken).is_err());
        }
        let mut broken = bytes;
        broken[124..128].fill(0);
        assert!(xwb::decode(&broken).is_err());
    }
}

#[test]
fn nested_localization_unicode_and_escapes() {
    let dict = localization::parse(
        r#"{"UI":{"Hello":"\u0041\ud83d\ude00","Text":"\n\r\t\b\f\/\\\""},"flat":"你好"}"#,
    )
    .unwrap();
    assert_eq!(dict["UI.Hello"], "A😀");
    assert_eq!(dict["UI.Text"], "\n\r\t\x08\x0c/\\\"");
    assert_eq!(dict["flat"], "你好");
}

#[test]
fn invalid_json_and_ambiguous_keys() {
    for text in [
        r#"{"a":"\ud800"}"#,
        r#"{"a":"\uDC00"}"#,
        r#"{"a":1}"#,
        r#"{"a":"b",}"#,
        r#"{"a":"b","a":"c"}"#,
        r#"{"a.b":"c","a":{"b":"c"}}"#,
        "{}{}",
        "[]",
        "{",
        "",
    ] {
        assert!(localization::parse(text).is_err(), "{text}");
    }
    assert!(localization::parse(&"[".repeat(1000)).is_err());
}

#[test]
fn manifest_roundtrip_and_version_gate() {
    assert_eq!(fnv1a64(b"hello"), 0xa430d84680aabd0b);
    let kinds = [
        Kind::Texture {
            width: 1,
            height: 2,
            mips: 1,
        },
        Kind::Font {
            width: 2,
            height: 2,
            pages: 1,
            glyphs: 3,
        },
        Kind::Sound {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 16,
            duration_ms: 1000,
            loop_start: 1,
            loop_length: 2,
        },
        Kind::WaveBank {
            name: "B".into(),
            entries: 42,
        },
        Kind::Shader {
            reader: "EffectReader".into(),
        },
        Kind::Raw {
            reader: "unknown".into(),
        },
    ];
    let manifest = Manifest {
        entries: kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Entry {
                path: format!("quoted\"\\\n薔薇{i}"),
                byte_size: u64::MAX,
                hash: u64::MAX,
                kind,
            })
            .collect(),
    };
    let text = manifest.to_json();
    assert_eq!(Manifest::from_json(&text).unwrap(), manifest);
    assert_eq!(Manifest::from_json(&text).unwrap().to_json(), text);
    assert!(Manifest::from_json(&text.replace("\"schema\": 1", "\"schema\": 2")).is_err());
    assert!(Manifest::from_json(&text.replace("ffffffffffffffff", "bogus")).is_err());
    assert!(
        Manifest::from_json(&text.replace("18446744073709551615", "18446744073709551616")).is_err()
    );
}
