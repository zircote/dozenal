//! The program of the template itself, with sample values. The tests of this crate start it.

use std::process::ExitCode;

use mcpref_server::App;

fn main() -> ExitCode {
    let description = "A server made from the MCP reference template";
    App::new(
        "com.example",
        "mcpref",
        description,
        env!("CARGO_PKG_VERSION"),
    )
    .main()
}
