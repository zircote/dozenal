//! Work that a tool leaves for a task, with a provider that keeps one job.

#[cfg(test)]
mod later {
    use std::io;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::audit::{AuditLog, Sink};
    use mcpref_core::{
        Answer, Background, CallContext, Caller, Job, JobContext, JobEnd, TaskControl,
        TaskProvider, ToolProvider, Waiting,
    };
    use mcpref_tools::{Ended, Later, Limits, Output, Registry, Text, ToolError, WriteTool};
    use rmcp::ErrorData;
    use rmcp::model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, DetailedTask, ElicitRequestParams,
        InputResponses, JsonObject, Task, TaskStatus,
    };
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tokio::task::JoinHandle;
    use tokio_util::sync::CancellationToken;

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Order {
        /// What to do.
        how: String,
    }

    /// The least that a crate for tasks needs.
    struct Left(Later);

    impl Output for Left {
        const IS_TASK: bool = true;

        fn schema() -> Option<Arc<JsonObject>> {
            None
        }

        fn into_result(self) -> Result<CallToolResult, ToolError> {
            Err(ToolError::new("not a result"))
        }

        fn into_end(self) -> Result<Ended, ToolError> {
            Ok(Ended::Later(self.0))
        }
    }

    async fn obey(how: String, control: Arc<dyn TaskControl>) -> Result<Text, ToolError> {
        match how.as_str() {
            "fail" => return Err(ToolError::new("it does not work")),
            "panic" => drop("private words".parse::<u8>().expect("private words")),
            "wait" | "cancelled" => std::future::pending::<()>().await,
            _ => control.say("half way".to_owned()),
        }
        Ok(Text("done".to_owned()))
    }

    struct Writes;

    impl WriteTool for Writes {
        const NAME: &'static str = "test_write";
        const DESCRIPTION: &'static str = "Writes.";
        type Input = Order;
        type Output = Left;

        fn target(_: &Order) -> String {
            "thing 1".to_owned()
        }

        fn stand_in() -> (Self, Order) {
            let how = "work".to_owned();
            (Self, Order { how })
        }

        async fn run(&self, order: Order, _: CallContext) -> Result<Left, ToolError> {
            let time = if order.how == "wait" { 1 } else { 3600 };
            let time = Duration::from_secs(time);
            Ok(Left(Later::new(time, |_, control| {
                obey(order.how, control)
            })))
        }
    }

    #[derive(Clone, Default)]
    struct Records(Arc<Mutex<Vec<String>>>);

    impl Records {
        /// The outcome, which comes when the thread of the work has ended.
        async fn outcome(&self) -> String {
            let mut tries = 0;
            while self.0.lock().unwrap().is_empty() {
                tries += 1;
                assert!(tries < 1000, "no record came");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            self.0.lock().unwrap().join(" ")
        }
    }

    impl Sink for Records {
        fn append(&mut self, line: &[u8]) -> io::Result<()> {
            let line: Value = serde_json::from_slice(line).unwrap();
            // The record from before the change has no outcome.
            let outcome = line["outcome"].as_str().map(str::to_owned);
            self.0.lock().unwrap().extend(outcome);
            Ok(())
        }
    }

    #[derive(Default)]
    struct Control {
        cancelled: CancellationToken,
        said: Mutex<Vec<String>>,
    }

    impl TaskControl for Control {
        fn ask(&self, _: String, _: ElicitRequestParams) -> Waiting<'_, Option<Value>> {
            Box::pin(std::future::ready(None))
        }

        fn was_answered(&self) -> bool {
            false
        }

        fn say(&self, message: String) {
            self.said.lock().unwrap().push(message);
        }

        fn cancelled(&self) -> Waiting<'_, ()> {
            Box::pin(self.cancelled.cancelled())
        }
    }

    /// Runs one job, or none if it is full.
    #[derive(Default)]
    struct Desk {
        is_full: bool,
        is_cancelled: bool,
        control: Arc<Control>,
        work: Mutex<Option<JoinHandle<JobEnd>>>,
    }

    fn unknown<T: Send + 'static>() -> Answer<'static, T> {
        let error = ErrorData::invalid_params("unknown task", None);
        Box::pin(std::future::ready(Err(error)))
    }

    impl TaskProvider for Desk {
        fn start(&self, job: Job) -> Answer<'_, Option<Task>> {
            assert!(job.writes);
            if self.is_full {
                return Box::pin(std::future::ready(Ok(None)));
            }
            let control = Arc::clone(&self.control) as _;
            let work = tokio::spawn((job.run)(JobContext::new(job.lifetime, control, ())));
            self.work.lock().unwrap().replace(work);
            if self.is_cancelled {
                self.control.cancelled.cancel();
            }
            let now = "2026-01-01T00:00:00Z".to_owned();
            let task = Task::new("1".to_owned(), TaskStatus::Working, now.clone(), now);
            Box::pin(async { Ok(Some(task)) })
        }

        fn get<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, DetailedTask> {
            unknown()
        }

        fn writes<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, bool> {
            unknown()
        }

        fn reply<'a>(&'a self, _: &'a str, _: &'a Caller, _: InputResponses) -> Answer<'a, ()> {
            unknown()
        }

        fn cancel<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, ()> {
            unknown()
        }
    }

    /// Calls the tool, and gives its answer and the outcomes in the audit log.
    async fn call(desk: Arc<Desk>, how: &str) -> (CallToolResponse, Records) {
        let records = Records::default();
        let audit = AuditLog::new(records.clone(), Timestamp::now);
        let mut registry = Registry::new();
        registry.write(Writes);
        let tools = registry.offer(Limits::default(), Some(audit)).unwrap();
        let mut context = CallContext::detached(1, Caller::verified("ana"));
        context.background = Background::new(desk);
        let mut request = CallToolRequestParams::new("test_write");
        request.arguments = json!({"how": how}).as_object().cloned();
        (tools.call(request, context).await.unwrap(), records)
    }

    fn text(result: &CallToolResult) -> Value {
        json!(result)["content"][0]["text"].clone()
    }

    #[tokio::test]
    async fn the_work_ends_as_the_audit_log_says() {
        for (how, outcome, shown) in [
            ("work", "ok", "done"),
            ("fail", "error", "it does not work"),
            ("wait", "timed_out", "took too long"),
            ("panic", "panicked", ""),
            ("cancelled", "cancelled", "cancelled"),
        ] {
            let desk = Arc::new(Desk {
                is_cancelled: how == "cancelled",
                ..Desk::default()
            });
            let (answer, records) = call(Arc::clone(&desk), how).await;
            assert!(matches!(answer, CallToolResponse::Task(_)), "{how}");
            let work = desk.work.lock().unwrap().take().unwrap();
            let end = match work.await.unwrap() {
                JobEnd::Done(result) => text(&result).to_string(),
                JobEnd::Failed(error) => error.message.to_string(),
                JobEnd::Cancelled => "cancelled".to_owned(),
            };
            assert!(end.contains(shown), "{how}: {end}");
            assert!(!end.contains("private"), "{how}: {end}");
            assert_eq!(records.outcome().await, outcome, "{how}");
        }
    }

    #[tokio::test]
    async fn work_that_finds_no_place_is_refused_and_does_not_run() {
        let desk = Arc::new(Desk {
            is_full: true,
            ..Desk::default()
        });
        let (answer, records) = call(Arc::clone(&desk), "work").await;
        let CallToolResponse::Complete(result) = answer else {
            unreachable!()
        };
        assert!(text(&result).to_string().contains("try again"));
        assert_eq!(records.outcome().await, "refused");
        assert!(desk.control.said.lock().unwrap().is_empty());
    }
}
