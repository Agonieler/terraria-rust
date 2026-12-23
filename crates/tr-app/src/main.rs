//! Desktop entry point for headless save previews.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;
use tr_app::{renderer::render_world, texture_cache::TextureCache, world_bridge::WorldSnapshot};
use tr_core::{Rect, Vec2};
use tr_format::world::World;
use tr_render::{Camera2D, TILE_SIZE_PX, software::encode_png};

const USAGE: &str = "tr-app render-world --content-dir <Content> --world <wld> --out <png> [--width 1280] [--height 720] [--x <tile_x>] [--y <tile_y>] [--zoom 2.0]";

struct Options {
    content: PathBuf,
    world: PathBuf,
    out: PathBuf,
    width: u32,
    height: u32,
    x: Option<i32>,
    y: Option<i32>,
    zoom: f32,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        if args.next().as_deref() != Some("render-world".as_ref()) {
            return Err(USAGE.into());
        }
        let (mut content, mut world, mut out) = (None, None, None);
        let (mut width, mut height, mut zoom) = (1280, 720, 2.0f32);
        let (mut x, mut y) = (None, None);
        while let Some(key) = args.next() {
            let key = key.to_str().ok_or("invalid option")?;
            let value = args
                .next()
                .ok_or_else(|| format!("missing value for {key}"))?;
            let invalid = |_| format!("invalid value for {key}");
            match key {
                "--content-dir" => content = Some(value.into()),
                "--world" => world = Some(value.into()),
                "--out" => out = Some(value.into()),
                "--width" => width = value.to_string_lossy().parse().map_err(invalid)?,
                "--height" => height = value.to_string_lossy().parse().map_err(invalid)?,
                "--x" => x = Some(value.to_string_lossy().parse().map_err(invalid)?),
                "--y" => y = Some(value.to_string_lossy().parse().map_err(invalid)?),
                "--zoom" => {
                    zoom = value
                        .to_string_lossy()
                        .parse()
                        .map_err(|_| "invalid zoom")?
                }
                _ => return Err(format!("unknown option {key}")),
            }
        }
        if width == 0 || height == 0 || !zoom.is_finite() || zoom <= 0. {
            return Err("width, height and zoom must be finite and positive".into());
        }
        Ok(Self {
            content: content.ok_or("missing --content-dir")?,
            world: world.ok_or("missing --world")?,
            out: out.ok_or("missing --out")?,
            width,
            height,
            x,
            y,
            zoom,
        })
    }

    fn run(self) -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let snapshot = WorldSnapshot::from_world(&World::decode(&fs::read(&self.world)?)?)?;
        let h = &snapshot.header;
        let x = self.x.unwrap_or(h.spawn[0]);
        let y = self.y.unwrap_or(h.spawn[1]);
        let camera = Camera2D::new(
            Vec2::new(x as f32 * TILE_SIZE_PX, y as f32 * TILE_SIZE_PX),
            self.zoom,
            Rect::new(0, 0, self.width, self.height),
        );
        let mut cache = TextureCache::new(self.content);
        let render_start = Instant::now();
        let image = render_world(&snapshot.tiles, h, camera, &mut cache)?;
        let elapsed = render_start.elapsed();
        fs::write(&self.out, encode_png(&image))?;
        let (tiles, walls) = cache.counts();
        println!(
            "{} (seed {}, rock {}) at ({x}, {y}), {}x{} @ {}x -> {}",
            h.name,
            h.seed,
            h.rock_layer,
            self.width,
            self.height,
            self.zoom,
            self.out.display()
        );
        println!(
            "Decoded {tiles} tile and {walls} wall textures. Render {elapsed:.2?}, total {:.2?}",
            start.elapsed()
        );
        Ok(())
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match Options::parse(args.into_iter())
        .map_err(Into::into)
        .and_then(Options::run)
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tr-app: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(flags: &str) -> Result<Options, String> {
        let args =
            format!("render-world --world demo.wld --content-dir Content --out demo.png {flags}");
        Options::parse(args.split_whitespace().map(OsString::from))
    }

    #[test]
    fn defaults_and_independent_camera_overrides() {
        let opts = parse("").unwrap();
        assert_eq!((opts.width, opts.height, opts.zoom), (1280, 720, 2.));
        assert_eq!((opts.x, opts.y), (None, None));
        let opts = parse("--y 400 --zoom 1.5").unwrap();
        assert_eq!((opts.x, opts.y, opts.zoom), (None, Some(400), 1.5));
        for invalid in [
            "--width 0",
            "--height -1",
            "--zoom NaN",
            "--zoom 0",
            "--x",
            "--other 1",
        ] {
            assert!(parse(invalid).is_err());
        }
    }
}
