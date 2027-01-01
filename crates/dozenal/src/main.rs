//! Reads the command line, runs the server, and reports why it stopped.

use std::process::ExitCode;

fn main() -> ExitCode {
    dozenal::app().main()
}
