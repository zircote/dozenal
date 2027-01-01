//! The events in the program itself.

#[cfg(test)]
mod events {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use serde_json::{Value, json};

    #[test]
    fn the_program_offers_the_events() {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--max-event-streams", "1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let ask = |id: u32, method: &str| {
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            }}})
        };
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{}", ask(1, "server/discover")).unwrap();
        writeln!(input, "{}", ask(2, "events/list")).unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let answers = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let mut answers: Vec<Value> = answers.collect();
        answers.sort_by_key(|one| one["id"].as_u64());
        let extensions = &answers[0]["result"]["capabilities"]["extensions"];
        assert_eq!(extensions["io.modelcontextprotocol/events"], json!({}));
        assert!(answers[1]["result"]["events"].is_array(), "{text}");
    }
}
