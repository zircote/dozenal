//! The traces and the metrics of the running program, and that no signal holds private text.

#[cfg(test)]
mod telemetry {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};

    /// It is in every place that a client, a person, or a document can fill.
    const PRIVATE: &str = "Zq7private";
    const TRACE: &str = "0af7651916cd43dd8448eb211c80319c";
    const STEP: &str = "b7ad6b7169203331";

    /// Reads one request to the end of its body, keeps it, and then answers.
    fn take(mut stream: TcpStream, keep: impl FnOnce(Vec<u8>)) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert!(reader.read_line(&mut head).unwrap() > 0, "{head}");
        }
        let head = head.to_lowercase();
        let length = head.split("content-length: ").nth(1).unwrap();
        let length = length.lines().next().unwrap().parse().unwrap();
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        keep(body);
        let answer = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(answer.as_bytes()).unwrap();
    }

    /// A collector that keeps what it gets, and its address.
    fn collector() -> (String, Arc<Mutex<Vec<u8>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let kept = Arc::new(Mutex::new(Vec::new()));
        let all = Arc::clone(&kept);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                take(stream.unwrap(), |body| all.lock().unwrap().extend(body));
            }
        });
        (format!("http://127.0.0.1:{port}/v1/traces"), kept)
    }

    fn program(name: &str, more: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        command
            .args(["http", "--listen", "127.0.0.1:0", "--log-level", "debug"])
            .args(more)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // only: server-card
        if cfg!(feature = "server-card") && !more.contains(&"--public-url") {
            command.args(["--public-url", "http://localhost:8080/mcp"]);
        }
        // end: server-card
        // only: input
        if cfg!(feature = "input") {
            let key = format!("{}/key-{name}", env!("CARGO_TARGET_TMPDIR"));
            std::fs::write(&key, "a".repeat(32)).unwrap();
            command.args(["--state-key-file", &key]);
        }
        // end: input
        command
    }

    /// The running program. It keeps its whole log.
    struct Running {
        child: Child,
        log: BufReader<std::process::ChildStderr>,
        text: String,
    }

    impl Running {
        fn start(mut command: Command) -> Self {
            let mut child = command.spawn().unwrap();
            let log = BufReader::new(child.stderr.take().unwrap());
            let text = String::new();
            Self { child, log, text }
        }

        /// The port in the next event of this name.
        fn port(&mut self, event: &str) -> u16 {
            let name = format!("\"event\":\"{event}\"");
            let mut line = String::new();
            while !line.contains(&name) {
                line.clear();
                assert!(self.log.read_line(&mut line).unwrap() > 0, "{}", self.text);
                self.text.push_str(&line);
            }
            let line: Value = serde_json::from_str(&line).unwrap();
            line["port"].as_u64().unwrap().try_into().unwrap()
        }

        /// Waits until it ends by itself with this code, and gives back what it wrote.
        fn refuses(mut self, code: i32) -> String {
            while self.log.read_line(&mut self.text).unwrap() > 0 {
                assert!(!self.text.contains("http_listening"), "it started");
            }
            assert_eq!(
                self.child.wait().unwrap().code(),
                Some(code),
                "{}",
                self.text
            );
            std::mem::take(&mut self.text)
        }

        /// Asks it to stop, and gives back its whole log.
        fn stop(mut self) -> String {
            let id = self.child.id().to_string();
            assert!(Command::new("kill").arg(id).status().unwrap().success());
            self.log.read_to_string(&mut self.text).unwrap();
            assert_eq!(self.child.wait().unwrap().code(), Some(0));
            std::mem::take(&mut self.text)
        }
    }

    impl Drop for Running {
        /// A test that fails leaves no program behind.
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn send(port: u16, text: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// Sends one request that holds the private text wherever it can.
    fn ask(port: u16, method: &str, name: &str, mut params: Value) -> String {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": PRIVATE, "version": PRIVATE},
            "io.modelcontextprotocol/clientCapabilities": {},
            "traceparent": format!("00-{TRACE}-{STEP}-00"),
            "tracestate": format!("vendor={PRIVATE}"),
            "baggage": format!("user={PRIVATE}"),
        });
        let body = json!({"jsonrpc": "2.0", "id": PRIVATE, "method": method, "params": params});
        let body = body.to_string();
        let length = body.len();
        send(
            port,
            &format!(
                "POST /mcp?{PRIVATE} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                 Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
                 MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: {method}\r\nMcp-Name: {name}\r\n\
                 Authorization: Bearer {PRIVATE}\r\ntracestate: a={PRIVATE}\r\n\
                 User-Agent: {PRIVATE}\r\nContent-Length: {length}\r\n\r\n{body}"
            ),
        )
    }

    fn metrics(port: u16, host: &str) -> String {
        let ask = format!("GET /metrics HTTP/1.1\r\nHost: {host}\r\n\r\n");
        send(port, &ask)
    }

    fn holds(all: &[u8], part: &[u8]) -> bool {
        all.windows(part.len()).any(|found| found == part)
    }

    fn bytes(digits: &str) -> Vec<u8> {
        let number = u128::from_str_radix(digits, 16).unwrap();
        number.to_be_bytes()[16 - digits.len() / 2..].to_vec()
    }

    #[test]
    fn no_signal_holds_private_text() {
        let folder = concat!(env!("CARGO_TARGET_TMPDIR"), "/telemetry");
        std::fs::create_dir_all(format!("{folder}/resources")).unwrap();
        let file = format!("{folder}/resources/{PRIVATE}.txt");
        std::fs::write(file, PRIVATE).unwrap();
        let (address, traces) = collector();
        let options = ["--content", folder, "--trace-export", &address];
        let audit = format!("{folder}-audit.log");
        let more = [
            "--metrics",
            "127.0.0.1:0",
            "--allow-writes",
            "--audit-file",
            &audit,
        ];
        let options = [&options[..], &more].concat();
        let mut server = Running::start(program("private", &options));
        let shown = server.port("metrics_listening");
        let port = server.port("http_listening");

        let arguments = json!({"name": "mcpref_save_note", "arguments": {"text": PRIVATE}});
        let answer = ask(port, "tools/call", "mcpref_save_note", arguments);
        assert!(answer.contains("\"isError\":false"), "{answer}");
        let wrong = json!({"name": "mcpref_save_note", "arguments": {PRIVATE: PRIVATE}});
        let answer = ask(port, "tools/call", "mcpref_save_note", wrong);
        assert!(answer.contains(PRIVATE), "{answer}");
        let unknown = json!({"name": PRIVATE});
        assert!(ask(port, "tools/call", PRIVATE, unknown).contains(PRIVATE));
        let list = ask(port, "resources/list", "", json!({}));
        let uri = list.split("\"uri\":\"").nth(1).unwrap();
        let uri = uri.split('"').next().unwrap();
        let read = ask(port, "resources/read", uri, json!({"uri": uri}));
        assert!(read.contains("\"text\":\"Zq7private\""), "{read}");
        ask(port, PRIVATE, "", json!({}));
        send(
            port,
            &format!("GET /{PRIVATE} HTTP/1.1\r\nHost: {PRIVATE}\r\nConnection: close\r\n\r\n"),
        );

        let counted = metrics(shown, "localhost");
        assert!(metrics(shown, PRIVATE).starts_with("HTTP/1.1 403 "));
        for here in ["127.0.0.2:9464", "[::1]", "[::ffff:127.0.0.1]", "LOCALHOST"] {
            assert!(metrics(shown, here).starts_with("HTTP/1.1 200 "), "{here}");
        }
        let log = server.stop();
        let traces = traces.lock().unwrap().clone();

        // Each signal shows the call, so an empty one cannot pass.
        assert!(log.contains("\"subject\":\"mcpref_save_note\""), "{log}");
        let line = r#"mcpref_tool_calls_total{tool="mcpref_save_note",outcome="ok"} 1"#;
        assert!(counted.contains(line), "{counted}");
        assert!(
            counted.contains(r#"mcpref_requests_total{method="resources/read",outcome="ok"} 1"#)
        );
        assert!(
            counted.contains(r#"event="metrics_listening""#),
            "{counted}"
        );
        assert!(holds(&traces, b"tools/call mcpref_save_note"));
        // The trace is the client's, although the client did not record it.
        assert!(holds(&traces, &bytes(TRACE)) && holds(&traces, &bytes(STEP)));
        // The log leaves the trace out.
        assert!(!log.contains(TRACE) && !log.contains(STEP), "{log}");

        assert!(!log.contains(PRIVATE), "{log}");
        assert!(!counted.contains(PRIVATE), "{counted}");
        assert!(!holds(&traces, PRIVATE.as_bytes()));
    }

    #[test]
    fn a_trace_says_that_a_tool_failed_and_uses_no_proxy_on_this_computer() {
        for (text, fails) in [("A note", false), (" ", true)] {
            let (address, traces) = collector();
            let audit = concat!(env!("CARGO_TARGET_TMPDIR"), "/telemetry-failed.log");
            let options = ["--trace-export", &address, "--allow-writes"];
            let options = [&options[..], &["--audit-file", audit]].concat();
            let mut command = program("failed", &options);
            for name in ["ALL_PROXY", "HTTP_PROXY", "http_proxy"] {
                command.env(name, "http://127.0.0.1:1");
            }
            let mut server = Running::start(command);
            let port = server.port("http_listening");
            let call = json!({"name": "mcpref_save_note", "arguments": {"text": text}});
            ask(port, "tools/call", "mcpref_save_note", call);
            server.stop();
            let traces = traces.lock().unwrap();
            assert!(holds(&traces, b"tools/call mcpref_save_note"));
            assert_eq!(holds(&traces, b"error.type"), fails);
        }
    }

    #[test]
    fn nothing_leaves_the_program_until_an_option_says_so() {
        let (address, traces) = collector();
        let mut command = program("silent", &[]);
        command
            .env("OTEL_EXPORTER_OTLP_ENDPOINT", &address)
            .env("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", &address);
        let mut server = Running::start(command);
        let port = server.port("http_listening");
        ask(port, "tools/list", "", json!({}));
        let log = server.stop();
        assert!(log.contains("request_finished"), "{log}");
        assert!(!log.contains("metrics_listening"), "{log}");
        assert!(traces.lock().unwrap().is_empty());
    }

    #[test]
    fn a_collector_that_is_away_does_not_stop_the_server() {
        let gone = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1/traces", gone.local_addr().unwrap());
        drop(gone);
        let mut server = Running::start(program("away", &["--trace-export", &address]));
        let port = server.port("http_listening");
        let answer = ask(port, "tools/list", "", json!({}));
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        let log = server.stop();
        assert!(log.contains("traces_lost"), "{log}");
    }

    #[test]
    fn a_setting_that_is_not_safe_or_not_possible_says_what_to_do() {
        let used = TcpListener::bind("127.0.0.1:0").unwrap();
        let taken = used.local_addr().unwrap().to_string();
        for (options, code, kind) in [
            (["--metrics", "0.0.0.0:0"], 2, "#metrics-open"),
            (["--metrics", "[::ffff:0.0.0.0]:0"], 2, "#metrics-open"),
            (["--metrics", &taken], 5, "#address-unusable"),
            (["--trace-export", "127.0.0.1:4318"], 2, "#usage-invalid"),
            (
                ["--trace-export", "http://127.0.0.1:4318"],
                2,
                "#usage-invalid",
            ),
            (
                ["--trace-export", "http://a@b/v1/traces"],
                2,
                "#usage-invalid",
            ),
        ] {
            let text = Running::start(program("wrong", &options)).refuses(code);
            assert!(text.contains(kind), "{text}");
        }
    }

    #[test]
    fn a_credential_for_the_collector_needs_encryption() {
        let options = ["--trace-export", "http://collector.example:4318/v1/traces"];
        for name in [
            "OTEL_EXPORTER_OTLP_HEADERS",
            "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
        ] {
            let mut command = program("exposed", &options);
            command.env(name, format!("authorization={PRIVATE}"));
            let text = Running::start(command).refuses(2);
            assert!(text.contains("#traces-invalid"), "{text}");
            assert!(!text.contains(PRIVATE), "{text}");
        }
        let mut command = program("exposed", &options);
        command.env("OTEL_EXPORTER_OTLP_HEADERS", "");
        let mut server = Running::start(command);
        server.port("http_listening");
        server.stop();
    }

    #[test]
    fn the_metrics_count_what_happens_at_the_start() {
        let folder = concat!(env!("CARGO_TARGET_TMPDIR"), "/telemetry-bad");
        std::fs::create_dir_all(format!("{folder}/unknown")).unwrap();
        let options = ["--content", folder, "--skip-bad-content"];
        let options = [&options[..], &["--metrics", "127.0.0.1:0"]].concat();
        let mut server = Running::start(program("early", &options));
        let port = server.port("metrics_listening");
        server.port("http_listening");
        let counted = metrics(port, "localhost");
        assert!(counted.contains(r#"event="content_skipped""#), "{counted}");
        server.stop();
    }

    #[test]
    fn an_option_opens_the_metrics() {
        let options = ["--metrics", "0.0.0.0:0", "--allow-open-metrics"];
        let mut server = Running::start(program("open", &options));
        let port = server.port("metrics_listening");
        // Whoever collects them uses a name that this server does not know.
        assert!(metrics(port, "server.example").starts_with("HTTP/1.1 200 "));
        server.port("http_listening");
        server.stop();
    }
}
