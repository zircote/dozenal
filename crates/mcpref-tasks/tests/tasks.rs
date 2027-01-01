//! What a client, its user, and the audit log see of a task.

#[cfg(test)]
mod tasks {
    use std::collections::BTreeMap;
    use std::io;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use jiff::Timestamp;
    use mcpref_core::audit::{AuditLog, Sink};
    use mcpref_core::{
        AskError, Background, BuildError, CallContext, Caller, Identity, Questions, ServerBuilder,
        TaskProvider, ToolProvider, UserInput,
    };
    use mcpref_tasks::{Limits, MaybeTask, MemoryTasks, Task, TaskContext};
    use mcpref_tools::{ReadTool, Registry, Text, ToolError, Tools, WriteTool};
    use rmcp::ErrorData;
    use rmcp::model::{
        CallToolRequestParams, CallToolResponse, ClientCapabilities, ElicitRequestParams,
        ElicitResult, InputRequiredResult,
    };
    use rmcp::service::ServiceExt;
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// The time for work that has to run out of time.
    const SHORT: Duration = Duration::from_millis(300);
    /// The time for a call. A busy computer has to manage an answer in it.
    const CALL: Duration = Duration::from_secs(1);
    const LONG: Duration = Duration::from_secs(3600);

    /// Tells the work how to behave.
    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Order {
        /// What to do.
        how: String,
    }

    /// Asks for a number, as the crate for questions does.
    fn number(context: &CallContext, key: &str) -> Result<u64, ToolError> {
        let fields = json!({"type": "object", "properties": {"number": {"type": "integer"}}});
        let question =
            json!({"mode": "form", "message": "Which number?", "requestedSchema": fields});
        let question = serde_json::from_value(question).unwrap();
        let read = |reply: &ElicitResult| reply.content.as_ref()?["number"].as_u64();
        let is_valid = |reply: &ElicitResult| read(reply).is_some();
        let reply = context.input.ask(key, question, &is_valid)?;
        read(&reply).ok_or_else(|| ToolError::new("no number was given"))
    }

    /// Asks something else.
    fn again(context: &CallContext, key: &str) -> Result<(), ToolError> {
        let page = json!({"mode": "form", "message": "Sure?", "requestedSchema": {"type": "object", "properties": {}}});
        let page = serde_json::from_value(page).unwrap();
        context.input.ask(key, page, &|_| true)?;
        Ok(())
    }

    /// Asks for something on a page of its own.
    fn page(context: &CallContext) -> Result<(), ToolError> {
        let page = json!({"mode": "url", "message": "Sign in", "url": "https://example.com/", "elicitationId": "1"});
        let page = serde_json::from_value(page).unwrap();
        context.input.ask("page", page, &|_| true)?;
        Ok(())
    }

    async fn obey(how: String, task: TaskContext) -> Result<Text, ToolError> {
        match how.as_str() {
            "fail" => return Err(ToolError::new("no such thing; try another")),
            "panic" => drop("private words".parse::<u8>().expect("private words")),
            "wait" => std::future::pending::<()>().await,
            "long" => return Ok(Text("é".repeat(30_000))),
            "block" => std::thread::sleep(SHORT * 4),
            "chat" => {
                std::thread::sleep(SHORT * 4);
                task.say("still at it");
            },
            "elsewhere" => {
                number(task.call(), "a")?;
            },
            // Longer than the call may take.
            "slow" => tokio::time::sleep(CALL * 6 / 5).await,
            "say" => {
                task.say("half way");
                std::future::pending::<()>().await;
            },
            // Blocks, so only the token can tell it.
            "watch" => {
                task.say("half way");
                let start = Instant::now();
                while !task.call().cancelled.is_cancelled() {
                    assert!(start.elapsed() < SHORT * 10, "nobody told the work");
                    std::thread::sleep(Duration::from_millis(5));
                }
            },
            "fail long" => return Err(ToolError::new("é".repeat(30_000))),
            "page" => task.ask(page).await?,
            "both" => {
                let both = task.ask(|context| {
                    let (a, b) = (number(context, "a"), page(context));
                    Ok((a?, b?))
                });
                both.await?;
            },
            // The client cancels, and then the work fails by itself.
            "break" => {
                let answer = task.ask(|context| number(context, "a")).await;
                answer.map_err(|_| ToolError::new("changed 3 of 5; the disk is full"))?;
            },
            "sure" => {
                let work = task.ask(|context| {
                    let _ = number(context, "a");
                    Err::<(), _>(ToolError::new("it cannot work"))
                });
                work.await?;
            },
            "clash" => {
                let both = task.ask(|context| {
                    let (a, b) = (number(context, "a"), again(context, "a"));
                    Ok((a?, b?))
                });
                both.await?;
            },
            "ask" => {
                let both = task.ask(|context| {
                    let (a, b) = (number(context, "a"), number(context, "b"));
                    Ok((a?, b?))
                });
                let (a, b) = both.await?;
                let again = task.ask(|context| number(context, "a")).await?;
                return Ok(Text(format!("{a} {b} {again} {}", "é".repeat(30_000))));
            },
            _ => {},
        }
        Ok(Text("done".to_owned()))
    }

