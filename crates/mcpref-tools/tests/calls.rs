//! What happens to a call that goes well, and to one that does not.

#[cfg(test)]
mod calls {
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::task::Poll;
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::audit::{AuditLog, Sink};
    use mcpref_core::{CallContext, Caller, ToolProvider};
    use mcpref_tools::{
        Limits, ReadTool, Registry, RegistryError, Structured, Text, ToolError, Tools, WriteTool,
    };
    use rmcp::ErrorData;
    use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult, Tool};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tokio_util::sync::CancellationToken;

    /// Tells a tool how to behave.
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Order {
        /// What to do.
        how: String,
        /// More detail.
        #[serde(default)]
        detail: Detail,
    }

    #[derive(Default, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Detail {
        /// A number.
        #[serde(default)]
        size: usize,
        /// Even more detail.
        #[serde(default)]
        inner: Option<Inner>,
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Inner {}

    /// Whether the work of `count` ran.
    static COUNTED: AtomicBool = AtomicBool::new(false);

    /// Whether work that blocks was told to stop.
    static HEARD: AtomicBool = AtomicBool::new(false);

    async fn obey(order: Order, cancelled: CancellationToken) -> Result<Text, ToolError> {
        match order.how.as_str() {
            "fail" => return Err(ToolError::new("no such thing; try another")),
            "complain" => return Err(ToolError::new("é".repeat(100))),
            "panic" => drop("private words".parse::<u8>().expect("private words")),
            "wait" => std::future::pending::<()>().await,
            "block" => std::thread::sleep(Duration::from_millis(400)),
            "count" => COUNTED.store(true, Ordering::SeqCst),
            "listen" => {
                while !cancelled.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                HEARD.store(true, Ordering::SeqCst);
            },
            "soon" => std::thread::sleep(Duration::from_millis(30)),
            _ => {},
        }
        Ok(Text("é".repeat(order.detail.size.max(1))))
    }

    struct Reads;

    impl ReadTool for Reads {
        const NAME: &'static str = "test_read";
        const DESCRIPTION: &'static str = "Reads.";
        const TIME_LIMIT: Duration = Duration::from_millis(100);
        type Input = Order;
        type Output = Text;

        fn sample() -> Order {
            Order {
                how: "work".to_owned(),
                detail: Detail::default(),
            }
        }

        async fn run(&self, order: Order, context: CallContext) -> Result<Text, ToolError> {
            obey(order, context.cancelled).await
        }
    }

    struct Writes;

    impl WriteTool for Writes {
        const NAME: &'static str = "test_write";
        const DESCRIPTION: &'static str = "Writes.";
        const TIME_LIMIT: Duration = Duration::from_millis(100);
        type Input = Order;
        type Output = Text;

        fn target(order: &Order) -> String {
            assert_ne!(order.how, "bad target", "private words");
            "thing 1".to_owned()
        }

        fn stand_in() -> (Self, Order) {
            (Self, Reads::sample())
        }

        async fn run(&self, order: Order, context: CallContext) -> Result<Text, ToolError> {
            obey(order, context.cancelled).await
        }
    }

    #[derive(Clone, Default)]
    struct Records {
        lines: Arc<Mutex<Vec<Value>>>,
        broken: Arc<AtomicBool>,
    }

    impl Sink for Records {
        fn append(&mut self, line: &[u8]) -> io::Result<()> {
            if self.broken.load(Ordering::SeqCst) {
                return Err(io::Error::other("disk full"));
            }
            self.lines
                .lock()
                .unwrap()
                .push(serde_json::from_slice(line).unwrap());
            Ok(())
        }
    }

    impl Records {
        /// The outcomes, after waiting for `count` records.
        async fn outcomes(&self, count: usize) -> Vec<String> {
            let mut tries = 0;
            while self.lines.lock().unwrap().len() < count && tries < 200 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                tries += 1;
            }
            let lines = self.lines.lock().unwrap().clone();
            assert_eq!(lines.len(), count);
            lines
                .iter()
                .filter_map(|line| line["outcome"].as_str().map(str::to_owned))
                .collect()
        }
    }

    fn registry() -> Registry {
        let mut registry = Registry::new();
        registry.read(Reads).write(Writes);
        registry
    }

    fn tools(limits: Limits) -> (Arc<Tools>, Records) {
        let records = Records::default();
        let audit = AuditLog::new(records.clone(), Timestamp::now);
        (
            Arc::new(registry().offer(limits, Some(audit)).unwrap()),
            records,
        )
    }

    fn context() -> CallContext {
        CallContext::detached(1, Caller::claimed("tester"))
    }

    async fn send(
        tools: &Tools,
        name: &str,
        arguments: Value,
        context: CallContext,
    ) -> Result<CallToolResult, ErrorData> {
        let mut request = CallToolRequestParams::new(name.to_owned());
        request.arguments = arguments.as_object().cloned();
        tools.call(request, context).await.map(|response| {
            let CallToolResponse::Complete(result) = response else {
                unreachable!()
            };
            result
        })
    }

    /// Whether the call failed, and its text.
    async fn call(tools: &Tools, name: &'static str, arguments: Value) -> (bool, String) {
        let result = send(tools, name, arguments, context()).await.unwrap();
        let text = result.content[0].as_text().unwrap().text.clone();
        (result.is_error == Some(true), text)
    }

    #[tokio::test]
    async fn a_call_gives_its_result_and_an_error_says_what_to_do() {
        let (tools, _) = tools(Limits::default());
        assert_eq!(
            call(&tools, "test_read", json!({"how": "work"})).await,
            (false, "é".into())
        );
        let failed = call(&tools, "test_read", json!({"how": "fail"})).await;
        assert_eq!(failed, (true, "no such thing; try another".into()));
        let unknown = send(&tools, "nothing", json!({}), context())
            .await
            .unwrap_err();
        assert_eq!(
            (unknown.code.0, &*unknown.message),
            (-32602, "unknown tool: nothing")
        );
    }

    #[tokio::test]
    async fn an_argument_that_does_not_fit_is_named() {
        let (tools, _) = tools(Limits::default());
        for (arguments, message) in [
            (
                json!({"how": "work", "hwo": 1}),
                "unknown argument 'hwo'; this tool takes how, detail",
            ),
            (
                json!({"hwo": 1}),
                "unknown argument 'hwo'; this tool takes how, detail",
            ),
            (
                json!({"how": "work", "detail": {"siez": 1}}),
                "invalid arguments at 'detail.siez': unknown field `siez`, expected `size` or `inner`",
            ),
            (
                json!({"how": "work", "detail": {"inner": {"siez": 1}}}),
                "invalid arguments at 'detail.inner.siez': unknown field `siez`, there are no fields",
            ),
            (json!({}), "invalid arguments: missing field `how`"),
        ] {
            assert_eq!(
                call(&tools, "test_read", arguments).await,
                (true, message.to_owned())
            );
        }
    }

    #[tokio::test]
    async fn a_tool_that_goes_wrong_does_not_stop_the_others() {
        let (tools, _) = tools(Limits::default());
        let (failed, text) = call(&tools, "test_read", json!({"how": "panic"})).await;
        assert!(failed && !text.contains("private"), "{text}");
        let (failed, text) = call(&tools, "test_read", json!({"how": "wait"})).await;
        assert!(failed && text.contains("took too long"), "{text}");
        let limited = Limits {
            calls: 1,
            ..Limits::default()
        };
        let (tools, _) = self::tools(limited);
        for how in ["panic", "wait", "fail"] {
            assert!(call(&tools, "test_read", json!({"how": how})).await.0);
        }
        let mut tries = 0;
        while call(&tools, "test_read", json!({"how": "work"})).await.0 {
            tries += 1;
            assert!(tries < 200, "a call that ended kept its place");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tools_that_block_do_not_hold_up_the_others() {
        let (tools, _) = tools(Limits::default());
        let started = std::time::Instant::now();
        let block = || call(&tools, "test_read", json!({"how": "block"}));
        let work = async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            call(&tools, "test_read", json!({"how": "work"})).await
        };
        let (one, two, three, (failed, text)) = tokio::join!(block(), block(), block(), work);
        assert!(!failed, "{text}");
        assert!(one.0 && two.0 && three.0);
        assert!(
            started.elapsed() < Duration::from_millis(350),
            "the time limit came late"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_tool_that_blocks_is_answered_in_time_and_keeps_its_place() {
        let (tools, _) = tools(Limits {
            calls: 1,
            ..Limits::default()
        });
        let (failed, text) = call(&tools, "test_read", json!({"how": "block"})).await;
        assert!(failed && text.contains("took too long"), "{text}");
        let (failed, text) = call(&tools, "test_read", json!({"how": "work"})).await;
        assert!(failed && text.contains("try again"), "{text}");
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(!call(&tools, "test_read", json!({"how": "work"})).await.0);
    }

    #[tokio::test]
    async fn a_limit_of_no_calls_still_runs_one() {
        let limits = Limits {
            calls: 0,
            ..Limits::default()
        };
        let tools = registry().offer(limits, None).unwrap();
        let (failed, text) = call(&tools, "test_read", json!({"how": "work"})).await;
        assert!(!failed, "{text}");
    }

    #[tokio::test]
    async fn a_call_over_the_limit_is_told_to_try_again() {
        let (tools, _) = tools(Limits {
            calls: 2,
            ..Limits::default()
        });
        let one = call(&tools, "test_read", json!({"how": "wait"}));
        let two = call(&tools, "test_read", json!({"how": "wait"}));
        let three = call(&tools, "test_read", json!({"how": "work"}));
        let (_, _, (failed, text)) = tokio::join!(one, two, three);
        assert!(failed && text.contains("try again"), "{text}");
    }

    #[tokio::test]
    async fn a_long_result_is_refused_for_a_tool_that_reads() {
        let (tools, _) = tools(Limits {
            characters: 10,
            ..Limits::default()
        });
        let order = |size: usize| json!({"how": "work", "detail": {"size": size}});
        assert!(!call(&tools, "test_read", order(10)).await.0);
        let (failed, text) = call(&tools, "test_read", order(11)).await;
        assert!(failed);
        assert_eq!(
            text,
            "the result has 11 characters and the limit is 10; ask for less with its arguments: \
             how, detail"
        );
        assert!(
            !call(&tools, "test_write", order(11)).await.0,
            "the change was made"
        );
    }

    #[tokio::test]
    async fn a_long_error_is_shortened() {
        let (tools, _) = tools(Limits {
            characters: 99,
            ..Limits::default()
        });
        let (failed, text) = call(&tools, "test_read", json!({"how": "complain"})).await;
        assert!(failed && text.contains("100 characters"), "{text}");
        assert!(!text.contains('é'), "{text}");
        let (_, text) = call(&tools, "test_write", json!({"how": "complain"})).await;
        assert_eq!(text, "é".repeat(100), "it may say what was changed");
        let (_, text) = call(&tools, "test_write", json!({"x".repeat(99): 1})).await;
        assert!(!text.contains("xxx"), "{text}");
        let name = "x".repeat(99);
        let unknown = send(&tools, &name, json!({}), context()).await;
        assert!(!unknown.unwrap_err().message.contains("xxx"));
    }

    #[tokio::test]
    async fn a_very_low_limit_keeps_the_short_advice() {
        let limits = Limits {
            characters: 5,
            ..Limits::default()
        };
        let tools = registry().offer(limits, None).unwrap();
        let (_, text) = call(&tools, "test_read", json!({"x": 1})).await;
        assert!(text.starts_with("unknown argument 'x'"), "{text}");
    }

    #[tokio::test]
    async fn each_change_has_a_second_record_however_it_ends() {
        let (tools, records) = tools(Limits::default());
        for how in ["work", "fail", "panic", "wait"] {
            call(&tools, "test_write", json!({"how": how})).await;
        }
        let outcomes = records.outcomes(8).await;
        assert_eq!(outcomes, ["ok", "error", "panicked", "timed_out"]);

        let context = context();
        context.cancelled.cancel();
        let result = send(&tools, "test_write", json!({"how": "wait"}), context)
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
        assert_eq!(records.outcomes(10).await[4], "cancelled");

        let order = json!({"how": "wait"});
        let left = send(&tools, "test_write", order, self::context());
        assert!(
            tokio::time::timeout(Duration::from_millis(20), left)
                .await
                .is_err()
        );
        assert_eq!(records.outcomes(12).await[5], "aborted");
    }

    /// So long that the work and its time limit have both ended when the runtime looks again.
    fn hold_up_this_thread() -> impl Future<Output = ()> {
        std::future::poll_fn(|_| {
            std::thread::sleep(Duration::from_millis(200));
            Poll::Ready(())
        })
    }

    #[tokio::test]
    async fn work_that_ended_is_not_reported_as_stopped() {
        let (tools, records) = tools(Limits::default());
        for _ in 0..10 {
            let work = call(&tools, "test_write", json!({"how": "soon"}));
            let ((failed, text), ()) = tokio::join!(work, hold_up_this_thread());
            assert!(!failed, "{text}");
        }
        assert_eq!(records.outcomes(20).await, ["ok"; 10]);
    }

    #[tokio::test]
    async fn a_change_that_was_stopped_may_have_been_made() {
        let (tools, _) = tools(Limits::default());
        for how in ["wait", "panic"] {
            let (failed, text) = call(&tools, "test_write", json!({"how": how})).await;
            assert!(failed && text.contains("may have been made"), "{text}");
            let (_, text) = call(&tools, "test_read", json!({"how": how})).await;
            assert!(!text.contains("change"), "{text}");
        }
    }

    #[tokio::test]
    async fn a_panic_before_the_work_starts_is_answered() {
        let (tools, records) = tools(Limits::default());
        let (failed, text) = call(&tools, "test_write", json!({"how": "bad target"})).await;
        assert!(failed && text.contains("a fault in the server"), "{text}");
        assert!(
            !text.contains("private") && !text.contains("change"),
            "{text}"
        );
        records.outcomes(0).await;
        assert!(!call(&tools, "test_write", json!({"how": "work"})).await.0);
    }

    #[tokio::test]
    async fn a_change_without_a_record_is_not_made() {
        let (tools, records) = tools(Limits::default());
        records.broken.store(true, Ordering::SeqCst);
        let (failed, _) = call(&tools, "test_write", json!({"how": "work"})).await;
        assert!(failed);
        assert!(!call(&tools, "test_read", json!({"how": "work"})).await.0);
        records.broken.store(false, Ordering::SeqCst);
        assert!(!call(&tools, "test_write", json!({"how": "work"})).await.0);
        assert_eq!(records.outcomes(3).await, ["refused", "ok"]);
    }

    /// A disk that takes its time, until something else in the program could run.
    struct Slow(mpsc::Receiver<()>);

    impl Sink for Slow {
        fn append(&mut self, _: &[u8]) -> io::Result<()> {
            let waited = self.0.recv_timeout(Duration::from_secs(5));
            waited.map_err(|_| io::Error::other("nothing else could run"))
        }
    }

    #[tokio::test]
    async fn a_slow_audit_disk_does_not_hold_up_other_requests() {
        let (go, wait) = mpsc::channel();
        let audit = AuditLog::new(Slow(wait), Timestamp::now);
        let tools = registry().offer(Limits::default(), Some(audit)).unwrap();
        let other = async {
            // One for each record.
            go.send(()).unwrap();
            go.send(()).unwrap();
        };
        let ((failed, text), ()) =
            tokio::join!(call(&tools, "test_write", json!({"how": "work"})), other);
        assert!(!failed, "{text}");
    }

    #[tokio::test]
    async fn an_audit_disk_that_hangs_stops_no_tool_that_reads() {
        let (go, wait) = mpsc::channel();
        let audit = AuditLog::new(Slow(wait), Timestamp::now);
        let limits = Limits {
            calls: 2,
            ..Limits::default()
        };
        let tools = registry().offer(limits, Some(audit)).unwrap();
        let started = std::time::Instant::now();
        let write = || call(&tools, "test_write", json!({"how": "work"}));
        for _ in 0..3 {
            // As many as may run at once, and the read comes while they wait.
            let read = call(&tools, "test_read", json!({"how": "work"}));
            let (one, two, (failed, text)) = tokio::join!(write(), write(), read);
            assert!(!failed, "{text}");
            let told =
                |(failed, text): &(bool, String)| *failed && text.contains("nothing was changed");
            assert!(told(&one) && told(&two), "{one:?} {two:?}");
        }
        // The disk gives up only after five seconds.
        assert!(started.elapsed() < Duration::from_secs(4));
        drop(go);
    }

    #[tokio::test]
    async fn work_that_blocks_can_hear_that_its_time_is_over() {
        let (tools, _) = tools(Limits::default());
        let (failed, text) = call(&tools, "test_read", json!({"how": "listen"})).await;
        assert!(failed && text.contains("took too long"), "{text}");
        let mut tries = 0;
        while !HEARD.load(Ordering::SeqCst) {
            tries += 1;
            assert!(tries < 200, "nobody told it");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_call_cancelled_before_it_starts_changes_nothing() {
        let (tools, records) = tools(Limits::default());
        // Many times, because the work could also be stopped just in time.
        for number in 1..=20 {
            let context = context();
            context.cancelled.cancel();
            let arguments = json!({"how": "count"});
            let result = send(&tools, "test_write", arguments, context).await;
            assert_eq!(result.unwrap().is_error, Some(true));
            let outcomes = records.outcomes(number * 2).await;
            assert!(outcomes.iter().all(|one| one == "cancelled"));
        }
        assert!(!COUNTED.load(Ordering::SeqCst), "the work ran");
    }

    #[tokio::test]
    async fn a_tool_that_writes_is_off_without_an_audit_log() {
        let tools = registry().offer(Limits::default(), None).unwrap();
        assert_eq!(names(&tools.tools()), ["test_read"]);
        let error = send(&tools, "test_write", json!({"how": "work"}), context()).await;
        assert_eq!(error.unwrap_err().message, "unknown tool: test_write");
    }

    #[test]
    fn a_tool_shows_its_schema_and_all_four_annotations() {
        let (tools, _) = tools(Limits::default());
        let shown = serde_json::to_value(tools.tools()).unwrap();
        assert_eq!(
            shown[0]["annotations"],
            json!({
                "readOnlyHint": true, "destructiveHint": false,
                "idempotentHint": true, "openWorldHint": true,
            })
        );
        assert_eq!(
            shown[1]["annotations"],
            json!({
                "readOnlyHint": false, "destructiveHint": true,
                "idempotentHint": false, "openWorldHint": true,
            })
        );
        let schema = &shown[0]["inputSchema"];
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["how"]["description"], "What to do.");
        assert_eq!(schema["required"], json!(["how"]));
    }

    #[test]
    fn every_schema_is_valid_under_the_version_it_names() {
        let mut registry = Registry::new();
        registry.read(Odd::<Nothing, Counted>(std::marker::PhantomData));
        let (tools, _) = tools(Limits::default());
        let odd = registry.offer(Limits::default(), None).unwrap();
        let mut seen = 0;
        for tool in tools.tools().iter().chain(odd.tools().iter()) {
            let tool = serde_json::to_value(tool).unwrap();
            let schemas = ["inputSchema", "outputSchema"].map(|key| &tool[key]);
            for schema in schemas.into_iter().filter(|schema| !schema.is_null()) {
                let version = "https://json-schema.org/draft/2020-12/schema";
                assert_eq!(schema["$schema"], version, "{schema}");
                assert!(jsonschema::draft202012::meta::is_valid(schema), "{schema}");
                assert_eq!(schema["type"], "object", "{schema}");
                seen += 1;
            }
        }
        assert_eq!(seen, 4);
    }

    /// A tool whose types are given.
    struct Odd<I, O>(std::marker::PhantomData<fn() -> (I, O)>);

    impl<I, O> ReadTool for Odd<I, O>
    where
        I: mcpref_tools::Input + Default,
        O: mcpref_tools::Output + Default,
    {
        const NAME: &'static str = "test_odd";
        const DESCRIPTION: &'static str = "Odd.";
        type Input = I;
        type Output = O;

        fn sample() -> I {
            I::default()
        }

        async fn run(&self, _: I, _: CallContext) -> Result<O, ToolError> {
            Ok(O::default())
        }
    }

    #[derive(Default, Serialize, Deserialize, JsonSchema)]
    struct Nothing {}

    #[derive(Serialize, JsonSchema)]
    struct Count {
        /// How many.
        count: u8,
    }

    struct Counted(Structured<Count>);

    impl Default for Counted {
        fn default() -> Self {
            Self(Structured(Count { count: 3 }))
        }
    }

    impl mcpref_tools::Output for Counted {
        fn schema() -> Option<Arc<rmcp::model::JsonObject>> {
            Structured::<Count>::schema()
        }

        fn into_result(self) -> Result<CallToolResult, ToolError> {
            self.0.into_result()
        }
    }

    #[tokio::test]
    async fn structured_data_has_a_schema_and_the_same_json_as_text() {
        let mut registry = Registry::new();
        registry.read(Odd::<Nothing, Counted>(std::marker::PhantomData));
        let tools = registry
            .offer(
                Limits {
                    characters: 5,
                    calls: 1,
                },
                None,
            )
            .unwrap();
        let shown = serde_json::to_value(tools.tools()).unwrap();
        assert_eq!(shown[0]["outputSchema"]["required"], json!(["count"]));
        assert_eq!(shown[0]["inputSchema"]["additionalProperties"], false);
        let (failed, text) = call(&tools, "test_odd", json!({})).await;
        assert!(
            failed && text.contains("no arguments that ask for less"),
            "{text}"
        );

        let mut registry = Registry::new();
        registry.read(Odd::<Nothing, Counted>(std::marker::PhantomData));
        let tools = registry.offer(Limits::default(), None).unwrap();
        let (_, text) = call(&tools, "test_odd", json!({"x": 1})).await;
        assert_eq!(text, "unknown argument 'x'; this tool takes no arguments");
        let result = send(&tools, "test_odd", json!({}), context())
            .await
            .unwrap();
        assert_eq!(result.structured_content, Some(json!({"count": 3})));
        assert_eq!(result.content[0].as_text().unwrap().text, r#"{"count":3}"#);
    }

    /// A result with only the structured part, or one that cannot be made.
    struct Bare(Option<Value>);

    impl mcpref_tools::Output for Bare {
        fn into_result(self) -> Result<CallToolResult, ToolError> {
            let data = self.0.ok_or_else(|| ToolError::new("no JSON"))?;
            let mut result = CallToolResult::structured(data);
            result.content.clear();
            Ok(result)
        }
    }

    impl Default for Bare {
        fn default() -> Self {
            Self(Some(json!({"count": 3})))
        }
    }

    struct Unshown;

    impl WriteTool for Unshown {
        const NAME: &'static str = "test_unshown";
        const DESCRIPTION: &'static str = "Writes.";
        type Input = Nothing;
        type Output = Bare;

        fn target(_: &Nothing) -> String {
            "thing 1".to_owned()
        }

        fn stand_in() -> (Self, Nothing) {
            (Self, Nothing {})
        }

        async fn run(&self, _: Nothing, _: CallContext) -> Result<Bare, ToolError> {
            Ok(Bare(None))
        }
    }

    #[tokio::test]
    async fn a_change_whose_result_cannot_be_shown_was_still_made() {
        let records = Records::default();
        let audit = AuditLog::new(records.clone(), Timestamp::now);
        let mut registry = Registry::new();
        registry.write(Unshown);
        let tools = registry.offer(Limits::default(), Some(audit)).unwrap();
        let (_, text) = call(&tools, "test_unshown", json!({})).await;
        assert!(text.starts_with("the change was made"), "{text}");
        assert_eq!(records.outcomes(2).await, ["ok"]);
    }

    #[tokio::test]
    async fn structured_data_counts_towards_the_limit() {
        let mut registry = Registry::new();
        registry.read(Odd::<Nothing, Bare>(std::marker::PhantomData));
        let limits = Limits {
            characters: 10,
            calls: 1,
        };
        let tools = registry.offer(limits, None).unwrap();
        let (failed, text) = call(&tools, "test_odd", json!({})).await;
        assert!(failed && text.contains("has 11 characters"), "{text}");
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    #[serde(tag = "kind")]
    enum Shape {
        Round { size: u8 },
        Flat { width: u8 },
    }

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Flattened {
        #[serde(flatten)]
        shape: Shape,
    }

    impl Default for Flattened {
        fn default() -> Self {
            let shape = Shape::Round { size: 1 };
            Self { shape }
        }
    }

    #[test]
    fn an_input_that_is_a_choice_between_forms_is_refused() {
        let mut registry = Registry::new();
        registry.read(Odd::<Flattened, Counted>(std::marker::PhantomData));
        let error = registry.offer(Limits::default(), None).err().unwrap();
        assert!(
            error.to_string().contains("put the enum in a field"),
            "{error}"
        );
    }

    #[test]
    fn tools_that_cannot_be_offered_are_refused() {
        let mut twice = Registry::new();
        twice.read(Reads).read(Reads);
        let error = twice.offer(Limits::default(), None).err().unwrap();
        assert_eq!(error, RegistryError::NameTwice { name: "test_read" });

        let mut text = Registry::new();
        text.read(Odd::<String, Counted>(std::marker::PhantomData));
        let error = text
            .offer(Limits::default(), None)
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.starts_with("the input of the tool 'test_odd' cannot be used"),
            "{error}"
        );
        assert!(Registry::new().is_empty());
    }

    /// Clients leave out a tool whose headers break one of these rules, and say so to nobody.
    #[test]
    fn a_header_that_clients_would_not_send_is_refused_at_the_start() {
        macro_rules! input {
            ($name:ident, $($header:literal $field:ident: $type:ty),+) => {
                #[derive(Default, Serialize, Deserialize, JsonSchema)]
                #[serde(deny_unknown_fields)]
                struct $name { $(#[schemars(extend("x-mcp-header" = $header))] $field: $type,)+ }
            };
        }
        input!(Good, "Region" region: String, "Big-Room" room: u8, "Is_Open" open: bool);
        input!(Empty, "" region: String);
        input!(Space, "My Region" region: String);
        input!(Break, "Region\r\nHost" region: String);
        input!(Twice, "Region" region: String, "region" room: u8);
        input!(List, "Region" region: Vec<String>);
        input!(Part, "Region" region: f64);
        #[derive(Default, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        struct Inside {
            regions: Vec<Good>,
        }
        #[derive(Default, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        #[schemars(extend("x-mcp-header" = "All"))]
        struct Whole {}

        fn refused<I: mcpref_tools::Input + Default>() -> Option<String> {
            let mut tools = Registry::new();
            tools.read(Odd::<I, Counted>(std::marker::PhantomData));
            let error = tools.offer(Limits::default(), None).err();
            error.map(|error| error.to_string())
        }
        assert_eq!(refused::<Good>(), None);
        for error in [
            refused::<Empty>(),
            refused::<Space>(),
            refused::<Break>(),
            refused::<Twice>(),
            refused::<List>(),
            refused::<Part>(),
            refused::<Inside>(),
            refused::<Whole>(),
        ] {
            assert!(error.unwrap().contains("x-mcp-header"));
        }
    }

    fn names(tools: &[Tool]) -> Vec<&str> {
        tools.iter().map(|tool| &*tool.name).collect()
    }
}
