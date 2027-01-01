//! The notifications that an extension sends while it answers.

#[cfg(test)]
mod notices {
    use std::sync::{Arc, Mutex};

    use mcpref_core::{
        Answer, CallContext, Caller, ExtensionProvider, Identity, NameHeader, Notices,
        ServerBuilder,
    };
    use rmcp::ErrorData;
    use rmcp::model::JsonObject;
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// Says one thing, and then answers when the server stops.
    #[derive(Default)]
    struct Talks(Arc<Mutex<Option<Notices>>>);

    impl Talks {
        async fn answer(
            &self,
            method: &'static str,
            call: CallContext,
        ) -> Result<JsonObject, ErrorData> {
            if method == "talks/panic" {
                let _ = "x".parse::<u8>().expect("planted");
            }
            if method == "talks/late" {
                *self.0.lock().unwrap() = Some(call.notices.clone());
                return Ok(call.notices.meta());
            }
            let said = JsonObject::from_iter([("text".to_owned(), "hello".into())]);
            assert!(call.notices.send("notifications/talks/said", said).await);
            call.closing.cancelled().await;
            Ok(call.notices.meta())
        }
    }

    impl ExtensionProvider for Talks {
        fn identifier(&self) -> &'static str {
            "com.example/talks"
        }

        fn methods(&self) -> &'static [&'static str] {
            &["talks/listen", "talks/plain", "talks/late", "talks/panic"]
        }

        fn named(&self, method: &'static str) -> bool {
            method == "talks/listen"
        }

        fn handle(
            &self,
            method: &'static str,
            _: Option<Value>,
            call: CallContext,
        ) -> Answer<'_, JsonObject> {
            Box::pin(self.answer(method, call))
        }
    }

    /// The lines that come back for one request, when the header `Mcp-Name` is this one.
    async fn ask(
        method: &str,
        find: fn(&rmcp::model::Extensions) -> Option<NameHeader>,
    ) -> Vec<Value> {
        ask_of(Talks::default(), method, find).await.0
    }

    /// The lines, and the client, which is gone when that is dropped.
    async fn ask_of(
        talks: Talks,
        method: &str,
        find: fn(&rmcp::model::Extensions) -> Option<NameHeader>,
    ) -> (Vec<Value>, impl Sized) {
        let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
        let server = ServerBuilder::new(identity).extension(Arc::new(talks));
        let server = server.build().unwrap().with_names(find);
        let closing = server.closing().clone();
        let (near, far) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let running = rmcp::serve_server(server, far).await.unwrap();
            running.waiting().await
        });
        let (output, mut input) = tokio::io::split(near);
        let line = json!({"jsonrpc": "2.0", "id": "a", "method": method, "params": {
            "name": "news",
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "tester", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            },
        }});
        input
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        let mut lines = BufReader::new(output).lines();
        let mut heard = Vec::new();
        loop {
            let line = lines.next_line().await.unwrap().unwrap();
            let one: Value = serde_json::from_str(&line).unwrap();
            let is_last = one["id"] == "a";
            heard.push(one);
            if is_last {
                return (heard, (lines, input));
            }
            closing.cancel();
        }
    }

    #[tokio::test]
    async fn each_one_names_its_request() {
        let heard = ask("talks/listen", |_| None).await;
        let meta = json!({"io.modelcontextprotocol/subscriptionId": "a"});
        assert_eq!(heard.len(), 2, "{heard:?}");
        assert_eq!(heard[0]["method"], "notifications/talks/said");
        assert_eq!(heard[0]["params"], json!({"text": "hello", "_meta": meta}));
        for (key, value) in meta.as_object().unwrap() {
            assert_eq!(heard[1]["result"][key], *value);
        }
    }

    #[tokio::test]
    async fn after_the_answer_nothing_more_is_sent() {
        let talks = Talks::default();
        let kept = Arc::clone(&talks.0);
        // The client is still there, and could hear it.
        let (_, _client) = ask_of(talks, "talks/late", |_| None).await;
        let late = kept.lock().unwrap().take().unwrap();
        assert!(
            !late
                .send("notifications/talks/said", JsonObject::new())
                .await
        );
    }

    #[tokio::test]
    async fn a_provider_that_panics_still_gives_an_answer() {
        let heard = ask("talks/panic", |_| None).await;
        assert_eq!(heard[0]["error"]["code"], -32603);
        let message = heard[0]["error"]["message"].as_str().unwrap();
        assert!(message.contains("its log says where"), "{message}");
    }

    #[tokio::test]
    async fn without_a_client_nothing_is_sent() {
        let call = CallContext::detached(1, Caller::claimed("test"));
        assert!(
            !call
                .notices
                .send("notifications/x", JsonObject::new())
                .await
        );
        assert_eq!(call.notices.meta(), JsonObject::new());
    }

    #[tokio::test]
    async fn a_header_has_to_name_what_the_request_names() {
        let heard = ask("talks/listen", |_| Some(NameHeader::Is("news".to_owned()))).await;
        assert!(heard[1]["result"].is_object());
        let finds: [fn(&rmcp::model::Extensions) -> Option<NameHeader>; 3] = [
            |_| Some(NameHeader::Is("other".to_owned())),
            |_| Some(NameHeader::Missing),
            |_| Some(NameHeader::Unreadable),
        ];
        for find in finds {
            let heard = ask("talks/listen", find).await;
            assert_eq!(heard[0]["error"]["code"], -32020, "{heard:?}");
            // This method has no such header.
            let heard = ask("talks/plain", find).await;
            assert!(heard[1]["result"].is_object(), "{heard:?}");
        }
    }
}