    fn lifetime(how: &str) -> Duration {
        if ["wait", "block", "chat"].contains(&how) {
            SHORT
        } else {
            LONG
        }
    }

    struct Reads;

    impl ReadTool for Reads {
        const NAME: &'static str = "test_read";
        const DESCRIPTION: &'static str = "Reads.";
        const TIME_LIMIT: Duration = CALL;
        type Input = Order;
        type Output = Task<Text>;

        fn sample() -> Order {
            Order {
                how: "work".to_owned(),
            }
        }

        async fn run(&self, order: Order, _: CallContext) -> Result<Task<Text>, ToolError> {
            assert_ne!(order.how, "never", "the tool ran");
            let time = lifetime(&order.how);
            Ok(Task::new(time, |task| obey(order.how, task)))
        }
    }

    struct Writes;

    impl WriteTool for Writes {
        const NAME: &'static str = "test_write";
        const DESCRIPTION: &'static str = "Writes.";
        const TIME_LIMIT: Duration = CALL;
        type Input = Order;
        type Output = MaybeTask<Text>;

        fn target(_: &Order) -> String {
            "thing 1".to_owned()
        }

        fn stand_in() -> (Self, Order) {
            (Self, Reads::sample())
        }

        async fn run(
            &self,
            order: Order,
            context: CallContext,
        ) -> Result<MaybeTask<Text>, ToolError> {
            if order.how == "late" {
                std::thread::sleep(CALL * 6 / 5);
            }
            if order.how == "careless" || context.background.is_offered() {
                let time = lifetime(&order.how);
                let work = |task| obey(order.how, task);
                return Ok(MaybeTask::Later(Task::new(time, work)));
            }
            Ok(MaybeTask::Now(Text("done now".to_owned())))
        }
    }

