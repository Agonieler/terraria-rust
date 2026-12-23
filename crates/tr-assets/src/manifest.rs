//! Deterministic, versioned metadata for a local Content tree.
use crate::{
    Error, Result,
    localization::{Value, json},
};
use std::{collections::BTreeMap, fmt::Write};

pub const FILE_NAME: &str = "manifest.json";
const SCHEMA: u32 = 1;

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Texture {
        width: u32,
        height: u32,
        mips: u32,
    },
    Font {
        width: u32,
        height: u32,
        pages: u32,
        glyphs: u32,
    },
    Sound {
        channels: u16,
        sample_rate: u32,
        bits_per_sample: u16,
        duration_ms: u32,
        loop_start: u32,
        loop_length: u32,
    },
    Shader {
        reader: String,
    },
    WaveBank {
        name: String,
        entries: u32,
    },
    Raw {
        reader: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Relative to Content, using '/' as separator.
    pub path: String,
    pub byte_size: u64,
    pub hash: u64,
    pub kind: Kind,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    pub entries: Vec<Entry>,
}

fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\x1f' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

type Object = BTreeMap<String, Value>;

fn string(obj: &mut Object, key: &str) -> Result<String> {
    match obj.remove(key) {
        Some(Value::String(s)) => Ok(s),
        _ => Err(Error("missing or invalid manifest string")),
    }
}

fn number<T: TryFrom<u64>>(obj: &mut Object, key: &str) -> Result<T> {
    match obj.remove(key) {
        Some(Value::Number(n)) => {
            T::try_from(n).map_err(|_| Error("manifest integer out of range"))
        }
        _ => Err(Error("missing or invalid manifest number")),
    }
}

impl Entry {
    fn write(&self, out: &mut String) {
        write!(
            out,
            r#"    {{"path":{},"byte_size":{},"fnv1a64":"{:016x}","kind":"#,
            quoted(&self.path),
            self.byte_size,
            self.hash
        )
        .unwrap();
        match &self.kind {
            Kind::Texture {width,height,mips} => write!(out,r#""texture","width":{width},"height":{height},"mips":{mips}"#),
            Kind::Font {width,height,pages,glyphs} => write!(out,r#""font","width":{width},"height":{height},"pages":{pages},"glyphs":{glyphs}"#),
            Kind::Sound {channels,sample_rate,bits_per_sample,duration_ms,loop_start,loop_length} =>
                write!(out,r#""sound","channels":{channels},"sample_rate":{sample_rate},"bits_per_sample":{bits_per_sample},"duration_ms":{duration_ms},"loop_start":{loop_start},"loop_length":{loop_length}"#),
            Kind::Shader {reader} => write!(out,r#""shader","reader":{}"#,quoted(reader)),
            Kind::WaveBank {name,entries} => write!(out,r#""wave_bank","name":{},"entries":{entries}"#,quoted(name)),
            Kind::Raw {reader} => write!(out,r#""raw","reader":{}"#,quoted(reader)),
        }.unwrap();
        out.push('}');
    }

    fn parse(mut obj: Object) -> Result<Self> {
        let path = string(&mut obj, "path")?;
        let byte_size = number(&mut obj, "byte_size")?;
        let hash = string(&mut obj, "fnv1a64")?;
        if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error("invalid FNV-1a hash"));
        }
        let hash = u64::from_str_radix(&hash, 16).map_err(|_| Error("invalid hash"))?;
        let kind = match string(&mut obj, "kind")?.as_str() {
            "texture" => Kind::Texture {
                width: number(&mut obj, "width")?,
                height: number(&mut obj, "height")?,
                mips: number(&mut obj, "mips")?,
            },
            "font" => Kind::Font {
                width: number(&mut obj, "width")?,
                height: number(&mut obj, "height")?,
                pages: number(&mut obj, "pages")?,
                glyphs: number(&mut obj, "glyphs")?,
            },
            "sound" => Kind::Sound {
                channels: number(&mut obj, "channels")?,
                sample_rate: number(&mut obj, "sample_rate")?,
                bits_per_sample: number(&mut obj, "bits_per_sample")?,
                duration_ms: number(&mut obj, "duration_ms")?,
                loop_start: number(&mut obj, "loop_start")?,
                loop_length: number(&mut obj, "loop_length")?,
            },
            "shader" => Kind::Shader {
                reader: string(&mut obj, "reader")?,
            },
            "wave_bank" => Kind::WaveBank {
                name: string(&mut obj, "name")?,
                entries: number(&mut obj, "entries")?,
            },
            "raw" => Kind::Raw {
                reader: string(&mut obj, "reader")?,
            },
            _ => return Err(Error("unknown manifest kind")),
        };
        Ok(Self {
            path,
            byte_size,
            hash,
            kind,
        })
    }
}

impl Manifest {
    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\n  \"schema\": {SCHEMA},\n  \"version\": \"{}\",\n  \"release\": {},\n  \"entries\": [\n",
            tr_core::VERSION,
            tr_core::CUR_RELEASE
        );
        for (i, entry) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push_str(",\n");
            }
            entry.write(&mut out);
        }
        out.push_str("\n  ]\n}\n");
        out
    }

    pub fn from_json(text: &str) -> Result<Self> {
        let mut obj = json(text)?.object()?;
        if number::<u32>(&mut obj, "schema")? != SCHEMA
            || string(&mut obj, "version")? != tr_core::VERSION
            || number::<i32>(&mut obj, "release")? != tr_core::CUR_RELEASE
        {
            return Err(Error("incompatible manifest version"));
        }
        let Some(Value::Array(values)) = obj.remove("entries") else {
            return Err(Error("missing manifest entries"));
        };
        let entries = values
            .into_iter()
            .map(|v| Entry::parse(v.object()?))
            .collect::<Result<_>>()?;
        Ok(Self { entries })
    }
}
