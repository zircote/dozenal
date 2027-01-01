//! An answer that is a stream, and the header `Mcp-Name`.

#[cfg(test)]
mod notices {
    use std::sync::Arc;

    use mcpref_core::{Answer, CallContext, ExtensionProvider, Identity, ServerBuilder};
    use mcpref_http::{Http, Settings};
    use rmcp::model::JsonObject;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio_util::sync::CancellationToken;

    /// Says one thing before it answers.
    struct Talks;

    impl ExtensionProvider for Talks {
        fn identifier(&self) -> &'static str {
            "com.example/talks"
        }

        fn methods(&self) -> &'static [&'static str] {
            &["talks/listen"]
        }

        fn named(&self, _: &'static str) -> bool {
            true
        }

        fn handle(
            &self,
            _: &'static str,
            _: Option<Value>,
            call: CallContext,
        ) -> Answer<'_, JsonObject> {
            Box::pin(async move {
                let said = JsonObject::new();
                call.notices.send("notifications/talks/said", said).await;
                Ok(JsonObject::new())
            })
        }
    }

    #[tokio::test]
    async fn a_name_in_the_header_that_is_not_that_of_the_request_is_refused() {
        let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
        let server = ServerBuilder::new(identity).extension(Arc::new(Talks));
        let settings = Settings::new("127.0.0.1:0".parse().unwrap());
        let http = Http::listen(settings).await.unwrap();
        let port = http.port();
        let stop = CancellationToken::new();
        tokio::spawn(http.serve(server.build().unwrap(), stop.clone()));
        for (header, want) in [
            ("Mcp-Name: n\u{f8}rth\r\n", 400),
            ("Mcp-Name: north\r\n", 200),
            ("Mcp-Name: =?base64?bm9ydGg=?=\r\n", 200),
            ("Mcp-Name: =?base64?!?=\r\n", 400),
            ("Mcp-Name: south\r\n", 400),
            ("Mcp-Name: north\r\nMcp-Name: north\r\n", 400),
            ("", 400),
        ] {
            let body = json!({"jsonrpc": "2.0", "id": 7, "method": "talks/listen", "params": {
                "name": "north",
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                    "io.modelcontextprotocol/clientCapabilities": {},
                },
            }})
            .to_string();
            let ask = format!(
                "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                 Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
                 MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: talks/listen\r\n{header}\
                 Content-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            stream.write_all(ask.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            assert!(
                answer.starts_with(&format!("HTTP/1.1 {want} ")),
                "{header}: {answer}"
            );
            let said = answer.contains("notifications/talks/said");
            assert_eq!(
                (said, answer.contains("-32020")),
                (want == 200, want == 400)
            );
        }
        stop.cancel();
    }
}