    /// Waits until something is so, and fails if that takes too long.
    async fn until(is_so: impl AsyncFn() -> bool) {
        let mut tries = 0;
        while !is_so().await {
            tries += 1;
            assert!(tries < 1000, "it never came");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[derive(Clone, Default)]
    struct Records(Arc<Mutex<Vec<Value>>>);

    impl Sink for Records {
        fn append(&mut self, line: &[u8]) -> io::Result<()> {
            let line = serde_json::from_slice(line).unwrap();
            self.0.lock().unwrap().push(line);
            Ok(())
        }
    }

    impl Records {
        fn outcomes(&self) -> Vec<String> {
            let lines = self.0.lock().unwrap().clone();
            let outcomes = lines.iter().filter_map(|line| line["outcome"].as_str());
            outcomes.map(str::to_owned).collect()
        }

        /// The outcome of the only change, once it is there.
        async fn outcome(&self) -> String {
            until(async || !self.outcomes().is_empty()).await;
            let outcomes = self.outcomes();
            assert_eq!(outcomes.len(), 1);
            outcomes[0].clone()
        }
    }

    struct Host {
        tools: Tools,
        tasks: Arc<MemoryTasks>,
        records: Records,
    }

    impl Host {
        fn new(limits: Limits) -> Self {
            let records = Records::default();
            let audit = AuditLog::new(records.clone(), Timestamp::now);
            let mut registry = Registry::new();
            registry.read(Reads).write(Writes);
            let tools = registry.offer(mcpref_tools::Limits::default(), Some(audit));
            Self {
                tools: tools.unwrap(),
                tasks: Arc::new(MemoryTasks::new(limits)),
                records,
            }
        }

        fn context(&self, offers: Value) -> CallContext {
            let mut context = CallContext::detached(1, Caller::verified("ana"));
            context.capabilities = serde_json::from_value::<ClientCapabilities>(offers).unwrap();
            context.background = Background::new(Arc::clone(&self.tasks) as _);
            context
        }

        async fn call(
            &self,
            name: &'static str,
            how: &str,
            offers: Value,
        ) -> Result<Value, ErrorData> {
            self.send(name, how, self.context(offers)).await
        }

        async fn send(
            &self,
            name: &'static str,
            how: &str,
            context: CallContext,
        ) -> Result<Value, ErrorData> {
            let mut request = CallToolRequestParams::new(name);
            request.arguments = json!({"how": how}).as_object().cloned();
            Ok(match self.tools.call(request, context).await? {
                CallToolResponse::Task(task) => json!(task),
                CallToolResponse::Complete(result) => json!(result),
                _ => unreachable!(),
            })
        }

        /// Starts a task and gives its ID.
        async fn start(&self, name: &'static str, how: &str) -> String {
            let task = self
                .call(name, how, json!({"elicitation": {}}))
                .await
                .unwrap();
            assert_eq!(task["resultType"], "task", "{task}");
            task["taskId"].as_str().unwrap().to_owned()
        }

        async fn get(&self, id: &str) -> Value {
            let task = self.tasks.get(id, &Caller::verified("ana")).await;
            json!(task.unwrap())
        }

        /// The task, once it has this status.
        async fn once(&self, id: &str, status: &str) -> Value {
            let mut task = self.get(id).await;
            let mut tries = 0;
            while task["status"] != status {
                tries += 1;
                assert!(tries < 1000, "never {status}: {task}");
                tokio::time::sleep(Duration::from_millis(5)).await;
                task = self.get(id).await;
            }
            task
        }

        /// Waits until the work says this.
        async fn says(&self, id: &str, message: &str) {
            until(async || self.get(id).await["statusMessage"] == message).await;
        }

        async fn cancel(&self, id: &str) {
            let ana = Caller::verified("ana");
            self.tasks.cancel(id, &ana).await.unwrap();
        }

        async fn reply(&self, id: &str, replies: Value) {
            let replies = serde_json::from_value(replies).unwrap();
            let ana = Caller::verified("ana");
            self.tasks.reply(id, &ana, replies).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_task_goes_on_after_its_call_and_gives_the_result() {
        let host = Host::new(Limits::default());
        for (name, how, is_error, text) in [
            ("test_read", "slow", false, "done"),
            ("test_write", "slow", false, "done"),
            ("test_read", "fail", true, "no such thing; try another"),
        ] {
            let id = host.start(name, how).await;
            let task = host.once(&id, "completed").await;
            assert_eq!(task["result"]["isError"] == true, is_error, "{task}");
            assert_eq!(task["result"]["content"][0]["text"], text);
        }
    }

    #[tokio::test]
    async fn a_task_that_breaks_fails_without_its_private_words() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "panic").await;
        let task = host.once(&id, "failed").await;
        assert_eq!(task["error"]["code"], -32603);
        assert_eq!(task["statusMessage"], task["error"]["message"]);
        assert!(!task.to_string().contains("private"), "{task}");
    }

    #[tokio::test]
    async fn each_change_gets_its_second_record_and_nobody_has_to_ask() {
        for (how, outcome) in [
            ("work", "ok"),
            ("fail", "error"),
            ("panic", "panicked"),
            ("wait", "timed_out"),
            // This cannot be stopped, so the change is made after all, and the log says so.
            ("block", "ok"),
        ] {
            let host = Host::new(Limits::default());
            host.start("test_write", how).await;
            assert_eq!(host.records.outcome().await, outcome, "{how}");
        }
        let host = Host::new(Limits::default());
        let id = host.start("test_write", "say").await;
        host.says(&id, "half way").await;
        assert!(host.records.outcomes().is_empty(), "the change still runs");
        host.cancel(&id).await;
        assert_eq!(host.records.outcome().await, "cancelled");
        let task = host.once(&id, "cancelled").await;
        let message = task["statusMessage"].as_str().unwrap();
        assert!(message.contains("may have been made"), "{message}");
    }

    #[test]
    fn a_task_that_runs_when_the_server_stops_is_recorded() {
        let host = Host::new(Limits::default());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let id = host.start("test_write", "say").await;
            // Work that has not begun changes nothing, and is recorded as refused.
            host.says(&id, "half way").await;
        });
        runtime.shutdown_timeout(Duration::from_secs(5));
        assert_eq!(host.records.outcomes(), ["aborted"]);
    }

