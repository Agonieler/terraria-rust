//! Prepare a user's legally owned 1.4.6.2 Content/ tree into the ignored .local/ cache.
//! This stub performs no extraction and leaves the source and cache untouched.

use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!(
        "tr-prepare: asset preparation for {} is not implemented yet. No .local/{} written.",
        tr_core::VERSION,
        tr_assets::manifest::FILE_NAME
    );
    ExitCode::FAILURE
}
