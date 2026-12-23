//! Desktop entry point. Shared application logic belongs in the library.

use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!(
        "tr-app: desktop startup for {} is not implemented yet",
        tr_app::platform::VERSION
    );
    ExitCode::FAILURE
}