    #[tokio::test]
    async fn a_task_ends_on_time_and_the_operator_can_allow_less() {
        let host = Host::new(Limits {
            lifetime: Duration::from_millis(20),
            ..Limits::default()
        });
        let id = host.start("test_write", "slow").await;
        assert_eq!(host.records.outcome().await, "timed_out");
        let task = host.once(&id, "failed").await;
        let message = task["error"]["message"].as_str().unwrap();
        assert!(message.contains("took too long"), "{message}");
    }

    #[tokio::test]
    async fn a_task_says_how_long_it_can_be_read_and_is_gone_after_that() {
        let host = Host::new(Limits {
            kept: Duration::from_secs(1),
            ..Limits::default()
        });
        let offers = json!({});
        let task = host.call("test_read", "work", offers).await.unwrap();
        assert_eq!(task["ttlMs"], 3_601_000);
        let id = task["taskId"].as_str().unwrap();
        let ended = host.once(id, "completed").await;
        assert!(ended["ttlMs"].as_u64().unwrap() < 60_000, "{ended}");
        let ana = Caller::verified("ana");
        until(async || host.tasks.get(id, &ana).await.is_err()).await;
        let gone = host.tasks.get(id, &ana).await;
        assert_eq!(gone.unwrap_err().code.0, -32602);
    }

