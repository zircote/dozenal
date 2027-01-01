//! Subscriptions beside tool calls, in the program itself.

#[cfg(test)]
mod subscriptions {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use serde_json::{Value, json};

    fn request(id: u32, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
    }

    /// The input ends while both subscriptions are open.
    #[test]
    fn a_subscription_does_not_count_towards_the_limit_on_calls_and_ends_with_the_input() {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--max-calls", "1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let listen = json!({"notifications": {"toolsListChanged": true}});
        let call = json!({"name": "mcpref_list_notes", "arguments": {}});
        for line in [
            request(1, "subscriptions/listen", listen.clone()),
            request(2, "subscriptions/listen", listen),
            request(3, "tools/call", call),
        ] {
            writeln!(input, "{line}").unwrap();
        }
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        let text = String::from_utf8(output.stdout).unwrap();
        let said = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let (mut answers, notices): (Vec<Value>, Vec<Value>) =
            said.partition(|one: &Value| one["id"].is_u64());
        answers.sort_by_key(|one| one["id"].as_u64());
        let ids: Vec<_> = answers.iter().map(|one| &one["id"]).collect();
        assert_eq!(ids, [1, 2, 3], "{text}");
        assert_eq!(answers[2]["result"]["isError"], false, "{text}");
        for (id, answer) in (1..).zip(&answers[..2]) {
            assert_eq!(answer["result"]["resultType"], "complete", "{text}");
            let goodbye = |one: &&Value| {
                one["method"] == "notifications/cancelled" && one["params"]["requestId"] == id
            };
            assert_eq!(notices.iter().filter(goodbye).count(), 1, "{text}");
        }
    }
}
