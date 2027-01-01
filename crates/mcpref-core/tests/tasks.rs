//! What the server does with a provider of tasks.

#[cfg(test)]
mod tasks {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mcpref_core::{
        Answer, Background, BuildError, CallContext, Caller, Identity, Job, JobEnd, Server,
        ServerBuilder, TaskProvider, ToolProvider,
    };
    use rmcp::ErrorData;
    use rmcp::model::{
        CallToolRequestParams, CallToolResponse, CreateTaskResult, DetailedTask, InputResponses,
        JsonObject, Task, TaskPayload, TaskStatus, Tool,
    };
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// Knows one task, and writes down what it is asked.
    #[derive(Default)]
    struct Desk(Mutex<Vec<String>>);

    impl Desk {
        fn note<T>(
            &self,
            what: &str,
            id: &str,
            caller: &Caller,
            answer: T,
        ) -> Result<T, ErrorData> {
            let text = format!("{what} {id} {}", caller.name());
            self.0.lock().unwrap().push(text);
            if id == "broken" {
                return Err(ErrorData::internal_error("no connection", None));
            }
            let unknown = || ErrorData::invalid_params("unknown task", None);
            (id == "one").then_some(answer).ok_or_else(unknown)
        }
    }

    fn task() -> Task {
        let now = || "2026-01-01T00:00:00Z".to_owned();
        Task::new("one", TaskStatus::Working, now(), now())
    }

    impl TaskProvider for Desk {
        fn start(&self, job: Job) -> Answer<'_, Option<Task>> {
            let started = self.note("start", "one", &job.owner, Some(task()));
            Box::pin(std::future::ready(started))
        }

        fn get<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, DetailedTask> {
            let shown = DetailedTask::new(task(), TaskPayload::Working);
            Box::pin(std::future::ready(self.note("get", id, caller, shown)))
        }

        fn writes<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, bool> {
            Box::pin(std::future::ready(self.note("writes", id, caller, true)))
        }

        fn reply<'a>(
            &'a self,
            id: &'a str,
            caller: &'a Caller,
            replies: InputResponses,
        ) -> Answer<'a, ()> {
            let what = format!("reply {}", replies.len());
            Box::pin(std::future::ready(self.note(&what, id, caller, ())))
        }

        fn cancel<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, ()> {
            Box::pin(std::future::ready(self.note("cancel", id, caller, ())))
        }
    }

    /// A tool that always wants a task.
    struct Tools;

    impl ToolProvider for Tools {
        fn tools(&self) -> Vec<Tool> {
            vec![Tool::new("work", "Works", JsonObject::new())]
        }

        fn call(
            &self,
            _: CallToolRequestParams,
            call: CallContext,
        ) -> Answer<'_, CallToolResponse> {
            Box::pin(async move {
                call.background.check()?;
                let job = Job {
                    owner: call.caller.clone(),
                    lifetime: Duration::from_secs(1),
                    writes: false,
                    run: Box::new(|_| Box::pin(std::future::ready(JobEnd::Cancelled))),
                };
                let task = call.background.start(job).await?.unwrap();
                Ok(CreateTaskResult::new(task).into())
            })
        }
    }

    fn builder() -> ServerBuilder {
        ServerBuilder::new(Identity::new("com.example", "test", "1.0.0", "Test").unwrap())
    }

    async fn ask(server: Server, method: &str, mut params: Value, extensions: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "tester", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {"extensions": extensions},
        });
        let (near, far) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let running = rmcp::serve_server(server, far).await.unwrap();
            running.waiting().await
        });
        let (output, mut input) = tokio::io::split(near);
        let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        input
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        let answer = BufReader::new(output).lines().next_line().await.unwrap();
        serde_json::from_str(&answer.unwrap()).unwrap()
    }

    fn takes_tasks() -> Value {
        json!({"io.modelcontextprotocol/tasks": {}})
    }

    #[tokio::test]
    async fn each_method_reaches_the_provider_with_the_caller() {
        let desk = Arc::new(Desk::default());
        let server = builder()
            .tools(Arc::new(Tools))
            .tasks(Arc::clone(&desk) as _);
        let server = server.build().unwrap();
        for (method, params) in [
            ("tools/call", json!({"name": "work"})),
            ("tasks/get", json!({"taskId": "one"})),
            (
                "tasks/update",
                json!({"taskId": "one", "inputResponses": {"a": {"action": "decline"}}}),
            ),
            ("tasks/cancel", json!({"taskId": "one"})),
        ] {
            let answer = ask(server.clone(), method, params, takes_tasks()).await;
            assert!(answer["error"].is_null(), "{method}: {answer}");
            let task = method.starts_with("tools") || method == "tasks/get";
            assert_eq!(answer["result"]["taskId"] == "one", task, "{answer}");
            let is_new = answer["result"]["resultType"] == "task";
            assert_eq!(is_new, method == "tools/call", "{answer}");
            assert!(is_new || answer["result"]["resultType"] == "complete");
        }
        let noted = desk.0.lock().unwrap().clone();
        assert_eq!(
            noted,
            [
                "start one tester",
                "get one tester",
                "reply 1 one tester",
                "cancel one tester"
            ]
        );
        for method in ["tasks/get", "tasks/cancel"] {
            let params = json!({"taskId": "two"});
            let answer = ask(server.clone(), method, params, takes_tasks()).await;
            assert_eq!(answer["error"]["code"], -32602, "{answer}");
        }
    }

    #[tokio::test]
    async fn a_task_needs_a_client_that_takes_it_and_a_server_that_has_it() {
        let with = builder()
            .tools(Arc::new(Tools))
            .tasks(Arc::new(Desk::default()));
        let with = with.build().unwrap();
        let without = builder().tools(Arc::new(Tools)).build().unwrap();
        let call = json!({"name": "work"});
        let answer = ask(with.clone(), "tools/call", call.clone(), json!({})).await;
        assert_eq!(answer["error"]["code"], -32021, "{answer}");
        let answer = ask(without, "tools/call", call, takes_tasks()).await;
        let message = answer["error"]["message"].as_str().unwrap();
        assert!(message.contains("the feature 'tasks'"), "{message}");
        let about = ask(with, "server/discover", json!({}), json!({})).await;
        assert_eq!(about["result"]["capabilities"]["extensions"], takes_tasks());
        assert!(!Background::default().is_offered());
        let shown = format!("{:?}", Background::new(Arc::new(Desk::default())));
        assert_eq!(shown, "Background { is_offered: true, .. }");
    }

    #[tokio::test]
    async fn only_a_known_task_can_belong_to_a_tool_that_writes() {
        let ana = Caller::verified("ana");
        let server = builder()
            .tools(Arc::new(Tools))
            .tasks(Arc::new(Desk::default()));
        let server = server.build().unwrap();
        assert!(server.task_writes("one", &ana).await);
        assert!(!server.task_writes("two", &ana).await);
        // Nobody can tell, so it needs the right to write.
        assert!(server.task_writes("broken", &ana).await);
        let without = builder().build().unwrap();
        assert!(!without.task_writes("one", &ana).await);
    }

    #[test]
    fn tasks_need_tools_and_one_provider() {
        let one = builder().tasks(Arc::new(Desk::default()));
        let two = one.clone().tasks(Arc::new(Desk::default()));
        assert_eq!(one.build().err(), Some(BuildError::TasksWithoutTools));
        assert_eq!(two.build().err(), Some(BuildError::TasksTwice));
    }
}