    #[tokio::test]
    async fn too_many_tasks_are_refused_and_one_that_blocks_keeps_its_place() {
        let host = Host::new(Limits {
            tasks: 1,
            ..Limits::default()
        });
        let id = host.start("test_read", "block").await;
        host.once(&id, "failed").await;
        let refused = host.call("test_write", "work", json!({})).await.unwrap();
        assert_eq!(refused["isError"], true);
        let text = refused["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("try again"), "{text}");
        assert_eq!(host.records.outcome().await, "refused");
        let again = async || host.call("test_read", "work", json!({})).await.unwrap();
        until(async || again().await["resultType"] == "task").await;
    }

    #[tokio::test]
    async fn only_the_caller_who_made_a_task_finds_it() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "ask").await;
        let unknown = host.tasks.get("nothing", &Caller::verified("ana")).await;
        let unknown = unknown.unwrap_err();
        for caller in [Caller::verified("ben"), Caller::claimed("ana")] {
            let tasks = &host.tasks;
            assert_eq!(tasks.get(&id, &caller).await.unwrap_err(), unknown);
            let reply = tasks.reply(&id, &caller, BTreeMap::default()).await;
            assert_eq!(reply.unwrap_err(), unknown);
            assert_eq!(tasks.cancel(&id, &caller).await.unwrap_err(), unknown);
        }
        host.once(&id, "input_required").await;
    }

    #[tokio::test]
    async fn the_user_gets_questions_together_and_one_that_is_answered_wrongly_again() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "ask").await;
        let keys = |task: &Value| -> Vec<String> {
            let asked = task["inputRequests"].as_object().unwrap();
            asked.keys().cloned().collect()
        };
        host.once(&id, "input_required").await;
        // They are there one after the other, without a pause between them.
        until(async || keys(&host.get(&id).await).len() == 2).await;
        assert_eq!(keys(&host.get(&id).await), ["a-0", "b-1"]);
        let given = |number: Value| json!({"action": "accept", "content": {"number": number}});
        host.reply(
            &id,
            json!({"a-0": given(json!(1)), "other": given(json!(5))}),
        )
        .await;
        assert_eq!(keys(&host.get(&id).await), ["b-1"]);
        // Neither of these is an answer to the question.
        for (key, next, wrong) in [
            ("b-1", "b-2", given(json!("two"))),
            ("b-2", "b-3", json!(7)),
        ] {
            host.reply(&id, json!({key: wrong})).await;
            let asked = host.once(&id, "input_required").await;
            assert_eq!(keys(&asked), [next]);
        }
        host.reply(&id, json!({"b-3": given(json!(2))})).await;
        // A later question is a new one, also with the same name.
        let asked = host.once(&id, "input_required").await;
        assert_eq!(keys(&asked), ["a-4"]);
        host.reply(&id, json!({"a-4": given(json!(3))})).await;
        let task = host.once(&id, "completed").await;
        let text = task["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("1 2 3 é"), "{}", &text[..40]);
    }

    #[tokio::test]
    async fn a_task_that_waits_for_the_user_can_be_cancelled() {
        let host = Host::new(Limits::default());
        for name in ["test_read", "test_write"] {
            let id = host.start(name, "ask").await;
            host.once(&id, "input_required").await;
            host.cancel(&id).await;
            // Holds up this thread, so that the work ends with its error before the server looks.
            std::thread::sleep(Duration::from_millis(100));
            host.once(&id, "cancelled").await;
            host.cancel(&id).await;
            assert_eq!(host.get(&id).await["status"], "cancelled");
        }
        assert_eq!(host.records.outcome().await, "cancelled");
    }

    #[tokio::test]
    async fn a_client_that_cannot_show_a_question_is_not_asked() {
        let host = Host::new(Limits::default());
        let task = host.call("test_read", "ask", json!({})).await.unwrap();
        let id = task["taskId"].as_str().unwrap();
        let task = host.once(id, "completed").await;
        assert_eq!(task["result"]["isError"], true);
        let text = task["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("cannot show"), "{text}");
    }

    #[tokio::test]
    async fn a_page_goes_only_to_a_client_that_opens_pages() {
        let host = Host::new(Limits::default());
        for (offers, status) in [
            (json!({"elicitation": {}}), "completed"),
            (json!({"elicitation": {"url": {}}}), "input_required"),
        ] {
            let task = host.call("test_read", "page", offers).await.unwrap();
            let task = host.once(task["taskId"].as_str().unwrap(), status).await;
            let is_refused = task.to_string().contains("cannot show");
            assert_eq!(is_refused, status == "completed", "{task}");
        }
    }

    #[tokio::test]
    async fn nothing_is_asked_if_the_client_cannot_show_every_question() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "both").await;
        let task = host.once(&id, "completed").await;
        assert!(task.to_string().contains("cannot show"), "{task}");
    }

    #[tokio::test]
    async fn a_change_that_fails_after_a_cancel_says_what_it_did() {
        let host = Host::new(Limits::default());
        let id = host.start("test_write", "break").await;
        host.once(&id, "input_required").await;
        host.cancel(&id).await;
        // Holds up this thread until the work has ended, so that the server looks after that.
        let start = Instant::now();
        while host.records.outcomes().is_empty() {
            assert!(start.elapsed() < CALL * 10, "the work goes on");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        let task = host.once(&id, "completed").await;
        assert!(task.to_string().contains("changed 3 of 5"), "{task}");
        assert_eq!(host.records.outcome().await, "error");
    }

    #[tokio::test]
    async fn work_that_blocks_learns_that_its_task_was_cancelled() {
        let host = Host::new(Limits::default());
        let id = host.start("test_write", "watch").await;
        host.says(&id, "half way").await;
        host.cancel(&id).await;
        assert_eq!(host.records.outcome().await, "ok");
    }

    /// It may say what was already changed.
    #[tokio::test]
    async fn only_the_long_error_of_a_change_is_kept_whole() {
        let host = Host::new(Limits::default());
        for (name, is_whole) in [("test_read", false), ("test_write", true)] {
            let id = host.start(name, "fail long").await;
            let task = host.once(&id, "completed").await;
            let text = task["result"]["content"][0]["text"].as_str().unwrap();
            assert_eq!(text == "é".repeat(30_000), is_whole, "{name}");
        }
    }

    /// Anybody can claim a name, so the name protects nothing, and a client may change it.
    #[tokio::test]
    async fn who_has_the_id_finds_the_task_of_a_caller_without_a_token() {
        let host = Host::new(Limits::default());
        let mut context = host.context(json!({}));
        context.caller = Caller::claimed("ana");
        let task = host.send("test_read", "say", context).await.unwrap();
        let id = task["taskId"].as_str().unwrap();
        assert!(host.tasks.get(id, &Caller::claimed("ben")).await.is_ok());
    }

    #[tokio::test]
    async fn the_id_of_a_task_is_random() {
        let host = Host::new(Limits::default());
        let mut ids = std::collections::BTreeSet::new();
        for _ in 0..5 {
            let id = host.start("test_read", "work").await;
            // A UUID says with its version that it is made of 122 random bits.
            assert_eq!((id.len(), id.as_bytes()[14]), (36, b'4'), "{id}");
            ids.insert(id);
        }
        assert_eq!(ids.len(), 5);
    }

    #[tokio::test]
    async fn a_task_knows_for_its_owner_whether_it_writes() {
        let host = Host::new(Limits::default());
        for (name, writes) in [("test_read", false), ("test_write", true)] {
            let id = host.start(name, "work").await;
            let known = host.tasks.writes(&id, &Caller::verified("ana")).await;
            assert_eq!(known, Ok(writes));
            let other = host.tasks.writes(&id, &Caller::verified("ben")).await;
            assert_eq!(other.unwrap_err().code.0, -32602);
        }
    }

    #[tokio::test]
    async fn an_error_that_no_answer_can_change_ends_the_task() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "sure").await;
        let task = host.once(&id, "completed").await;
        assert_eq!(task["result"]["content"][0]["text"], "it cannot work");
    }

    #[tokio::test]
    async fn work_that_goes_on_cannot_replace_the_warning() {
        let host = Host::new(Limits::default());
        let id = host.start("test_write", "chat").await;
        host.once(&id, "failed").await;
        assert_eq!(host.records.outcome().await, "ok");
        let task = host.get(&id).await;
        let message = task["statusMessage"].as_str().unwrap();
        assert!(message.contains("may have been made"), "{message}");
    }

    #[tokio::test]
    async fn a_task_that_asks_through_its_call_learns_the_right_way() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "elsewhere").await;
        let task = host.once(&id, "completed").await;
        let text = task["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("ask through the task"), "{text}");
    }

    #[tokio::test]
    async fn a_task_that_comes_too_late_is_not_started() {
        let host = Host::new(Limits::default());
        let answer = host.call("test_write", "late", json!({})).await.unwrap();
        assert_eq!(answer["isError"], true, "{answer}");
        assert_eq!(host.records.outcome().await, "timed_out");
    }

    /// The work is ready to be a task at the moment when the client gives up.
    #[tokio::test]
    async fn a_cancelled_call_starts_no_task_that_nobody_knows() {
        let host = Host::new(Limits::default());
        let context = host.context(json!({}));
        let cancelled = context.cancelled.clone();
        let mut call = std::pin::pin!(host.send("test_read", "work", context));
        tokio::select! {
            biased;
            _ = &mut call => unreachable!("the runtime could not see the end of the work yet"),
            () = std::future::ready(()) => {},
        }
        // Nothing else runs on this thread, so the end of the work and the cancel are seen together.
        std::thread::sleep(CALL / 2);
        cancelled.cancel();
        let answer = call.await.unwrap();
        assert_eq!(answer["isError"], true, "{answer}");
    }

    #[tokio::test]
    async fn two_questions_with_one_key_are_a_fault_and_not_asked() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "clash").await;
        let task = host.once(&id, "completed").await;
        let text = task["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("'a'"), "{text}");
    }

    /// Questions that were all answered before the task.
    struct Answered;

    impl Questions for Answered {
        fn ask(
            &self,
            _: &str,
            _: ElicitRequestParams,
            _: &dyn Fn(&ElicitResult) -> bool,
        ) -> Result<ElicitResult, AskError> {
            Err(AskError::Waiting)
        }

        fn is_waiting(&self) -> bool {
            false
        }

        fn was_answered(&self) -> bool {
            true
        }

        fn result(&self) -> Result<InputRequiredResult, ErrorData> {
            Err(ErrorData::internal_error("not asked", None))
        }
    }

    #[tokio::test]
    async fn a_long_result_is_kept_if_the_user_answered_before_the_task() {
        let host = Host::new(Limits::default());
        let mut context = host.context(json!({}));
        context.input = UserInput::new(Arc::new(Answered));
        let task = host.send("test_read", "long", context).await.unwrap();
        let task = host
            .once(task["taskId"].as_str().unwrap(), "completed")
            .await;
        let text = task["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(text.chars().count(), 30_000);
    }

    #[tokio::test]
    async fn a_long_result_is_refused_and_a_message_shows_how_far_the_work_is() {
        let host = Host::new(Limits::default());
        let id = host.start("test_read", "long").await;
        let task = host.once(&id, "completed").await;
        assert_eq!(task["result"]["isError"], true);
        let text = task["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("the limit is 25000"), "{text}");
        let id = host.start("test_read", "say").await;
        host.says(&id, "half way").await;
    }

    /// Sends requests to a server over a pipe, and gives the answers in the same order.
    async fn talk(host: Host, is_on: bool, requests: &[(&str, Value, bool)]) -> Vec<Value> {
        let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
        let mut server = ServerBuilder::new(identity).tools(Arc::new(host.tools));
        if is_on {
            server = server.tasks(host.tasks);
        }
        let server = server.build().unwrap();
        let (near, far) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move { server.serve(far).await.unwrap().waiting().await });
        let (output, mut input) = tokio::io::split(near);
        let mut output = BufReader::new(output).lines();
        let mut answers = Vec::new();
        for (method, params, offers) in requests {
            let mut params = params.clone();
            let extensions = if *offers {
                json!({"io.modelcontextprotocol/tasks": {}})
            } else {
                json!({})
            };
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {"extensions": extensions},
            });
            let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
            input
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            let answer = output.next_line().await.unwrap().unwrap();
            answers.push(serde_json::from_str(&answer).unwrap());
        }
        answers
    }

    fn order(name: &str, how: &str) -> Value {
        json!({"name": name, "arguments": {"how": how}})
    }

    #[tokio::test]
    async fn a_client_that_takes_no_tasks_gets_none() {
        let host = Host::new(Limits::default());
        let records = host.records.clone();
        let requests = [
            ("tools/call", order("test_read", "never"), false),
            ("tools/call", order("test_write", "careless"), false),
            ("tools/call", order("test_write", "work"), false),
            ("tasks/get", json!({"taskId": "a"}), false),
            ("server/discover", json!({}), false),
            ("tasks/get", json!({"taskId": "a"}), true),
            ("tools/call", order("test_write", "work"), true),
        ];
        let answers = talk(host, true, &requests).await;
        for number in [0, 1, 3] {
            let error = &answers[number]["error"];
            assert_eq!(error["code"], -32021, "{number}: {error}");
            let needs = &error["data"]["requiredCapabilities"]["extensions"];
            assert_eq!(needs, &json!({"io.modelcontextprotocol/tasks": {}}));
        }
        assert_eq!(answers[2]["result"]["content"][0]["text"], "done now");
        assert_eq!(records.outcomes()[..2], ["refused", "ok"]);
        let offered = &answers[4]["result"]["capabilities"]["extensions"];
        assert_eq!(offered, &json!({"io.modelcontextprotocol/tasks": {}}));
        assert_eq!(answers[5]["error"]["code"], -32602);
        assert_eq!(answers[6]["result"]["resultType"], "task");
    }

    #[tokio::test]
    async fn a_server_without_tasks_says_so() {
        let requests = [
            ("tools/call", order("test_read", "never"), true),
            ("tasks/get", json!({"taskId": "a"}), true),
            (
                "tasks/update",
                json!({"taskId": "a", "inputResponses": {}}),
                true,
            ),
            ("tasks/cancel", json!({"taskId": "a"}), true),
        ];
        let answers = talk(Host::new(Limits::default()), false, &requests).await;
        let error = answers[0]["error"]["message"].as_str().unwrap();
        assert!(error.contains("the feature 'tasks'"), "{error}");
        for answer in &answers[1..] {
            assert_eq!(answer["error"]["code"], -32601, "{answer}");
        }
    }

    #[test]
    fn tasks_need_tools_and_one_provider() {
        let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
        let tasks = || Arc::new(MemoryTasks::default());
        let one = ServerBuilder::new(identity).tasks(tasks());
        let two = one.clone().tasks(tasks());
        assert_eq!(one.build().err(), Some(BuildError::TasksWithoutTools));
        assert_eq!(two.build().err(), Some(BuildError::TasksTwice));
    }
}
