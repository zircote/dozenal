//! The program says that it has pages.

#[cfg(test)]
mod apps {
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[test]
    fn the_program_offers_pages() {
        let mut program = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg("stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let request = r#"{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}}}"#;
        let mut input = program.stdin.take().unwrap();
        writeln!(input, "{request}").unwrap();
        drop(input);
        let output = program.wait_with_output().unwrap();
        let answer = String::from_utf8(output.stdout).unwrap();
        assert!(
            answer.contains(r#""io.modelcontextprotocol/ui":{}"#),
            "{answer}"
        );
    }
}
