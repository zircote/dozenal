//! The program over HTTP, with whatever features are built in.

#[cfg(test)]
mod http {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Child, ChildStderr, Command, Stdio};

    use serde_json::{Value, json};

    const ANY: &str = "127.0.0.1:0";

    // only: input
    /// Written once, because another test could read it at the same time.
    static KEY: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| {
        let key = concat!(env!("CARGO_TARGET_TMPDIR"), "/key-http");
        std::fs::write(key, "a".repeat(32)).unwrap();
        key
    });
    // end: input

    /// The program at this address. Port 0 stands for any free one.
    fn program(address: &str, more: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        command
            .args(["http", "--listen", address])
            .args(more)
            .stderr(Stdio::piped());
        // only: server-card
        if cfg!(feature = "server-card") && !more.contains(&"--public-url") {
            command.args(["--public-url", "http://localhost:8080/mcp"]);
        }
        // end: server-card
        // only: input
        if cfg!(feature = "input") {
            command.args(["--state-key-file", *KEY]);
        }
        // end: input
        command
    }

    fn event(log: &mut BufReader<ChildStderr>) -> Value {
        let mut line = String::new();
        log.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn start() -> (Child, BufReader<ChildStderr>, u16) {
        let mut child = program(ANY, &[]).spawn().unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap());
        assert_eq!(event(&mut log)["event"], "server_started");
        let listening = event(&mut log);
        assert_eq!(listening["event"], "http_listening");
        let port = listening["port"].as_u64().unwrap();
        (child, log, port.try_into().unwrap())
    }

    fn send(port: u16, text: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn only_this_computer_is_served_unless_an_option_says_otherwise() {
        let mut help = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        let output = help.args(["http", "--help"]).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let (_, listen) = text.split_once("--listen <ADDRESS>").expect(&text);
        let (listen, _) = listen.split_once("\n  --").unwrap_or((listen, ""));
        let default = listen.split_once("[default: ").expect(listen).1;
        assert!(default.starts_with("127.0.0.1:"), "{default}");
    }

    #[test]
    fn a_client_is_served_until_the_system_stops_the_program() {
        let (mut child, mut log, port) = start();
        let body =
            json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {"_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            }}})
            .to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2026-07-28\r\n\
             Mcp-Method: server/discover\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let answer = send(port, &request);
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        assert_eq!(event(&mut log)["event"], "request_finished");

        let probe = "GET /readyz HTTP/1.1\r\nHost: 10.0.0.1\r\nConnection: close\r\n\r\n";
        assert!(send(port, probe).starts_with("HTTP/1.1 200 "));
        let lost = "GET /secret-path HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
        assert!(send(port, lost).starts_with("HTTP/1.1 404 "));
        let refused = event(&mut log);
        assert_eq!(refused["event"], "http_refused");
        assert_eq!(refused["status"], 404);
        assert!(!refused.to_string().contains("secret-path"));

        let id = child.id().to_string();
        assert!(Command::new("kill").arg(id).status().unwrap().success());
        assert_eq!(child.wait().unwrap().code(), Some(0));
        assert_eq!(event(&mut log)["event"], "server_stopped");
    }

    #[test]
    fn a_start_that_is_not_safe_or_not_possible_says_what_to_do() {
        let (mut first, _log, port) = start();
        let taken = format!("127.0.0.1:{port}");
        let public = ["--public-url", "https://mcp.example.com/mcp"];
        let plain = ["--allow-host", "inside", "--allow-no-authorization"];
        let cases: [(&str, &[&str], i32, &str); 4] = [
            (ANY, &public, 2, "#authorization-missing"),
            (ANY, &plain, 2, "#https-missing"),
            (ANY, &["--allow-origin", "example.com"], 2, "#usage-invalid"),
            (&taken, &[], 5, "#address-unusable"),
        ];
        for (address, more, code, kind) in cases {
            let output = program(address, more).output().unwrap();
            let text = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(code), "{text}");
            assert!(text.contains(kind), "{text}");
        }
        first.kill().unwrap();
        first.wait().unwrap();
    }
}
