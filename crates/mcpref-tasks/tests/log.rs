//! What the log says about tasks. This is a program with one test, because a program has one log.

#[cfg(test)]
mod log {
    use std::io;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::log::subscriber;
    use mcpref_core::{Background, CallContext, Caller, TaskProvider, ToolProvider};
    use mcpref_tasks::{MemoryTasks, Task};
    use mcpref_tools::{Limits, ReadTool, Registry, Text, ToolError, Tools};
    use rmcp::model::{CallToolRequestParams, CallToolResponse};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tracing::level_filters::LevelFilter;

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Order {
        /// What to do.
        how: String,
    }

    struct Works;

    async fn obey(how: String) -> Result<Text, ToolError> {
        match how.as_str() {
            "fail" => return Err(ToolError::new("no")),
            "panic" => drop("words".parse::<u8>().unwrap()),
            "wait" | "stay" => std::future::pending::<()>().await,
            _ => {},
        }
        Ok(Text("done".to_owned()))
    }

    impl ReadTool for Works {
        const NAME: &'static str = "test_work";
        const DESCRIPTION: &'static str = "Works.";
        type Input = Order;
        type Output = Task<Text>;

        fn sample() -> Order {
            Order {
                how: "work".to_owned(),
            }
        }

        async fn run(&self, order: Order, _: CallContext) -> Result<Task<Text>, ToolError> {
            let time = if order.how == "wait" { 1 } else { 60 };
            Ok(Task::new(Duration::from_secs(time), |_| obey(order.how)))
        }
    }

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Starts a task, and waits until it has this status.
    async fn see(tools: &Tools, tasks: &Arc<MemoryTasks>, how: &str, status: &str) {
        let ana = Caller::verified("ana");
        let mut context = CallContext::detached(1, ana.clone());
        context.background = Background::new(Arc::clone(tasks) as _);
        let mut request = CallToolRequestParams::new("test_work");
        request.arguments = json!({"how": how}).as_object().cloned();
        let CallToolResponse::Task(task) = tools.call(request, context).await.unwrap() else {
            unreachable!()
        };
        let id = json!(task)["taskId"].as_str().unwrap().to_owned();
        if how == "stay" {
            tasks.cancel(&id, &ana).await.unwrap();
        }
        let mut tries = 0;
        while json!(tasks.get(&id, &ana).await.unwrap())["status"] != status {
            tries += 1;
            assert!(tries < 1000, "{how}: never {status}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn the_log_says_how_each_task_ended() {
        let log = Lines::default();
        let receiver = subscriber(LevelFilter::INFO, log.clone(), Timestamp::now);
        tracing::subscriber::set_global_default(receiver).unwrap();
        let mut registry = Registry::new();
        registry.read(Works);
        let tools = registry.offer(Limits::default(), None).unwrap();
        let tasks = Arc::new(MemoryTasks::default());
        for (how, status) in [
            ("work", "completed"),
            ("fail", "completed"),
            ("wait", "failed"),
            ("panic", "failed"),
            ("stay", "cancelled"),
        ] {
            see(&tools, &tasks, how, status).await;
        }
        let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let ends: Vec<Value> = lines
            .filter(|line: &Value| line["event"] == "task_finished")
            .map(|line| line["outcome"].clone())
            .collect();
        let want = ["ok", "error", "timed_out", "panicked", "cancelled"];
        assert_eq!(ends, want, "{text}");
    }
}
