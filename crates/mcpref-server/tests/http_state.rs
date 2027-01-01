//! What HTTP needs from the questions to the user and from the subscriptions.

#[cfg(test)]
mod http_state {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Command, Stdio};

    use serde_json::{Value, json};

    fn program() -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        command.args(["http", "--listen", "127.0.0.1:0"]);
        command.stderr(Stdio::piped());
        // only: server-card
        if cfg!(feature = "server-card") {
            command.args(["--public-url", "http://localhost:8080/mcp"]);
        }
        // end: server-card
        command
    }

    #[test]
    fn every_copy_of_the_server_has_to_have_the_same_key() {
        let output = program().output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("#state-key-missing"), "{text}");
    }

    #[test]
    fn a_subscription_ends_with_a_result_when_the_server_stops() {
        let key = concat!(env!("CARGO_TARGET_TMPDIR"), "/key-http-state");
        std::fs::write(key, "a".repeat(32)).unwrap();
        let mut child = program().args(["--state-key-file", key]).spawn().unwrap();
        let log = BufReader::new(child.stderr.take().unwrap());
        let mut events = log
            .lines()
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
        let listening = events.find(|one| one["event"] == "http_listening");
        let port = listening.unwrap()["port"].as_u64().unwrap();

        let params = json!({
            "notifications": {"toolsListChanged": true},
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            },
        });
        let method = "subscriptions/listen";
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let body = body.to_string();
        let port = u16::try_from(port).unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2026-07-28\r\n\
             Mcp-Method: {method}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut answer = BufReader::new(stream);
        let mut text = String::new();
        while !text.contains("notifications/subscriptions/acknowledged") {
            assert_ne!(answer.read_line(&mut text).unwrap(), 0, "{text}");
        }
        let id = child.id().to_string();
        assert!(Command::new("kill").arg(id).status().unwrap().success());
        let mut rest = String::new();
        answer.read_to_string(&mut rest).unwrap();
        let goodbye = rest.find("notifications/cancelled").expect(&rest);
        let result = rest.find(r#""id":1,"result""#).expect(&rest);
        assert!(goodbye < result, "{rest}");
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }
}
