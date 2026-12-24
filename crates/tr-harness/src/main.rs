//! Local differential checks. No implicit fixture or server access.
#![forbid(unsafe_code)]

use std::{env, ffi::OsString, fs, io, path::PathBuf, process::ExitCode};
use tr_format::world::World;
use tr_harness::format::{first_difference, summary};

const FULL_USAGE: &str = "tr-harness verify-full-vanilla --world <wld> --catalog <trcat> --recipes <trrec> [--content <dir>]";

fn full_vanilla(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let (mut world, mut catalog, mut recipes, mut content) = (None, None, None, None);
    let usage = || io::Error::new(io::ErrorKind::InvalidInput, FULL_USAGE);
    while let Some(flag) = args.next() {
        let slot = match flag.to_str() {
            Some("--world") => &mut world,
            Some("--catalog") => &mut catalog,
            Some("--recipes") => &mut recipes,
            Some("--content") => &mut content,
            _ => return Err(usage()),
        };
        let value = args.next().ok_or_else(usage)?;
        if value.is_empty() || value.as_encoded_bytes().starts_with(b"--") || slot.is_some() {
            return Err(usage());
        }
        *slot = Some(PathBuf::from(value));
    }
    tr_harness::parity::verify_full_vanilla(
        world.as_deref().ok_or_else(usage)?,
        catalog.as_deref().ok_or_else(usage)?,
        recipes.as_deref().ok_or_else(usage)?,
        content.as_deref(),
        io::stdout().lock(),
    )
}

fn roundtrip(input: PathBuf, output: Option<PathBuf>) -> io::Result<()> {
    let bytes = fs::read(&input)?;
    let world = World::decode(&bytes)?;
    print!("{}", summary(&world, bytes.len()));
    let mut encoded = world.encode()?;
    if let Some(path) = output {
        if path.exists() && path.canonicalize()? == input.canonicalize()? {
            return Err(io::Error::other("input and output must be distinct"));
        }
        fs::write(&path, &encoded)?;
        encoded = fs::read(&path)?;
    }
    let difference = first_difference(&bytes, &encoded, &world.offsets);
    if let Some(diff) = &difference {
        eprintln!("{diff}");
    } else {
        println!("Byte-for-byte identical ({} bytes)", bytes.len());
    }
    let reparsed = World::decode(&encoded)?;
    if world != reparsed {
        return Err(io::Error::other("structural comparison failed"));
    }
    println!("Reparsed world is structurally identical");
    if difference.is_some() {
        return Err(io::Error::other("byte comparison failed"));
    }
    Ok(())
}

fn verify_session(world: PathBuf, catalog: PathBuf, recipes: PathBuf) -> io::Result<()> {
    let report = tr_harness::parity::verify_session(
        &World::decode(&fs::read(world)?)?,
        &fs::read(catalog)?,
        &fs::read(recipes)?,
    )?;
    print!("{report}");
    Ok(())
}

fn verify_live_tiles(endpoint: OsString, path: PathBuf) -> io::Result<()> {
    let endpoint = endpoint
        .to_str()
        .ok_or_else(|| io::Error::other("invalid server address"))?;
    let world = World::decode(&fs::read(path)?)?;
    let report = tr_harness::parity::verify_live_tiles(endpoint, &world)?;
    print!("{report}");
    Ok(())
}

fn run(mut args: impl Iterator<Item = OsString>) -> io::Result<()> {
    let command = args.next();
    if command
        .as_ref()
        .is_some_and(|cmd| cmd == "verify-full-vanilla")
    {
        return full_vanilla(args);
    }
    match (command, args.next(), args.next(), args.next()) {
        (Some(cmd), Some(world), Some(catalog), Some(recipes))
            if cmd == "verify-session" && args.next().is_none() =>
        {
            verify_session(world.into(), catalog.into(), recipes.into())
        }
        (Some(cmd), Some(endpoint), Some(path), None) if cmd == "verify-live-tiles" => {
            verify_live_tiles(endpoint, path.into())
        }
        (Some(cmd), Some(input), output, None) if cmd == "format-roundtrip" => {
            roundtrip(input.into(), output.map(PathBuf::from))
        }
        (Some(cmd), Some(input), None, None)
            if cmd == "verify-catalog" || cmd == "verify-recipes" =>
        {
            fs::read(input).and_then(|bytes| {
                let report = if cmd == "verify-recipes" {
                    tr_harness::sim::verify_recipes(&bytes)?
                } else {
                    tr_harness::sim::verify_catalog(&bytes)?
                };
                print!("{report}");
                Ok(())
            })
        }
        (Some(cmd), Some(endpoint), None, None) if cmd == "protocol-probe" => endpoint
            .to_str()
            .ok_or_else(|| io::Error::other("invalid server address"))
            .and_then(tr_harness::protocol::probe),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "Usage: tr-harness format-roundtrip <wld_path> [out_path]\n       tr-harness protocol-probe <host:port>\n       tr-harness verify-catalog <trcat_path>\n       tr-harness verify-recipes <trrec_path>\n       tr-harness verify-session <wld_path> <trcat_path> <trrec_path>\n       tr-harness verify-live-tiles <host:port> <wld_path>\n       {FULL_USAGE}"
            ),
        )),
    }
}

fn main() -> ExitCode {
    match run(env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tr-harness: {e}");
            ExitCode::FAILURE
        }
    }
}
