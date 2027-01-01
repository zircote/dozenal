//! The safety tests look at the work of a task too.

#[cfg(test)]
mod safety {
    use std::time::Duration;

    use mcpref_core::CallContext;
    use mcpref_tasks::{Task, TaskContext};
    use mcpref_testkit::check;
    use mcpref_tools::{ReadTool, Registry, Text, ToolError, WriteTool};
    use rmcp::model::ElicitRequestParams;
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Nothing {}

    async fn ask(task: TaskContext) -> Result<Text, ToolError> {
        let question = json!({"mode": "form", "message": "Go on?", "requestedSchema": {"type": "object", "properties": {}}});
        let question: ElicitRequestParams = serde_json::from_value(question).unwrap();
        task.ask(|context| Ok(context.input.ask("go", question.clone(), &|_| true)?))
            .await?;
        Ok(Text("done".to_owned()))
    }

    macro_rules! tool {
        ($tool:ident, $name:expr, |$task:ident| $work:expr) => {
            struct $tool;

            impl ReadTool for $tool {
                const NAME: &'static str = $name;
                const DESCRIPTION: &'static str = "Works.";
                type Input = Nothing;
                type Output = Task<Text>;

                fn sample() -> Nothing {
                    Nothing {}
                }

                async fn run(&self, _: Nothing, _: CallContext) -> Result<Task<Text>, ToolError> {
                    let work = |$task: TaskContext| async move { $work };
                    Ok(Task::new(Duration::from_secs(60), work))
                }
            }
        };
    }

    tool!(Works, "test_works", |_task| Ok(Text("done".to_owned())));
    tool!(Asks, "test_asks", |task| ask(task).await);
    tool!(Fails, "test_fails", |_task| Err(ToolError::new(
        "it never works"
    )));
    tool!(Empty, "test_empty", |_task| Ok(Text(String::new())));

    struct Writes;

    impl WriteTool for Writes {
        const NAME: &'static str = "test_writes";
        const DESCRIPTION: &'static str = "Writes.";
        type Input = Nothing;
        type Output = Task<Text>;

        fn target(_: &Nothing) -> String {
            "a thing".to_owned()
        }

        fn stand_in() -> (Self, Nothing) {
            (Self, Nothing {})
        }

        async fn run(&self, _: Nothing, _: CallContext) -> Result<Task<Text>, ToolError> {
            Ok(Task::new(Duration::from_secs(60), ask))
        }
    }

    #[tokio::test]
    async fn good_tasks_pass() {
        let mut registry = Registry::new();
        registry.read(Works).read(Asks).write(Writes);
        let report = check(&registry).await;
        assert_eq!((report.tested, report.faults), (3, Vec::new()));
    }

    #[tokio::test]
    async fn a_task_that_does_not_work_is_a_fault() {
        let mut registry = Registry::new();
        registry.read(Fails).read(Empty);
        assert_eq!(
            check(&registry).await.faults,
            [
                "test_fails: its sample arguments fail: it never works",
                "test_empty: its sample arguments give an empty result",
                "test_empty: a result over the size limit is not refused",
            ]
        );
    }
}
