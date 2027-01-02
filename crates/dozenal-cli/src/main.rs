//! Entry point for the `doz` duodecimal command-line utility.

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    match dozenal_cli::run(env::args().skip(1), &mut stdin, &mut stdout) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            let _ = writeln!(io::stderr(), "error: {msg}");
            ExitCode::FAILURE
        },
    }
}
