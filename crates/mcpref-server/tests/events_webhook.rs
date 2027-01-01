//! When the program offers webhooks.

#[cfg(test)]
mod events_webhook {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use mcpref_server::App;
    use mcpref_server::features::events_webhook::delivery;
    use serde_json::{Value, json};

    fn command() -> clap::Command {
        App::new("com.example", "mcpref", "A sample", "1.0.0").command()
    }

    fn is_offered(options: &[&str]) -> bool {
        let all = std::iter::once(&"mcpref").chain(options);
        let matches = command().try_get_matches_from(all).unwrap();
        let (_, chosen) = matches.subcommand().unwrap();
        delivery(chosen).unwrap().is_some()
    }

    #[test]
    fn webhooks_need_authorization() {
        let url = ["http", "--public-url", "https://mcp.example.com/mcp"];
        let issuer = ["--issuer", "https://login.example.com"];
        assert!(is_offered(&[&url[..], &issuer].concat()));
        assert!(!is_offered(&url));
        assert!(!is_offered(&["http"]));
        assert!(!is_offered(&["stdio"]));
    }

    #[test]
    fn a_host_to_trust_has_no_path() {
        let trust = |host| {
            let all = ["mcpref", "stdio", "--trust-webhook-host", host];
            command().try_get_matches_from(all).is_ok()
        };
        assert!(trust("https://hooks.example.com"));
        assert!(!trust("https://hooks.example.com/a"));
    }

    #[test]
    fn nobody_can_subscribe_over_standard_input() {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg("stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for (id, method) in ["events/subscribe", "events/unsubscribe"]
            .iter()
            .enumerate()
        {
            let params = json!({
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                    "io.modelcontextprotocol/clientCapabilities": {},
                },
                "name": "rain.fell",
            });
            let ask = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(input, "{ask}").unwrap();
        }
        drop(input);
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let answers = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let codes: Vec<Value> = answers
            .map(|one: Value| one["error"]["code"].clone())
            .collect();
        assert_eq!(codes, [-32024, -32024], "{text}");
    }
}
