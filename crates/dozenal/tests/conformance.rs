//! End-to-end MCP 2026-07-28 conformance checks against the compiled `dozenal` binary over both
//! `stdio` and Streamable HTTP (`http`).

#[cfg(test)]
mod conformance {
    use std::fmt::Write as _;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Child, ChildStderr, Command, Stdio};

    use serde_json::{Value, json};

    const PROTOCOL: &str = "2026-07-28";

    const EXPECTED_TOOLS: [&str; 5] = [
        "dozenal_calculate",
        "dozenal_convert_number",
        "dozenal_convert_units",
        "dozenal_pitch_class",
        "dozenal_translate_text",
    ];

    fn meta(version: &str) -> Value {
        json!({
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientInfo": { "name": "dozenal-conformance", "version": "1.0.0" },
            "io.modelcontextprotocol/clientCapabilities": {},
        })
    }

    fn request(id: u32, method: &str, mut params: Value) -> Value {
        params["_meta"] = meta(PROTOCOL);
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    fn run_stdio(requests: &[Value]) -> Vec<Value> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dozenal"))
            .args(["stdio", "--log-level", "off"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for item in requests {
            writeln!(stdin, "{item}").unwrap();
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "stdio exited non-zero: {log}"
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn by_id(responses: &[Value], id: u32) -> &Value {
        let found = responses.iter().find(|item| item["id"] == id);
        assert!(
            found.is_some(),
            "missing response for id {id}: {responses:?}"
        );
        found.unwrap()
    }

    fn assert_discover(result: &Value) {
        assert_eq!(result["resultType"], "complete");
        assert_eq!(result["supportedVersions"], json!([PROTOCOL]));
        assert!(result["capabilities"]["tools"].is_object());
        assert!(result["capabilities"]["resources"].is_null());
        assert!(result["capabilities"]["prompts"].is_null());
        assert!(result["ttlMs"].as_u64().is_some_and(|ttl| ttl > 0));
        assert_eq!(result["cacheScope"], "private");
        let info = &result["_meta"]["io.modelcontextprotocol/serverInfo"];
        assert_eq!(info["name"], "com.zircote/dozenal");
        assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
    }

    fn assert_tools_list(result: &Value) {
        let tools = result["tools"].as_array().unwrap();
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, EXPECTED_TOOLS);
        assert!(result["ttlMs"].as_u64().is_some_and(|ttl| ttl > 0));
        assert_eq!(result["cacheScope"], "private");
        for tool in tools {
            assert!(
                tool["outputSchema"].is_object(),
                "missing outputSchema for {}",
                tool["name"]
            );
            let hints = &tool["annotations"];
            assert_eq!(hints["readOnlyHint"], json!(true));
            assert_eq!(hints["destructiveHint"], json!(false));
            assert_eq!(hints["idempotentHint"], json!(true));
            assert_eq!(hints["openWorldHint"], json!(false));
        }
    }

    fn call_tool(id: u32, name: &str, arguments: &Value) -> Value {
        request(
            id,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
    }

    #[test]
    fn stdio_conformance_covers_discovery_tools_calls_and_protocol_refusals() {
        let batch = vec![
            request(1, "server/discover", json!({})),
            request(2, "tools/list", json!({})),
            call_tool(3, "dozenal_convert_number", &json!({ "value": "35" })),
            call_tool(
                4,
                "dozenal_translate_text",
                &json!({ "text": "thirty-five and 47" }),
            ),
            call_tool(5, "dozenal_calculate", &json!({ "expression": "2Ɛ + 1" })),
            call_tool(
                6,
                "dozenal_convert_units",
                &json!({ "mode": "feet-inches-to-dozenal", "feet": 5, "inches": "11" }),
            ),
            call_tool(
                7,
                "dozenal_pitch_class",
                &json!({ "pitches": ["C", "E", "G", "Bb"] }),
            ),
            // Legacy and removed protocol methods must be rejected.
            json!({
                "jsonrpc": "2.0",
                "id": 8,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "legacy", "version": "1.0.0" },
                }
            }),
            request(9, "ping", json!({})),
            request(10, "resources/list", json!({})),
            request(11, "prompts/list", json!({})),
            // Missing required _meta must fail with Invalid params (-32602).
            json!({ "jsonrpc": "2.0", "id": 12, "method": "tools/list", "params": {} }),
            // Unknown tool and unknown tool argument must fail cleanly.
            call_tool(13, "dozenal_missing_tool", &json!({})),
            call_tool(
                14,
                "dozenal_convert_number",
                &json!({ "value": "35", "unknown_field": true }),
            ),
            // Additional unit modes and domain ToolError responses.
            call_tool(
                15,
                "dozenal_convert_units",
                &json!({ "mode": "unit", "value": 1.0, "from_unit": "in", "to_unit": "pt" }),
            ),
            call_tool(
                16,
                "dozenal_convert_units",
                &json!({ "mode": "dozenal-to-feet-inches", "dozenal_feet": "5;ᘔ6" }),
            ),
            call_tool(17, "dozenal_calculate", &json!({ "expression": "10 / 0" })),
            call_tool(
                18,
                "dozenal_pitch_class",
                &json!({ "pitches": ["C", "E", "G"], "transpose": 12 }),
            ),
        ];

        let answers = run_stdio(&batch);
        assert_eq!(answers.len(), batch.len());

        assert_discover(&by_id(&answers, 1)["result"]);
        assert_tools_list(&by_id(&answers, 2)["result"]);

        let num = &by_id(&answers, 3)["result"]["structuredContent"];
        assert_eq!(num["conversion"]["exact"], "2Ɛ");
        assert_eq!(num["words"], "twenty-elv");

        let blob = &by_id(&answers, 4)["result"]["structuredContent"];
        assert_eq!(blob["translated"], "twenty-elv and 3Ɛ");

        let calc = &by_id(&answers, 5)["result"]["structuredContent"];
        assert_eq!(calc["exact"], "30");
        assert_eq!(calc["decimal"], "36");

        let units = &by_id(&answers, 6)["result"]["structuredContent"];
        assert_eq!(units["feet_inches"]["dozenal_feet"], "5;Ɛ");

        let pitch = &by_id(&answers, 7)["result"]["structuredContent"];
        assert_eq!(pitch["glyphs"], json!(["0", "4", "7", "ᘔ"]));

        // Unsupported legacy initialize returns -32022 listing supported 2026-07-28.
        let init_err = &by_id(&answers, 8)["error"];
        assert_eq!(init_err["code"], -32022);
        assert_eq!(init_err["data"]["requested"], "2025-11-25");
        assert_eq!(init_err["data"]["supported"], json!([PROTOCOL]));

        // Removed and unenabled methods return -32601 Method not found.
        assert_eq!(by_id(&answers, 9)["error"]["code"], -32601);
        assert_eq!(by_id(&answers, 10)["error"]["code"], -32601);
        assert_eq!(by_id(&answers, 11)["error"]["code"], -32601);

        // Missing _meta returns -32602 Invalid params.
        assert_eq!(by_id(&answers, 12)["error"]["code"], -32602);

        // Unknown tool returns -32602 Invalid params.
        assert_eq!(by_id(&answers, 13)["error"]["code"], -32602);

        // Unknown argument returns isError: true naming the unknown argument.
        let bad_arg = &by_id(&answers, 14)["result"];
        assert_eq!(bad_arg["isError"], json!(true));
        assert!(bad_arg.to_string().contains("unknown_field"), "{bad_arg}");

        // Additional unit modes return expected structured output.
        assert_eq!(
            by_id(&answers, 15)["result"]["structuredContent"]["unit_conversion"]["dozenal_value"],
            "60"
        );
        assert_eq!(
            by_id(&answers, 16)["result"]["structuredContent"]["feet_inches"]["inches_decimal"],
            "10.5"
        );

        // Domain errors return isError: true rather than JSON-RPC protocol errors.
        assert_eq!(by_id(&answers, 17)["result"]["isError"], json!(true));
        assert_eq!(by_id(&answers, 18)["result"]["isError"], json!(true));
    }

    #[test]
    fn stdio_debug_logs_never_leak_tool_arguments() {
        let sentinel = "SECRET_SENTINEL_42";
        let mut child = Command::new(env!("CARGO_BIN_EXE_dozenal"))
            .args(["stdio", "--log-level", "debug"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let req = call_tool(
            1,
            "dozenal_translate_text",
            &json!({ "text": format!("Order 35 items for {sentinel}") }),
        );
        writeln!(child.stdin.take().unwrap(), "{req}").unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("server_started"), "{stderr}");
        assert!(
            !stderr.contains(sentinel),
            "tool argument leaked into stderr log: {stderr}"
        );
    }

    fn read_event(log: &mut BufReader<ChildStderr>) -> Value {
        let mut line = String::new();
        log.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    struct HttpServer {
        child: Child,
        port: u16,
    }

    impl Drop for HttpServer {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn start_http() -> HttpServer {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dozenal"))
            .args(["http", "--listen", "127.0.0.1:0"])
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap());
        assert_eq!(read_event(&mut log)["event"], "server_started");
        let listening = read_event(&mut log);
        assert_eq!(listening["event"], "http_listening");
        let port = u16::try_from(listening["port"].as_u64().unwrap()).unwrap();
        // Drain remaining stderr so future requests cannot block on a full pipe.
        std::thread::spawn(move || {
            let mut sink = String::new();
            let _ = log.read_to_string(&mut sink);
        });
        HttpServer { child, port }
    }

    fn send_raw(port: u16, raw: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, body.to_owned())
    }

    fn post_mcp(port: u16, host: &str, headers: &[(&str, &str)], body: &Value) -> (u16, String) {
        let encoded = body.to_string();
        let mut raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
             Content-Length: {}\r\n",
            encoded.len()
        );
        for (key, value) in headers {
            write!(raw, "{key}: {value}\r\n").unwrap();
        }
        raw.push_str("\r\n");
        raw.push_str(&encoded);
        send_raw(port, &raw)
    }

    fn assert_http_positive(port: u16) {
        let (live, _) = send_raw(
            port,
            "GET /livez HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        let (ready, _) = send_raw(
            port,
            "GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert_eq!((live, ready), (200, 200));

        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "server/discover"),
        ];
        let (status, body) = post_mcp(
            port,
            "localhost",
            &headers,
            &request(1, "server/discover", json!({})),
        );
        assert_eq!(status, 200, "{body}");
        assert_discover(&serde_json::from_str::<Value>(&body).unwrap()["result"]);

        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "tools/list"),
        ];
        let (status, body) = post_mcp(
            port,
            "localhost",
            &headers,
            &request(2, "tools/list", json!({})),
        );
        assert_eq!(status, 200, "{body}");
        assert_tools_list(&serde_json::from_str::<Value>(&body).unwrap()["result"]);

        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "dozenal_convert_number"),
        ];
        let (status, body) = post_mcp(
            port,
            "localhost",
            &headers,
            &call_tool(3, "dozenal_convert_number", &json!({ "value": "35" })),
        );
        assert_eq!(status, 200, "{body}");
        let parsed: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            parsed["result"]["structuredContent"]["conversion"]["exact"],
            "2Ɛ"
        );
    }

    fn assert_http_negative(port: u16) {
        // Header mismatch: Mcp-Method != body method -> 400 + -32020.
        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "server/discover"),
        ];
        let (status, body) = post_mcp(
            port,
            "localhost",
            &headers,
            &request(4, "tools/list", json!({})),
        );
        assert_eq!(status, 400, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"]["code"],
            -32020
        );

        // Header mismatch: Mcp-Name != params.name -> 400 + -32020.
        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", "dozenal_calculate"),
        ];
        let (status, body) = post_mcp(
            port,
            "localhost",
            &headers,
            &call_tool(5, "dozenal_convert_number", &json!({ "value": "35" })),
        );
        assert_eq!(status, 400, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"]["code"],
            -32020
        );

        // Missing _meta -> 400 + -32602.
        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "tools/list"),
        ];
        let no_meta = json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/list", "params": {} });
        let (status, body) = post_mcp(port, "localhost", &headers, &no_meta);
        assert_eq!(status, 400, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"]["code"],
            -32602
        );

        // Unsupported protocol version -> 400 + -32022.
        let headers = [
            ("MCP-Protocol-Version", "2025-11-25"),
            ("Mcp-Method", "server/discover"),
        ];
        let old = json!({ "jsonrpc": "2.0", "id": 7, "method": "server/discover", "params": { "_meta": meta("2025-11-25") } });
        let (status, body) = post_mcp(port, "localhost", &headers, &old);
        assert_eq!(status, 400, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"]["code"],
            -32022
        );

        // DNS rebinding Host and disallowed Origin -> 403 Forbidden.
        let headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "server/discover"),
        ];
        let discover = request(8, "server/discover", json!({}));
        let (bad_host, _) = post_mcp(port, "evil.example", &headers, &discover);
        assert_eq!(bad_host, 403);
        let origin_headers = [
            ("MCP-Protocol-Version", PROTOCOL),
            ("Mcp-Method", "server/discover"),
            ("Origin", "https://evil.example"),
        ];
        let (bad_origin, _) = post_mcp(port, "localhost", &origin_headers, &discover);
        assert_eq!(bad_origin, 403);
    }

    #[test]
    fn http_conformance_covers_stateless_headers_rebinding_and_tool_calls() {
        let mut server = start_http();
        assert_http_positive(server.port);
        assert_http_negative(server.port);
        #[cfg(unix)]
        {
            let pid = server.child.id().to_string();
            assert!(Command::new("kill").arg(pid).status().unwrap().success());
            assert_eq!(server.child.wait().unwrap().code(), Some(0));
        }
        #[cfg(not(unix))]
        {
            let _ = server.child.kill();
            let _ = server.child.wait();
        }
    }
}
