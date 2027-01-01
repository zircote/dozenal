//! What a client hears, and when.

#[cfg(test)]
mod subscriptions {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use mcpref_core::{
        Answer, CallContext, Caller, Change, Changes, Identity, PromptProvider, ResourceProvider,
        Server, ServerBuilder, ToolProvider,
    };
    use mcpref_subscriptions::Subscriptions;
    use rmcp::ErrorData;
    use rmcp::model::{
        CallToolRequestParams, CallToolResponse, GetPromptRequestParams, GetPromptResponse, Prompt,
        ReadResourceRequestParams, ReadResourceResponse, Resource, Tool,
    };
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};
    use tokio::task::JoinHandle;
    use tokio_util::sync::CancellationToken;

    /// Offers nothing to call or read, but reports changes.
    #[derive(Clone, Default)]
    struct Live(Changes);

    fn refuse<T: Send + 'static>() -> Answer<'static, T> {
        Box::pin(async { Err(ErrorData::internal_error("not used", None)) })
    }

    impl ToolProvider for Live {
        fn tools(&self) -> Vec<Tool> {
            Vec::new()
        }

        fn call(&self, _: CallToolRequestParams, _: CallContext) -> Answer<'_, CallToolResponse> {
            refuse()
        }

        fn changes(&self) -> Option<Changes> {
            Some(self.0.clone())
        }
    }

    impl ResourceProvider for Live {
        fn resources(&self) -> Vec<Resource> {
            Vec::new()
        }

        fn owns(&self, uri: &str) -> bool {
            uri.starts_with("live:")
        }

        fn read(
            &self,
            _: ReadResourceRequestParams,
            _: CallContext,
        ) -> Answer<'_, ReadResourceResponse> {
            refuse()
        }

        fn changes(&self) -> Option<Changes> {
            Some(self.0.clone())
        }
    }

    /// Never changes, such as mounted content.
    struct Fixed;

    impl PromptProvider for Fixed {
        fn prompts(&self) -> Vec<Prompt> {
            Vec::new()
        }

        fn get(&self, _: GetPromptRequestParams, _: CallContext) -> Answer<'_, GetPromptResponse> {
            refuse()
        }
    }

    impl ResourceProvider for Fixed {
        fn resources(&self) -> Vec<Resource> {
            Vec::new()
        }

        fn owns(&self, uri: &str) -> bool {
            uri.starts_with("fixed:")
        }

        fn read(
            &self,
            _: ReadResourceRequestParams,
            _: CallContext,
        ) -> Answer<'_, ReadResourceResponse> {
            refuse()
        }
    }

    fn builder(live: &Live) -> ServerBuilder {
        let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
        ServerBuilder::new(identity)
            .tools(Arc::new(live.clone()))
            .resources(Arc::new(live.clone()))
            .resources(Arc::new(Fixed))
            .prompts(Arc::new(Fixed))
    }

    /// As the transports do: the subscriptions hear of the end first, so that they can say goodbye.
    async fn serve(server: Server, far: DuplexStream, stop: CancellationToken) {
        let (closing, over) = (server.closing().clone(), CancellationToken::new());
        let running = rmcp::service::serve_server_with_ct(server, far, over.clone());
        let waiting = running.await.unwrap().waiting();
        tokio::spawn(async move {
            stop.cancelled().await;
            closing.cancel();
            over.cancel();
        });
        waiting.await.unwrap();
    }

    struct Client {
        input: WriteHalf<DuplexStream>,
        output: BufReader<ReadHalf<DuplexStream>>,
        stop: CancellationToken,
        ended: JoinHandle<()>,
    }

    impl Client {
        fn new(server: &Server, room: usize) -> Self {
            let (near, far) = tokio::io::duplex(room);
            let stop = CancellationToken::new();
            let ended = tokio::spawn(serve(server.connection(), far, stop.clone()));
            let (output, input) = tokio::io::split(near);
            Self {
                input,
                output: BufReader::new(output),
                stop,
                ended,
            }
        }

        fn live(live: &Live) -> Self {
            let server = builder(live).subscriptions(Arc::new(Subscriptions::default()));
            Self::new(&server.build().unwrap(), 1 << 16)
        }

        async fn send(&mut self, id: u32, method: &str, mut params: Value) {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            self.write(&request).await;
        }

        async fn write(&mut self, message: &Value) {
            let line = format!("{message}\n");
            self.input.write_all(line.as_bytes()).await.unwrap();
        }

        async fn listen(&mut self, id: u32, wanted: Value) {
            let params = json!({"notifications": wanted});
            self.send(id, "subscriptions/listen", params).await;
        }

        async fn next(&mut self) -> Value {
            let mut line = String::new();
            let read = self.output.read_line(&mut line);
            let read = tokio::time::timeout(Duration::from_secs(5), read).await;
            read.expect("the server says nothing").unwrap();
            serde_json::from_str(&line).unwrap()
        }

        /// The next message has this method, and belongs to this subscription.
        async fn hears(&mut self, method: &str, id: u32) -> Value {
            let message = self.next().await;
            assert_eq!(message["method"], method, "{message}");
            let of = &message["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"];
            assert_eq!(of, id, "{message}");
            message
        }

        /// The next message is the answer to this request, so nothing else was sent before it.
        async fn answers(&mut self, id: u32) -> Value {
            self.send(id, "server/discover", json!({})).await;
            let message = self.next().await;
            assert_eq!(message["id"], id, "{message}");
            message
        }
    }

    const OPEN: &str = "notifications/subscriptions/acknowledged";
    const TOOLS: &str = "notifications/tools/list_changed";
    const UPDATED: &str = "notifications/resources/updated";

    fn resource(uri: &str) -> Change {
        Change::Resource {
            uri: uri.to_owned(),
        }
    }

    #[tokio::test]
    async fn a_client_hears_what_it_asked_for_and_can_change() {
        let live = Live::default();
        let mut client = Client::live(&live);
        let about = client.answers(1).await;
        let can = &about["result"]["capabilities"];
        assert_eq!(can["tools"], json!({"listChanged": true}));
        assert_eq!(
            can["resources"],
            json!({"subscribe": true, "listChanged": true})
        );
        assert_eq!(can["prompts"], json!({}));

        let wanted = json!({
            "toolsListChanged": true,
            "promptsListChanged": true,
            "resourceSubscriptions": ["live:a", "fixed:a", "unknown:a"],
        });
        client.listen(2, wanted).await;
        let open = client.hears(OPEN, 2).await;
        let accepted = json!({"toolsListChanged": true, "resourceSubscriptions": ["live:a"]});
        assert_eq!(open["params"]["notifications"], accepted);

        live.0.report(&Change::Resources);
        live.0.report(&resource("live:b"));
        client.answers(3).await;
        live.0.report(&Change::Tools);
        client.hears(TOOLS, 2).await;
        live.0.report(&resource("live:a"));
        assert_eq!(client.hears(UPDATED, 2).await["params"]["uri"], "live:a");
    }

    #[tokio::test]
    async fn a_change_that_happens_often_is_told_once() {
        let live = Live::default();
        let mut client = Client::live(&live);
        client.listen(1, json!({"toolsListChanged": true})).await;
        client.hears(OPEN, 1).await;
        for _ in 0..1000 {
            live.0.report(&Change::Tools);
        }
        client.hears(TOOLS, 1).await;
        client.answers(2).await;
    }

    #[tokio::test]
    async fn a_change_while_the_subscription_opens_is_not_lost() {
        let live = Live::default();
        let server = builder(&live).subscriptions(Arc::new(Subscriptions::default()));
        // So small that the server is still writing its first message when the change comes.
        let mut client = Client::new(&server.build().unwrap(), 16);
        client.listen(1, json!({"toolsListChanged": true})).await;
        let first = client.output.fill_buf();
        let first = tokio::time::timeout(Duration::from_secs(5), first).await;
        first.expect("the server says nothing").unwrap();
        live.0.report(&Change::Tools);
        client.hears(OPEN, 1).await;
        client.hears(TOOLS, 1).await;
    }

    #[tokio::test]
    async fn one_subscription_ends_and_the_other_goes_on() {
        let live = Live::default();
        let mut client = Client::live(&live);
        for id in [1, 2] {
            client.listen(id, json!({"toolsListChanged": true})).await;
            client.hears(OPEN, id).await;
        }
        let params = json!({"requestId": 1});
        let method = "notifications/cancelled";
        client
            .write(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await;
        client.answers(3).await;
        live.0.report(&Change::Tools);
        client.hears(TOOLS, 2).await;
        client.answers(4).await;
    }

    async fn listening() -> Client {
        let mut client = Client::live(&Live::default());
        client.listen(1, json!({"toolsListChanged": true})).await;
        client.hears(OPEN, 1).await;
        client
    }

    /// The server says that it ends the subscription, which ends with a result, and then stops at once.
    async fn ends_well(mut client: Client) {
        // `rmcp` would wait for two seconds or more.
        let start = Instant::now();
        let cancelled = client.hears("notifications/cancelled", 1).await;
        assert_eq!(cancelled["params"]["requestId"], 1);
        let end = client.next().await;
        assert_eq!(end["id"], 1);
        assert_eq!(end["result"]["resultType"], "complete");
        let of = &end["result"]["_meta"]["io.modelcontextprotocol/subscriptionId"];
        assert_eq!(of, 1);
        client.ended.await.unwrap();
        let took = start.elapsed();
        assert!(took < Duration::from_secs(1), "{took:?}");
    }

    #[tokio::test]
    async fn a_subscription_ends_with_a_result_when_the_server_is_told_to_stop() {
        let client = listening().await;
        client.stop.cancel();
        ends_well(client).await;
    }

    #[tokio::test]
    async fn the_end_of_one_connection_leaves_the_others_open() {
        let live = Live::default();
        let server = builder(&live).subscriptions(Arc::new(Subscriptions::default()));
        let server = server.build().unwrap();
        let mut leaves = Client::new(&server, 1 << 16);
        let mut stays = Client::new(&server, 1 << 16);
        for client in [&mut leaves, &mut stays] {
            client.listen(1, json!({"toolsListChanged": true})).await;
            client.hears(OPEN, 1).await;
        }
        leaves.stop.cancel();
        ends_well(leaves).await;
        live.0.report(&Change::Tools);
        stays.hears(TOOLS, 1).await;
        server.closing().cancel();
        stays.hears("notifications/cancelled", 1).await;
        assert_eq!(stays.next().await["result"]["resultType"], "complete");
    }

    #[tokio::test(start_paused = true)]
    async fn a_subscription_with_a_token_ends_after_an_hour() {
        let live = Live::default();
        let server = builder(&live).subscriptions(Arc::new(Subscriptions::default()));
        let server = server.build().unwrap();
        let known = |_: &_| Some(Caller::verified("ana"));
        let mut with_token = Client::new(&server.clone().with_callers(known), 1 << 16);
        let mut without = Client::new(&server, 1 << 16);
        for client in [&mut with_token, &mut without] {
            client.listen(1, json!({"toolsListChanged": true})).await;
            client.hears(OPEN, 1).await;
        }
        tokio::time::sleep(Duration::from_secs(3590)).await;
        live.0.report(&Change::Tools);
        with_token.hears(TOOLS, 1).await;
        without.hears(TOOLS, 1).await;
        tokio::time::sleep(Duration::from_secs(20)).await;
        live.0.report(&Change::Tools);
        with_token.hears("notifications/cancelled", 1).await;
        assert_eq!(with_token.next().await["result"]["resultType"], "complete");
        without.hears(TOOLS, 1).await;
    }

    #[tokio::test]
    async fn without_the_feature_nothing_is_offered() {
        let live = Live::default();
        let mut client = Client::new(&builder(&live).build().unwrap(), 1 << 16);
        let about = client.answers(1).await;
        let can = &about["result"]["capabilities"];
        assert_eq!((&can["tools"], &can["resources"]), (&json!({}), &json!({})));
        client.listen(2, json!({"toolsListChanged": true})).await;
        assert_eq!(client.next().await["error"]["code"], -32601);
    }
}
