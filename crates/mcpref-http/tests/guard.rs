//! What the transport does with a guard. This one knows two tokens by heart.

#[cfg(test)]
mod guard {
    use std::sync::Arc;

    use axum::http::header::AUTHORIZATION;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use mcpref_core::{
        Answer, CallContext, Caller, Identity, Job, Server, ServerBuilder, TaskProvider,
        ToolProvider,
    };
    use mcpref_http::{Checked, Guard, Http, Refusal, Settings};
    use rmcp::ErrorData;
    use rmcp::model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, DetailedTask,
        InputResponses, JsonObject, Task, Tool, ToolAnnotations,
    };
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio_util::sync::CancellationToken;

    #[derive(Debug)]
    struct ByHeart;

    impl Guard for ByHeart {
        fn check<'a>(&'a self, headers: &'a HeaderMap, writes: bool) -> Checked<'a> {
            let sent = headers.get(AUTHORIZATION).map(HeaderValue::as_bytes);
            let answer = match (sent, writes) {
                (Some(b"Bearer reads"), false) => Ok(Caller::verified("ana")),
                (Some(b"Bearer writes"), _) => Ok(Caller::verified("bob")),
                (Some(b"Bearer reads"), true) => Err(StatusCode::FORBIDDEN),
                _ => Err(StatusCode::UNAUTHORIZED),
            };
            let answer = answer.map_err(|status| Refusal {
                status,
                challenge: Some(HeaderValue::from_static("Bearer")),
            });
            Box::pin(std::future::ready(answer))
        }

        fn metadata(&self) -> String {
            r#"{"resource":"here"}"#.to_owned()
        }
    }

    /// Tools that say who called them.
    struct Tools;

    impl ToolProvider for Tools {
        fn tools(&self) -> Vec<Tool> {
            let tool = |name| Tool::new(name, "Says who", JsonObject::new());
            vec![
                tool("reads").annotate(ToolAnnotations::new().read_only(true)),
                tool("writes").annotate(ToolAnnotations::new().read_only(false)),
                tool("silent"),
            ]
        }

        fn call(
            &self,
            _: CallToolRequestParams,
            context: CallContext,
        ) -> Answer<'_, CallToolResponse> {
            Box::pin(async move {
                let text = format!("{:?}", context.caller);
                Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
            })
        }
    }

    /// One task of ana that writes, and one that reads. Every reply is taken.
    struct Tasks;

    fn unknown<T: Send + 'static>() -> Answer<'static, T> {
        let error = ErrorData::invalid_params("unknown task", None);
        Box::pin(std::future::ready(Err(error)))
    }

    impl TaskProvider for Tasks {
        fn start(&self, _: Job) -> Answer<'_, Option<Task>> {
            unknown()
        }

        fn get<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, DetailedTask> {
            unknown()
        }

        fn writes<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, bool> {
            if *caller != Caller::verified("ana") {
                return unknown();
            }
            assert_ne!(id, "breaks", "a fault in the provider");
            Box::pin(async move { Ok(id == "changes") })
        }

        fn reply<'a>(&'a self, _: &'a str, _: &'a Caller, _: InputResponses) -> Answer<'a, ()> {
            Box::pin(async { Ok(()) })
        }

        fn cancel<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, ()> {
            unknown()
        }
    }

    async fn start() -> u16 {
        let identity = Identity::new("com.example", "test", "1.0.0", "A test").unwrap();
        let server: Server = ServerBuilder::new(identity)
            .tools(Arc::new(Tools))
            .tasks(Arc::new(Tasks))
            .build()
            .unwrap();
        let mut settings = Settings::new("127.0.0.1:0".parse().unwrap());
        settings.public_url = Some("https://mcp.example.com/mcp".parse().unwrap());
        settings.guard = Some(Arc::new(ByHeart));
        let http = Http::listen(settings).await.unwrap();
        let port = http.port();
        tokio::spawn(http.serve(server, CancellationToken::new()));
        port
    }

    async fn send(port: u16, text: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(text.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        (answer.split(' ').nth(1).unwrap().parse().unwrap(), answer)
    }

    async fn call(port: u16, token: &str, headers: &str, tool: &str) -> (u16, String) {
        post(port, token, headers, "tools/call", json!({"name": tool})).await
    }

    async fn post(
        port: u16,
        token: &str,
        headers: &str,
        method: &str,
        mut params: Value,
    ) -> (u16, String) {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {
                "extensions": {"io.modelcontextprotocol/tasks": {}},
            },
        });
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let body = body.to_string();
        let length = body.len();
        let text = format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
             MCP-Protocol-Version: 2026-07-28\r\nAuthorization: Bearer {token}\r\n\
             Content-Length: {length}\r\n{headers}\r\n{body}"
        );
        send(port, &text).await
    }

    fn named(tool: &str) -> String {
        format!("Mcp-Method: tools/call\r\nMcp-Name: {tool}\r\n")
    }

    #[tokio::test]
    async fn a_tool_that_is_not_known_to_only_read_counts_as_one_that_writes() {
        let port = start().await;
        for (token, tool, want) in [
            ("reads", "reads", 200),
            ("reads", "writes", 403),
            ("reads", "silent", 403),
            ("reads", "unknown", 403),
            ("writes", "writes", 200),
            ("other", "reads", 401),
        ] {
            let (status, answer) = call(port, token, &named(tool), tool).await;
            assert_eq!(status, want, "{token} {tool}: {answer}");
            let told = answer.contains("www-authenticate: Bearer\r\n");
            assert_eq!(told, want != 200, "{answer}");
        }
    }

    #[tokio::test]
    async fn a_name_in_base64_is_the_same_tool() {
        let port = start().await;
        for (name, tool, want) in [
            ("=?base64?cmVhZHM=?=", "reads", 200),
            ("=?base64?d3JpdGVz?=", "writes", 403),
        ] {
            let (status, answer) = call(port, "reads", &named(name), tool).await;
            assert_eq!(status, want, "{tool}: {answer}");
        }
    }

    #[tokio::test]
    async fn headers_cannot_hide_a_tool_that_writes() {
        let port = start().await;
        let list = "Mcp-Method: tools/list\r\n".to_owned();
        let second = "Mcp-Name: writes\r\n";
        for headers in [
            named("reads"),
            named("reads") + second,
            format!("{list}{second}"),
            list.clone() + &named("writes"),
            second.to_owned(),
            String::new(),
        ] {
            let (status, answer) = call(port, "reads", &headers, "writes").await;
            assert_eq!(status, 400, "{headers}: {answer}");
        }
    }

    /// The answer can be the yes to a change.
    #[tokio::test]
    async fn a_reply_to_a_task_needs_the_scope_of_its_tool() {
        let port = start().await;
        for (token, id, name, want) in [
            ("reads", "reads", "reads", 200),
            ("reads", "changes", "changes", 403),
            ("reads", "changes", "=?base64?Y2hhbmdlcw==?=", 403),
            ("reads", "changes", "reads", 400),
            // No ID in the headers, and one that cannot be read.
            ("reads", "changes", "", 403),
            ("reads", "changes", "é", 403),
            ("writes", "changes", "changes", 200),
            // The provider panics, and the client still gets an answer.
            ("reads", "breaks", "breaks", 500),
        ] {
            let mut headers = format!("Mcp-Method: tasks/update\r\nMcp-Name: {name}\r\n");
            headers = headers.replace("Mcp-Name: \r\n", "");
            let params = json!({"taskId": id, "inputResponses": {}});
            let (status, answer) = post(port, token, &headers, "tasks/update", params).await;
            assert_eq!(status, want, "{token} {id} {name}: {answer}");
        }
    }

    #[tokio::test]
    async fn a_tool_learns_the_caller() {
        let port = start().await;
        let (_, answer) = call(port, "reads", &named("reads"), "reads").await;
        let caller = format!("{:?}", Caller::verified("ana"));
        let caller = serde_json::to_string(&caller).unwrap();
        assert!(answer.contains(&caller), "{answer}");
    }

    #[tokio::test]
    async fn only_the_protocol_needs_a_token() {
        let port = start().await;
        let metadata = "/.well-known/oauth-protected-resource";
        for (path, want) in [
            ("/readyz", 200),
            (metadata, 200),
            (&format!("{metadata}/mcp"), 200),
            ("/mcp", 401),
        ] {
            let ask =
                format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
            let (status, answer) = send(port, &ask).await;
            assert_eq!(status, want, "{path}: {answer}");
            let shown = answer.ends_with(r#"{"resource":"here"}"#);
            assert_eq!(shown, path.starts_with(metadata), "{answer}");
        }
        let ask =
            format!("GET {metadata} HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n");
        let (status, answer) = send(port, &ask).await;
        assert_eq!(status, 403, "{answer}");
    }
}
