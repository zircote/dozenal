//! Entry point for the `doz` duodecimal command-line utility.

use std::env;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    match dozenal_cli::run(env::args().skip(1), &mut stdin, &mut stdout) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            let mut stderr = io::stderr().lock();
            if stderr.is_terminal() {
                let _ = writeln!(stderr, "{problem}");
            } else if let Ok(json) = serde_json::to_string(&problem) {
                let _ = writeln!(stderr, "{json}");
            } else {
                let _ = writeln!(stderr, "{problem}");
            }
            ExitCode::from(problem.exit_code)
        },
    }
}
