//! Local differential checks. No implicit fixture or server access.
use std::{env, fs, io, path::PathBuf, process::ExitCode};
use tr_format::world::World;
use tr_harness::format::{first_difference, summary};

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

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let result = match (args.next(), args.next(), args.next(), args.next()) {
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
        _ => {
            eprintln!(
                "Usage: tr-harness format-roundtrip <wld_path> [out_path]\n       tr-harness protocol-probe <host:port>\n       tr-harness verify-catalog <trcat_path>\n       tr-harness verify-recipes <trrec_path>"
            );
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tr-harness: {e}");
            ExitCode::FAILURE
        }
    }
}
