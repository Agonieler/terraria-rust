//! Scan user-selected content and publish only metadata to the private cache.

use std::{
    env, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::ExitCode,
};
use tr_assets::{
    manifest::{Entry, FILE_NAME, Kind, Manifest, fnv1a64},
    xnb::{self, Asset},
    xwb,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const USAGE: &str = "tr-prepare --content-dir <path> [--out-dir <.local/path>] [--verify-all]";

struct Options {
    content: PathBuf,
    out: PathBuf,
    verify: bool,
}

fn options() -> Result<Options> {
    let mut args = env::args_os().skip(1);
    let mut content = None;
    let mut out = PathBuf::from(".local/prepared");
    let mut verify = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--content-dir") => content = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            Some("--out-dir") => out = args.next().ok_or(USAGE)?.into(),
            Some("--verify-all") => verify = true,
            Some("--help" | "-h") => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(Options {
        content: content.ok_or(USAGE)?.canonicalize()?,
        out,
        verify,
    })
}

/// Reject traversal and links before creating anything. A cache can live in
/// any .local directory outside Content, including an absolute output path.
fn cache_path(path: &Path, content: &Path) -> Result<PathBuf> {
    let absolute = env::current_dir()?.join(path);
    let mut dir = PathBuf::new();
    let mut private = false;
    for component in absolute.components() {
        if component == Component::ParentDir {
            return Err("parent traversal in output directory".into());
        }
        dir.push(component);
        private |= component.as_os_str() == ".local";
        match dir.symlink_metadata() {
            Ok(meta) if !meta.is_dir() => {
                return Err("output path contains a file or symlink".into());
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    if !private || dir.starts_with(content) {
        return Err("output must be under .local and outside the source Content tree".into());
    }
    Ok(dir)
}

fn publish(dir: &Path, text: &str) -> Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".manifest-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&temp, dir.join(FILE_NAME))) {
        let _ = fs::remove_file(&temp);
        return Err(e.into());
    }
    Ok(())
}

fn scan(dir: &Path, root: bool, paths: &mut Vec<PathBuf>) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let ty = item.file_type()?;
        let path = item.path();
        let name = item.file_name();
        if ty.is_dir() && (!root || matches!(name.to_str(), Some("Images" | "Sounds" | "Fonts"))) {
            scan(&path, false, paths)?;
        } else if ty.is_file()
            && (path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("xnb"))
                || (root && name == "Wave Bank.xwb"))
        {
            paths.push(path);
        }
    }
    Ok(())
}

fn inspect(path: &str, bytes: &[u8]) -> Result<Kind> {
    if path == "Wave Bank.xwb" {
        let bank = xwb::decode(bytes)?;
        return Ok(Kind::WaveBank {
            name: bank.name.to_owned(),
            entries: bank.entries.len() as u32,
        });
    }
    Ok(match xnb::decode(bytes)?.asset {
        Asset::Texture(t) => Kind::Texture {
            width: t.width,
            height: t.height,
            mips: t.mips.len() as u32,
        },
        Asset::Sound(s) => Kind::Sound {
            channels: s.format.channels,
            sample_rate: s.format.sample_rate,
            bits_per_sample: s.format.bits_per_sample,
            duration_ms: s.duration_ms,
            loop_start: s.loop_start,
            loop_length: s.loop_length,
        },
        Asset::Font(f) => Kind::Font {
            width: f.pages[0].texture.width,
            height: f.pages[0].texture.height,
            pages: f.pages.len() as u32,
            glyphs: f.pages.iter().map(|p| p.chars.len() as u32).sum(),
        },
        Asset::Raw { reader, .. }
            if reader.split(',').next().unwrap().ends_with("EffectReader") =>
        {
            Kind::Shader { reader }
        }
        Asset::Raw { reader, .. } => Kind::Raw { reader },
    })
}

fn prepare(root: &Path, file: &Path, verify: bool) -> Result<Entry> {
    let path = file
        .strip_prefix(root)?
        .to_str()
        .ok_or("non-UTF-8 asset path")?
        .replace(std::path::MAIN_SEPARATOR, "/");
    let bytes = fs::read(file)?;
    let kind = inspect(&path, &bytes)?;
    if verify {
        let valid = match path.split('/').next() {
            Some("Images") => matches!(kind, Kind::Texture { .. }),
            Some("Fonts") => matches!(kind, Kind::Font { .. }),
            Some("Sounds") => matches!(kind, Kind::Sound { .. }),
            _ if path.ends_with("Shader.xnb") => matches!(kind, Kind::Shader { .. }),
            _ => true,
        };
        if !valid {
            return Err("unexpected asset type for path".into());
        }
    }
    Ok(Entry {
        path,
        byte_size: bytes.len() as u64,
        hash: fnv1a64(&bytes),
        kind,
    })
}

fn run(options: Options) -> Result<()> {
    let dir = cache_path(&options.out, &options.content)?;
    let mut paths = Vec::new();
    scan(&options.content, true, &mut paths)?;
    if paths.is_empty() {
        return Err("no XNB or wave bank files in Content".into());
    }
    paths.sort();
    let mut manifest = Manifest::default();
    let mut failures = 0;
    let (mut images, mut sounds, mut fonts, mut shaders, mut banks, mut waves, mut raw) =
        (0, 0, 0, 0, 0, 0, 0);
    for file in paths {
        match prepare(&options.content, &file, options.verify) {
            Ok(entry) => {
                match entry.kind {
                    Kind::Texture { .. } => images += 1,
                    Kind::Sound { .. } => sounds += 1,
                    Kind::Font { .. } => fonts += 1,
                    Kind::Shader { .. } => shaders += 1,
                    Kind::WaveBank { entries, .. } => {
                        banks += 1;
                        waves += entries;
                    }
                    Kind::Raw { .. } => raw += 1,
                }
                manifest.entries.push(entry);
            }
            Err(e) => {
                eprintln!("{}: {e}", file.display());
                failures += 1;
            }
        }
    }
    println!(
        "images={images} sounds={sounds} fonts={fonts} shaders={shaders} wave_banks={banks} waves={waves} raw={raw} total={} failures={failures}",
        manifest.entries.len() + failures
    );
    if failures != 0 {
        return Err("asset validation failed, manifest unchanged".into());
    }
    let text = manifest.to_json();
    if options.verify && Manifest::from_json(&text)? != manifest {
        return Err("manifest round trip failed".into());
    }
    publish(&dir, &text)?;
    println!("Wrote {}", dir.join(FILE_NAME).display());
    Ok(())
}

fn main() -> ExitCode {
    match options().and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tr-prepare: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_source_and_cache_escape() {
        let root = env::current_dir().unwrap();
        let source = root.join("Content");
        for dir in ["src", "Content/.local", ".local/../src"] {
            assert!(cache_path(Path::new(dir), &source).is_err());
        }
        assert_eq!(
            cache_path(Path::new(".local/prepared"), &source).unwrap(),
            root.join(".local/prepared")
        );
    }

    #[test]
    fn invalid_input_is_a_failure() {
        assert!(inspect("Images/bad.xnb", b"XNB").is_err());
        assert!(inspect("Wave Bank.xwb", b"WBND").is_err());
    }
}
