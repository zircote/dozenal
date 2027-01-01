//! The name that this program shows to people and to clients.

#[cfg(test)]
mod program {
    use std::io::Write;
    use std::process::{Command, Stdio};

    /// Starts the program, gives it the input, and returns what it wrote to standard output.
    fn run(arguments: &[&str], input: &str) -> String {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dozenal"))
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // The program may have stopped already, which its output shows.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn the_version_and_the_help_show_this_project() {
        let app = dozenal::app();
        let version = run(&["--version"], "");
        assert_eq!(version, format!("{} {}\n", app.name(), app.version()));
        let help = run(&["--help"], "");
        assert_eq!(help.lines().next(), Some(app.description()));
    }

    #[cfg(feature = "stdio")]
    #[test]
    fn a_client_learns_the_name_of_this_project() {
        let app = dozenal::app();
        let ask = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        }}});
        let answer = run(&["stdio", "--log-level", "off"], &format!("{ask}\n"));
        let answer: serde_json::Value = serde_json::from_str(answer.trim()).unwrap();
        let shown = &answer["result"]["_meta"]["io.modelcontextprotocol/serverInfo"];
        let name = format!("{}/{}", app.namespace(), app.name());
        assert_eq!(shown["name"], name.as_str(), "{answer}");
        assert_eq!(shown["version"], app.version());
        assert_eq!(shown["description"], app.description());
    }
}
