//! CLI entry point for local server comparisons and golden fixture replay.
//! This stub does not start a server or report a successful comparison.

use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!(
        "tr-harness: differential verification for {} is not implemented yet",
        tr_core::VERSION
    );
    ExitCode::FAILURE
}
