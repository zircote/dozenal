//! The transport, as a client on the other end of a pipe sees it.

#[cfg(test)]
mod stdio {
    use std::sync::Arc;
    use std::time::Duration;

    use mcpref_core::{Answer, CallContext, ExtensionProvider, Identity, ServerBuilder};
    use mcpref_stdio::{StdioError, serve_on};
    use rmcp::ErrorData;
    use rmcp::model::JsonObject;
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_util::sync::CancellationToken;

    /// Sends the lines, ends the input, and gives every answer and how the server stopped.
    async fn talk(lines: &[Value]) -> (Vec<Value>, Result<(), StdioError>) {
        let identity = Identity::new("com.example", "test", "1.2.3", "A test server").unwrap();
        let server = ServerBuilder::new(identity)
            .extension(Arc::new(Slow))
            .build()
            .unwrap();
        let (mut near, far) = tokio::io::duplex(1 << 20);
        let (read, write) = tokio::io::split(far);
        let running = tokio::spawn(serve_on(server, read, write, CancellationToken::new()));
        for line in lines {
            near.write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }
        near.shutdown().await.unwrap();
        let mut answers = String::new();
        near.read_to_string(&mut answers).await.unwrap();
        let answers = answers
            .lines()
            .map(|line| serde_json::from_str(line).unwrap());
        (answers.collect(), running.await.unwrap())
    }

    fn request(id: u32, method: &str, version: &str) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        }}})
    }

    fn initialize(id: u32) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "old", "version": "1"},
        }})
    }

    fn ping(id: u32) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": "ping"})
    }

    #[tokio::test]
    async fn older_requests_are_refused_and_the_client_can_go_on() {
        let current = |id| request(id, "server/discover", "2026-07-28");
        let lines = [
            ping(1),
            initialize(2),
            current(3),
            ping(4),
            initialize(5),
            current(6),
        ];
        let (mut answers, ended) = talk(&lines).await;
        answers.sort_by_key(|answer| answer["id"].as_u64());
        assert_eq!(answers.len(), 6, "{answers:?}");
        for at in [0, 3] {
            assert_eq!(answers[at]["error"]["code"], -32601);
        }
        for at in [1, 4] {
            assert_eq!(answers[at]["error"]["code"], -32022);
            assert_eq!(
                answers[at]["error"]["data"]["supported"],
                json!(["2026-07-28"])
            );
        }
        for at in [2, 5] {
            assert_eq!(
                answers[at]["result"]["supportedVersions"],
                json!(["2026-07-28"])
            );
        }
        assert!(ended.is_ok());
    }

    #[tokio::test]
    async fn a_request_without_metadata_or_a_known_version_is_refused() {
        let bare = json!({"jsonrpc": "2.0", "id": 2, "method": "server/discover"});
        let first = request(1, "server/discover", "2026-07-28");
        let (mut answers, _) =
            talk(&[first, bare, request(3, "server/discover", "2027-01-01")]).await;
        answers.sort_by_key(|answer| answer["id"].as_u64());
        assert_eq!(answers[1]["error"]["code"], -32602, "{answers:?}");
        assert_eq!(answers[2]["error"]["code"], -32022, "{answers:?}");
    }

    #[tokio::test]
    async fn an_input_that_ends_at_once_is_no_failure() {
        let (answers, ended) = talk(&[]).await;
        assert_eq!(answers, Vec::<Value>::new());
        assert!(ended.is_ok());
    }

    #[tokio::test]
    async fn a_first_request_without_metadata_is_refused() {
        let bare = json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover"});
        let (answers, _) = talk(&[bare]).await;
        assert_eq!(answers[0]["error"]["code"], -32602, "{answers:?}");
    }

    async fn work(for_ever: bool) -> Result<JsonObject, ErrorData> {
        let seconds = if for_ever { 1_000_000 } else { 8 };
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        Ok(JsonObject::new())
    }

    /// Hears that nobody wants its answer, and gives it all the same.
    async fn until_cancelled(context: CallContext) -> Result<JsonObject, ErrorData> {
        context.cancelled.cancelled().await;
        Ok(JsonObject::new())
    }

    /// Answers after eight seconds, or in effect never.
    struct Slow;

    impl ExtensionProvider for Slow {
        fn identifier(&self) -> &'static str {
            "com.example/slow"
        }

        fn methods(&self) -> &'static [&'static str] {
            &["slow/eight", "slow/never", "slow/careful", "echo/say"]
        }

        fn handle(
            &self,
            method: &'static str,
            params: Option<Value>,
            context: CallContext,
        ) -> Answer<'_, JsonObject> {
            if method == "echo/say" {
                let can = context.capabilities.elicitation.is_some();
                let said = params.unwrap_or_default()["text"].take();
                let result = serde_json::from_value(json!({"said": said, "can ask": can}));
                return Box::pin(std::future::ready(Ok(result.unwrap())));
            }
            if method == "slow/careful" {
                return Box::pin(until_cancelled(context));
            }
            Box::pin(work(method == "slow/never"))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_runs_when_the_input_ends_is_finished() {
        let (answers, ended) = talk(&[request(1, "slow/eight", "2026-07-28")]).await;
        assert_eq!(answers.len(), 1, "the call was cut off");
        assert!(answers[0]["result"].is_object(), "{answers:?}");
        assert!(ended.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_call_does_not_hold_the_server() {
        let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 1}});
        let lines = [request(1, "slow/never", "2026-07-28"), cancel];
        let talking = tokio::time::timeout(Duration::from_secs(60), talk(&lines));
        assert!(talking.await.unwrap().1.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancelled_request_gets_no_answer_and_a_late_cancel_does_no_harm() {
        let cancel = |id: u32| {
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": {"requestId": id}})
        };
        let ask = |id| request(id, "server/discover", "2026-07-28");
        let careful = request(2, "slow/careful", "2026-07-28");
        let lines = [ask(1), cancel(1), careful, cancel(2), cancel(9), ask(3)];
        let (answers, ended) = talk(&lines).await;
        assert!(ended.is_ok());
        let ids: Vec<_> = answers.iter().map(|one| &one["id"]).collect();
        assert!(!ids.contains(&&json!(2)), "{answers:?}");
        assert!(ids.contains(&&json!(3)), "{answers:?}");
    }

    #[tokio::test]
    async fn a_line_break_and_any_letter_stay_in_one_message() {
        let text = "one\ntwo\r\nZürich 東京 \u{2028} 🦀";
        let mut say = request(1, "echo/say", "2026-07-28");
        say["params"]["text"] = text.into();
        let (answers, _) = talk(&[say]).await;
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0]["result"]["said"], text);
    }

    #[tokio::test]
    async fn what_a_client_can_do_is_forgotten_after_each_request() {
        let mut able = request(1, "echo/say", "2026-07-28");
        able["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"] =
            json!({"elicitation": {"form": {}}});
        let (mut answers, _) = talk(&[able, request(2, "echo/say", "2026-07-28")]).await;
        answers.sort_by_key(|answer| answer["id"].as_u64());
        assert_eq!(answers[0]["result"]["can ask"], true);
        assert_eq!(answers[1]["result"]["can ask"], false);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_hangs_does_not_keep_the_server_for_ever() {
        let lines = [request(1, "slow/never", "2026-07-28")];
        let talking = tokio::time::timeout(Duration::from_secs(700), talk(&lines));
        assert!(talking.await.is_ok());
    }
}
