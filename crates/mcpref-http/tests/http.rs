//! The transport, as a client on the network sees it. The clock runs ahead whenever nothing else happens,
//! so the time limits need no real waiting.

#[cfg(test)]
mod http {
    use std::sync::Arc;
    use std::time::Duration;

    use mcpref_core::{
        Answer, CallContext, ExtensionProvider, Identity, Server, ServerBuilder, ToolProvider,
    };
    use mcpref_http::{Document, Http, HttpError, PublicUrl, Settings};
    use rmcp::ErrorData;
    use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, JsonObject, Tool};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::Notify;
    use tokio_util::sync::CancellationToken;

    /// Has a tool that repeats one argument in a header.
    struct Tools;

    impl ToolProvider for Tools {
        fn tools(&self) -> Vec<Tool> {
            let schema = json!({
                "type": "object",
                "properties": {"region": {"type": "string", "x-mcp-header": "Region"}},
            });
            let schema: JsonObject = serde_json::from_value(schema).unwrap();
            vec![Tool::new("where", "Says where", schema)]
        }

        fn call(&self, _: CallToolRequestParams, _: CallContext) -> Answer<'_, CallToolResponse> {
            Box::pin(async { Ok(CallToolResult::success(Vec::new()).into()) })
        }
    }

    /// Answers `slow/wait` after this time, and tells when a client gave up.
    struct Slow {
        time: Duration,
        started: Arc<Notify>,
        cancelled: Arc<Notify>,
    }

    impl ExtensionProvider for Slow {
        fn identifier(&self) -> &'static str {
            "com.example/slow"
        }

        fn methods(&self) -> &'static [&'static str] {
            &["slow/wait"]
        }

        fn handle(
            &self,
            _: &'static str,
            _: Option<Value>,
            context: CallContext,
        ) -> Answer<'_, JsonObject> {
            Box::pin(async move {
                self.started.notify_one();
                tokio::select! {
                    () = tokio::time::sleep(self.time) => Ok(JsonObject::new()),
                    () = context.cancelled.cancelled() => {
                        self.cancelled.notify_one();
                        Err(ErrorData::internal_error("cancelled", None))
                    },
                }
            })
        }
    }

    struct Running {
        port: u16,
        stop: CancellationToken,
        started: Arc<Notify>,
        cancelled: Arc<Notify>,
        serving: tokio::task::JoinHandle<()>,
    }

    fn local() -> Settings {
        Settings::new("127.0.0.1:0".parse().unwrap())
    }

    async fn start(settings: Settings, time: Duration) -> Running {
        let identity = Identity::new("com.example", "test", "1.0.0", "A test").unwrap();
        let (started, cancelled) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let slow = Slow {
            time,
            started: Arc::clone(&started),
            cancelled: Arc::clone(&cancelled),
        };
        let server: Server = ServerBuilder::new(identity)
            .tools(Arc::new(Tools))
            .extension(Arc::new(slow))
            .build()
            .unwrap();
        let http = Http::listen(settings).await.unwrap();
        let stop = CancellationToken::new();
        Running {
            port: http.port(),
            stop: stop.clone(),
            started,
            cancelled,
            serving: tokio::spawn(http.serve(server, stop)),
        }
    }

    /// Lets the network keep up with a clock that would otherwise run ahead of it.
    fn slow_the_clock() {
        tokio::spawn(async {
            loop {
                std::thread::sleep(Duration::from_millis(2));
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }

    impl Running {
        async fn connect(&self) -> TcpStream {
            TcpStream::connect(("127.0.0.1", self.port)).await.unwrap()
        }

        /// Sends one request as it is, and gives back everything until the server closes.
        async fn send(&self, text: &str) -> String {
            let mut stream = self.connect().await;
            stream.write_all(text.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            answer
        }

        async fn call(&self, method: &str, headers: &[(&str, &str)], params: Value) -> String {
            self.send(&post(method, headers, &params)).await
        }
    }

    const VERSION: (&str, &str) = ("MCP-Protocol-Version", "2026-07-28");

    fn meta(version: &str) -> Value {
        json!({"_meta": {
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        }})
    }

    /// A whole request. A header that is given replaces the usual one of that name.
    fn post(method: &str, headers: &[(&str, &str)], params: &Value) -> String {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let body = body.to_string();
        let length = body.len().to_string();
        let usual = [
            ("Host", "localhost"),
            ("Connection", "close"),
            ("Accept", "application/json, text/event-stream"),
            ("Content-Type", "application/json"),
            ("Content-Length", &length),
            ("Mcp-Method", method),
        ];
        let given = |name: &str| headers.iter().any(|(other, _)| *other == name);
        let usual = usual.iter().filter(|(name, _)| !given(name));
        let lines = usual.chain(headers);
        let lines = lines.filter(|(_, value)| !value.is_empty());
        let lines: Vec<String> = lines
            .map(|(name, value)| format!("{name}: {value}"))
            .collect();
        format!("POST /mcp HTTP/1.1\r\n{}\r\n\r\n{body}", lines.join("\r\n"))
    }

    fn status(answer: &str) -> u16 {
        answer.split(' ').nth(1).unwrap().parse().unwrap()
    }

    fn body(answer: &str) -> Value {
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    #[tokio::test]
    async fn a_client_gets_its_answer_as_json() {
        let server = start(local(), Duration::ZERO).await;
        let answer = server
            .call("server/discover", &[VERSION], meta("2026-07-28"))
            .await;
        assert_eq!(status(&answer), 200, "{answer}");
        assert!(
            answer.contains("content-type: application/json"),
            "{answer}"
        );
        let versions = &body(&answer)["result"]["supportedVersions"];
        assert_eq!(*versions, json!(["2026-07-28"]));
    }

    #[tokio::test]
    async fn a_notification_is_taken_without_an_answer_and_a_batch_is_refused() {
        let server = start(local(), Duration::ZERO).await;
        let one = json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": meta("2026-07-28")});
        let notice = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 1, "_meta": meta("2026-07-28")["_meta"]}});
        for (method, body, want) in [
            ("notifications/cancelled", notice.to_string(), 202),
            ("server/discover", json!([one]).to_string(), 400),
            ("server/discover", "{".to_owned(), 400),
            ("server/discover", String::from("[]"), 400),
        ] {
            let length = body.len();
            let answer = server
                .send(&format!(
                    "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                     Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
                     MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: {method}\r\n\
                     Content-Length: {length}\r\n\r\n{body}"
                ))
                .await;
            assert_eq!(status(&answer), want, "{body}: {answer}");
            let is_empty = answer.ends_with("\r\n\r\n");
            assert!(want != 202 || is_empty, "{answer}");
        }
    }

    /// What only an ordinary header can hold is sent as Base64, and compared as what it stands for.
    #[tokio::test]
    async fn a_header_in_base64_counts_as_what_it_stands_for() {
        let server = start(local(), Duration::ZERO).await;
        let mut params = meta("2026-07-28");
        params["name"] = json!("where");
        params["arguments"] = json!({"region": "Zürich"});
        for (region, want) in [
            ("=?base64?WsO8cmljaA==?=", 200),
            ("=?base64?WnVyaWNo?=", 400),
            ("=?base64?not base64?=", 400),
            ("Zürich", 400),
            // The argument is there, and its header is not.
            ("", 400),
        ] {
            let headers = [VERSION, ("Mcp-Name", "where"), ("mcp-param-REGION", region)];
            let answer = server.call("tools/call", &headers, params.clone()).await;
            assert_eq!(status(&answer), want, "{region}: {answer}");
            assert_eq!(want == 400, body(&answer)["error"]["code"] == -32020);
        }
        // The header is there, and the argument is null or missing.
        let null = json!({"region": null});
        for (arguments, region, want) in [
            (&null, "north", 400),
            (&null, "", 200),
            (&json!({}), "north", 400),
            (&json!({}), "", 200),
        ] {
            params["arguments"] = arguments.clone();
            let headers = [VERSION, ("Mcp-Name", "where"), ("Mcp-Param-Region", region)];
            let answer = server.call("tools/call", &headers, params.clone()).await;
            assert_eq!(status(&answer), want, "{region}: {answer}");
        }
    }

    #[tokio::test]
    async fn a_request_without_this_version_is_refused_with_the_code_of_the_specification() {
        let server = start(local(), Duration::ZERO).await;
        let now = "2026-07-28";
        let old = ("MCP-Protocol-Version", "2025-11-25");
        let bare = json!({});
        let cases = [
            ("no header", "tools/list", vec![], meta(now), 400, -32020),
            (
                "another header",
                "tools/list",
                vec![old],
                meta(now),
                400,
                -32020,
            ),
            (
                "no version",
                "tools/list",
                vec![],
                bare.clone(),
                400,
                -32020,
            ),
            (
                "no metadata",
                "tools/list",
                vec![VERSION],
                bare.clone(),
                400,
                -32602,
            ),
            (
                "an older version",
                "tools/list",
                vec![old],
                meta("2025-11-25"),
                400,
                -32022,
            ),
            (
                "an unknown method",
                "no/such",
                vec![VERSION],
                meta(now),
                404,
                -32601,
            ),
            (
                "no list of prompts",
                "prompts/list",
                vec![VERSION],
                meta(now),
                404,
                -32601,
            ),
        ];
        for (name, method, headers, params, want, code) in cases {
            let answer = server.call(method, &headers, params).await;
            assert_eq!(status(&answer), want, "{name}: {answer}");
            assert_eq!(body(&answer)["error"]["code"], code, "{name}: {answer}");
        }
    }

    #[tokio::test]
    async fn an_older_client_learns_the_version_that_it_needs() {
        let server = start(local(), Duration::ZERO).await;
        let params = json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "old", "version": "1"},
        });
        // An empty name stands for no header at all.
        let without = ("Mcp-Method", "");
        for headers in [&[][..], &[without]] {
            let answer = server.call("initialize", headers, params.clone()).await;
            let error = &body(&answer)["error"];
            assert_eq!(status(&answer), 400, "{answer}");
            assert_eq!(error["code"], -32022, "{answer}");
            assert_eq!(error["data"]["supported"], json!(["2026-07-28"]));
        }
        let get = "GET /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
        assert_eq!(status(&server.send(get).await), 405);
    }

    #[tokio::test]
    async fn a_header_that_differs_from_the_argument_is_refused() {
        let server = start(local(), Duration::ZERO).await;
        let mut params = meta("2026-07-28");
        params["name"] = json!("where");
        params["arguments"] = json!({"region": "north"});
        for (region, want) in [("north", 200), ("south", 400)] {
            let headers = [VERSION, ("Mcp-Name", "where"), ("Mcp-Param-Region", region)];
            let answer = server.call("tools/call", &headers, params.clone()).await;
            assert_eq!(status(&answer), want, "{answer}");
        }
    }

    #[tokio::test]
    async fn only_allowed_hosts_and_origins_are_answered() {
        let mut settings = local();
        settings.public_url = Some("https://mcp.example.com/mcp".parse().unwrap());
        settings.hosts = vec!["inside:8080".parse().unwrap()];
        settings.origins = vec!["https://app.example.com".parse().unwrap()];
        settings.allow_no_authorization = true;
        let server = start(settings, Duration::ZERO).await;
        let cases = [
            ("Host", "mcp.example.com", 200),
            ("Host", "inside:8080", 200),
            ("Host", "[::1]:9", 200),
            ("Host", "inside:9090", 403),
            ("Host", "evil.example", 403),
            ("Origin", "https://app.example.com", 200),
            ("Origin", "https://app.example.com:443", 200),
            ("Origin", "https://app.example.com:8443", 403),
            ("Origin", "http://app.example.com", 403),
            ("Origin", "null", 403),
            ("Origin", "http://localhost", 403),
        ];
        for (name, value, want) in cases {
            let headers = [VERSION, (name, value)];
            let answer = server
                .call("server/discover", &headers, meta("2026-07-28"))
                .await;
            assert_eq!(status(&answer), want, "{name}: {value}: {answer}");
        }
    }

    #[tokio::test]
    async fn only_a_page_of_the_server_itself_needs_no_permission() {
        let server = start(local(), Duration::ZERO).await;
        let own = server.port;
        for (origin, want) in [
            (format!("http://127.0.0.1:{own}"), 200),
            (format!("https://127.0.0.1:{own}"), 403),
            (format!("http://localhost:{own}"), 403),
            ("http://127.0.0.1".to_owned(), 403),
            (format!("http://127.0.0.1:{}", own - 1), 403),
        ] {
            let headers = [VERSION, ("Origin", origin.as_str())];
            let answer = server
                .call("server/discover", &headers, meta("2026-07-28"))
                .await;
            assert_eq!(status(&answer), want, "{origin}: {answer}");
        }
    }

    #[tokio::test]
    async fn an_allowed_page_may_read_the_answer() {
        let mut settings = local();
        settings.origins = vec!["https://app.example.com".parse().unwrap()];
        let server = start(settings, Duration::ZERO).await;
        for (origin, want) in [
            ("https://app.example.com", 200),
            ("https://evil.example", 403),
        ] {
            let ask = format!(
                "OPTIONS /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nOrigin: {origin}\r\n\
                 Access-Control-Request-Method: POST\r\n\
                 Access-Control-Request-Headers: mcp-method, mcp-param-region\r\n\r\n"
            );
            let answer = server.send(&ask).await;
            assert_eq!(status(&answer), want, "{answer}");
            let told = answer.contains(&format!("access-control-allow-origin: {origin}"))
                && answer.contains("mcp-param-region");
            assert_eq!(told, want == 200, "{answer}");
        }
    }

    #[tokio::test]
    async fn health_checks_skip_the_host_and_not_the_origin() {
        let server = start(local(), Duration::ZERO).await;
        let page = "Origin: https://evil.example\r\n";
        for (path, more, want) in [
            ("/livez", "", 200),
            ("/readyz", "", 200),
            ("/livez", page, 403),
            ("/readyz", page, 403),
        ] {
            let ask = format!(
                "GET {path} HTTP/1.1\r\nHost: 10.1.2.3:8080\r\nConnection: close\r\n{more}\r\n"
            );
            let answer = server.send(&ask).await;
            assert_eq!(status(&answer), want, "{path}: {answer}");
        }
    }

    fn documents() -> Settings {
        let mut settings = local();
        settings.documents = vec![Document {
            path: "/about",
            media_type: "application/about+json",
            text: "{}".to_owned(),
        }];
        settings
    }

    #[tokio::test]
    async fn any_web_page_can_read_a_document() {
        let server = start(documents(), Duration::ZERO).await;
        let page = "Host: localhost\r\nConnection: close\r\nOrigin: https://any.example";
        let answer = server
            .send(&format!("GET /about HTTP/1.1\r\n{page}\r\n\r\n"))
            .await;
        assert_eq!(status(&answer), 200, "{answer}");
        for header in [
            "access-control-allow-origin: *",
            "access-control-expose-headers: etag",
            "cache-control: public, max-age=3600",
            "content-type: application/about+json",
        ] {
            assert!(answer.contains(&format!("\r\n{header}\r\n")), "{answer}");
        }
        assert!(answer.ends_with("\r\n\r\n{}"), "{answer}");
        let ask = format!(
            "OPTIONS /about HTTP/1.1\r\n{page}\r\nAccess-Control-Request-Method: GET\r\n\
             Access-Control-Request-Headers: if-none-match\r\n\r\n"
        );
        let answer = server.send(&ask).await;
        assert_eq!(status(&answer), 200, "{answer}");
        for header in [
            "access-control-allow-origin: *",
            "access-control-allow-methods: GET",
            "access-control-allow-headers: content-type,if-none-match",
        ] {
            assert!(answer.contains(&format!("\r\n{header}\r\n")), "{answer}");
        }
    }

    #[tokio::test]
    async fn a_reader_who_has_the_document_does_not_get_it_again() {
        let server = start(documents(), Duration::ZERO).await;
        let ask = "GET /about HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n";
        let answer = server.send(&format!("{ask}\r\n")).await;
        let tag = answer.lines().find_map(|line| line.strip_prefix("etag: "));
        let tag = tag.unwrap();
        for (known, want) in [
            (tag, 304),
            (&format!("\"old\", W/{tag}"), 304),
            ("*", 304),
            ("\"old\"", 200),
        ] {
            let answer = server
                .send(&format!("{ask}If-None-Match: {known}\r\n\r\n"))
                .await;
            assert_eq!(status(&answer), want, "{known}: {answer}");
            assert!(answer.contains(&format!("\r\netag: {tag}\r\n")), "{answer}");
            assert!(
                answer.contains("\r\naccess-control-allow-origin: *\r\n"),
                "{answer}"
            );
            assert_eq!(answer.ends_with("{}"), want == 200, "{answer}");
        }
    }

    #[tokio::test]
    async fn a_client_may_leave_out_the_usual_port() {
        let mut settings = documents();
        settings.public_url = Some("https://mcp.example.com:443/mcp".parse().unwrap());
        settings.allow_no_authorization = true;
        let server = start(settings, Duration::ZERO).await;
        for host in ["mcp.example.com", "mcp.example.com:443"] {
            let lines = format!("Host: {host}\r\nConnection: close");
            let answer = server
                .send(&format!("GET /about HTTP/1.1\r\n{lines}\r\n\r\n"))
                .await;
            assert_eq!(status(&answer), 200, "{answer}");
            let answer = server
                .send(&format!("GET /mcp HTTP/1.1\r\n{lines}\r\n\r\n"))
                .await;
            assert_ne!(status(&answer), 403, "{answer}");
        }
    }

    #[tokio::test]
    async fn every_path_but_the_health_checks_needs_a_known_host() {
        let mut settings = documents();
        settings.hosts = vec!["inside:8080".parse().unwrap()];
        settings.allow_no_authorization = true;
        settings.allow_plain_http = true;
        let server = start(settings, Duration::ZERO).await;
        for (hosts, about, lost) in [
            ("Host: LocalHost:9\r\n", 200, 404),
            ("Host: inside:8080\r\n", 200, 404),
            ("Host: inside\r\n", 403, 403),
            ("Host: inside:9090\r\n", 403, 403),
            ("Host: evil.example\r\n", 403, 403),
            ("Host: a@localhost\r\n", 403, 403),
            (
                "Host: localhost\r\nOrigin: https://any.example\r\n",
                200,
                403,
            ),
            ("", 400, 400),
        ] {
            let ask = |path| format!("GET {path} HTTP/1.1\r\nConnection: close\r\n{hosts}\r\n");
            let answer = server.send(&ask("/about")).await;
            assert_eq!(status(&answer), about, "{hosts}: {answer}");
            let answer = server.send(&ask("/no-such-path")).await;
            assert_eq!(status(&answer), lost, "{hosts}: {answer}");
        }
    }

    #[tokio::test]
    async fn a_server_that_others_can_reach_needs_a_decision() {
        let open = |change: fn(&mut Settings)| {
            let mut settings = local();
            change(&mut settings);
            settings
        };
        let elsewhere: [fn(&mut Settings); 4] = [
            |it| it.listen = "0.0.0.0:0".parse().unwrap(),
            |it| it.listen = "[::ffff:0.0.0.0]:0".parse().unwrap(),
            |it| it.public_url = Some("https://mcp.example.com".parse().unwrap()),
            |it| it.hosts = vec!["localhost".parse().unwrap(), "inside".parse().unwrap()],
        ];
        for change in elsewhere {
            let mut settings = open(change);
            settings.allow_plain_http = true;
            let error = Http::listen(settings.clone()).await.unwrap_err();
            assert!(matches!(error, HttpError::NoAuthorization), "{settings:?}");
            settings.allow_no_authorization = true;
            settings.allow_plain_http = false;
            let https = settings.public_url.is_some();
            let result = Http::listen(settings.clone()).await;
            assert_eq!(result.is_ok(), https, "{settings:?}");
            settings.allow_plain_http = true;
            assert!(Http::listen(settings).await.is_ok());
        }
        let here = open(|it| it.public_url = Some("http://localhost:8080/mcp".parse().unwrap()));
        assert!(Http::listen(here).await.is_ok());
    }

    #[tokio::test]
    async fn a_port_in_use_is_named() {
        let first = Http::listen(local()).await.unwrap();
        let mut settings = local();
        settings.listen.set_port(first.port());
        let error = Http::listen(settings).await.unwrap_err();
        assert!(error.to_string().contains(&first.port().to_string()));
    }

    #[tokio::test]
    async fn a_client_that_leaves_cancels_its_request() {
        let server = start(local(), Duration::from_secs(3600)).await;
        let mut stream = server.connect().await;
        let request = post("slow/wait", &[VERSION], &meta("2026-07-28"));
        stream.write_all(request.as_bytes()).await.unwrap();
        server.started.notified().await;
        drop(stream);
        let limit = Duration::from_secs(5);
        let cancelled = tokio::time::timeout(limit, server.cancelled.notified()).await;
        assert!(cancelled.is_ok());
    }

    #[tokio::test]
    async fn the_last_request_is_answered_before_the_server_stops() {
        let server = start(local(), Duration::from_millis(300)).await;
        let params = meta("2026-07-28");
        let asking = server.call("slow/wait", &[VERSION], params);
        let stopping = async {
            server.started.notified().await;
            server.stop.cancel();
        };
        let (answer, ()) = tokio::join!(asking, stopping);
        assert_eq!(status(&answer), 200, "{answer}");
        server.serving.await.unwrap();
        assert!(
            TcpStream::connect(("127.0.0.1", server.port))
                .await
                .is_err()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_never_ends_does_not_keep_the_server() {
        slow_the_clock();
        let server = start(local(), Duration::from_secs(3600)).await;
        let mut stream = server.connect().await;
        let request = post("slow/wait", &[VERSION], &meta("2026-07-28"));
        stream.write_all(request.as_bytes()).await.unwrap();
        server.started.notified().await;
        server.stop.cancel();
        let limit = Duration::from_secs(28);
        let stopped = tokio::time::timeout(limit, server.serving).await;
        assert!(stopped.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_is_too_slow_is_dropped() {
        slow_the_clock();
        let server = start(local(), Duration::ZERO).await;
        let whole = post("server/discover", &[VERSION], &meta("2026-07-28"));
        let (headers, rest) = whole.split_once("\r\n\r\n").unwrap();
        let some = format!("{headers}\r\n\r\n{}", &rest[..5]);
        for part in [&headers[..20], &some] {
            let limit = Duration::from_secs(40);
            let answer = tokio::time::timeout(limit, server.send(part)).await;
            let answer = answer.expect("the server still waits");
            assert!(!answer.contains(" 200 "), "{answer}");
        }
    }

    #[test]
    fn an_address_that_would_be_misread_is_refused() {
        let refused = [
            "mcp.example.com",
            "ftp://mcp.example.com",
            "http://mcp.example.com/mcp",
            "httpS://mcp.example.com/mcp",
            "https://user@mcp.example.com/mcp",
            "https://mcp.example.com/mcp?a=b",
            "https://mcp.example.com/mcp#a",
            "https://mcp.example.com:99999/mcp",
            "https:///mcp",
        ];
        for text in refused {
            assert!(text.parse::<PublicUrl>().is_err(), "{text}");
        }
        for text in ["http://127.0.0.1:8080/mcp", "http://[::1]/mcp"] {
            assert_eq!(text.parse::<PublicUrl>().unwrap().to_string(), text);
        }
        for text in [
            "",
            "a b",
            "user@host",
            "host:",
            "host:99999",
            "https://host",
            "host/a",
            "*",
        ] {
            assert!(text.parse::<mcpref_http::Host>().is_err(), "{text}");
        }
        for text in [
            "null",
            "*",
            "app.example.com",
            "https://app.example.com/",
            "file://a",
        ] {
            assert!(text.parse::<mcpref_http::Origin>().is_err(), "{text}");
        }
    }
}
