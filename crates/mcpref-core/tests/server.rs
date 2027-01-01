//! The server, as a client on the other end of a pipe sees it.

#[cfg(test)]
mod server {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mcpref_core::{
        Answer, AskError, BuildError, CallContext, Change, Changes, CompletionProvider,
        ExtensionProvider, Identity, InputProvider, Listener, PromptProvider, Questions,
        ResourceProvider, Round, Server, ServerBuilder, SkillProvider, SubscriptionProvider,
        ToolProvider,
    };
    use rmcp::ErrorData;
    use rmcp::model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, CompletionInfo, ContentBlock,
        ElicitRequestParams, ElicitResult, ErrorCode, GetPromptRequestParams, GetPromptResponse,
        GetPromptResult, InputRequiredResult, JsonObject, Prompt, PromptArgument,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
        ResourceContents, ResourceTemplate, Skill, SkillFrontmatter, SkillResources,
        SubscriptionFilter, Tool,
    };
    use rmcp::service::SubscriptionContext;
    use serde_json::{Value, json};
    use std::pin::Pin;
    use tokio::io::{
        AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
    };
    use tokio_util::sync::CancellationToken;

    use tokio::sync::Notify;

    #[derive(Default)]
    struct Tools {
        /// Is told when the tool `wait` sees that it was cancelled.
        stopped: Arc<Notify>,
    }

    /// Reports values that do not grow, and one after its answer.
    async fn report_too_much(
        context: CallContext,
        stopped: Arc<Notify>,
    ) -> Result<CallToolResponse, ErrorData> {
        for done in [1.0, 1.0, 0.5, f64::NAN, 2.0, f64::INFINITY] {
            context.progress.report(done, None).await;
        }
        tokio::spawn(async move {
            stopped.notified().await;
            context.progress.report(3.0, None).await;
            stopped.notify_one();
        });
        Ok(CallToolResult::success(Vec::new()).into())
    }

    impl ToolProvider for Tools {
        fn tools(&self) -> Vec<Tool> {
            let names = (0..150).rev().map(|number| format!("tool_{number:03}"));
            names
                .map(|name| Tool::new(name, "A tool", JsonObject::new()))
                .collect()
        }

        fn call(
            &self,
            request: CallToolRequestParams,
            context: CallContext,
        ) -> Answer<'_, CallToolResponse> {
            if request.name == "wait" {
                return Box::pin(until_cancelled(context, &self.stopped));
            }
            if request.name == "tool_002" {
                return Box::pin(report_too_much(context, Arc::clone(&self.stopped)));
            }
            Box::pin(async move {
                context.progress.report(1.0, Some(2.0)).await;
                let text = format!("{} for {}", request.name, context.caller.name());
                Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
            })
        }
    }

    /// Lists these resources, and owns every URI with this start.
    struct Shelf(&'static str, &'static [&'static str]);

    impl ResourceProvider for Shelf {
        fn resources(&self) -> Vec<Resource> {
            self.1.iter().map(|uri| Resource::new(*uri, *uri)).collect()
        }

        fn templates(&self) -> Vec<ResourceTemplate> {
            vec![ResourceTemplate::new(format!("{}{{name}}", self.0), "all")]
        }

        fn owns(&self, uri: &str) -> bool {
            uri.starts_with(self.0)
        }

        fn values(
            &self,
            template: &str,
            name: &str,
            given: &BTreeMap<String, String>,
        ) -> Option<Vec<String>> {
            let known = template.starts_with(self.0) && name == "name";
            known.then(|| given.values().cloned().collect())
        }

        fn read(
            &self,
            request: ReadResourceRequestParams,
            _: CallContext,
        ) -> Answer<'_, ReadResourceResponse> {
            let text = ResourceContents::text(self.0, request.uri);
            Box::pin(async move { Ok(ReadResourceResult::new(vec![text]).into()) })
        }
    }

    /// Two skills whose files are on a shelf, one of which is not in the list.
    struct Skills(&'static str);

    impl SkillProvider for Skills {
        fn skills(&self) -> Vec<Skill> {
            self.skill(self.0).into_iter().collect()
        }

        fn skill(&self, uri: &str) -> Option<Skill> {
            let name = uri.strip_suffix("/SKILL.md")?.rsplit('/').next()?;
            let about = SkillFrontmatter::new(name, "Test");
            uri.starts_with("skill://")
                .then(|| Skill::new(uri, about, SkillResources::Dynamic))
        }

        fn folder(&self, uri: &str) -> Option<Vec<Resource>> {
            let names = ["b", "a"].into_iter();
            let inside = names.map(|name| Resource::new(format!("{uri}/{name}"), name));
            uri.starts_with("skill://").then(|| inside.collect())
        }
    }

    /// One prompt with this name, and an argument `who`.
    struct Greeting(&'static str);

    impl PromptProvider for Greeting {
        fn prompts(&self) -> Vec<Prompt> {
            let who = vec![PromptArgument::new("who")];
            vec![Prompt::new(self.0, None::<&str>, Some(who))]
        }

        fn get(&self, _: GetPromptRequestParams, _: CallContext) -> Answer<'_, GetPromptResponse> {
            let result = GetPromptResult::default().with_description(self.0);
            Box::pin(async move { Ok(result.into()) })
        }
    }

    /// Suggests the text as it was typed, and the number of values.
    struct Echo;

    impl CompletionProvider for Echo {
        fn check(&self, context: &CallContext) -> Result<(), ErrorData> {
            let is_busy = context.caller.name() == "busy";
            let refused = ErrorData::new(ErrorCode(-32000), "too many", None);
            (!is_busy).then_some(()).ok_or(refused)
        }

        fn complete(
            &self,
            typed: &str,
            values: Vec<String>,
            _: &CallContext,
        ) -> Result<CompletionInfo, ErrorData> {
            let mut values = values;
            values.push(typed.to_owned());
            CompletionInfo::new(values).map_err(|error| ErrorData::internal_error(error, None))
        }
    }

    struct Extension(&'static str, &'static [&'static str]);

    impl ExtensionProvider for Extension {
        fn identifier(&self) -> &'static str {
            self.0
        }

        fn methods(&self) -> &'static [&'static str] {
            self.1
        }

        fn handle(
            &self,
            method: &'static str,
            params: Option<Value>,
            _: CallContext,
        ) -> Answer<'_, JsonObject> {
            Box::pin(async move {
                let params = params.ok_or_else(|| ErrorData::invalid_params("no params", None))?;
                Ok(JsonObject::from_iter([
                    ("method".to_owned(), Value::from(method)),
                    ("given".to_owned(), params["given"].clone()),
                ]))
            })
        }
    }

    fn builder() -> ServerBuilder {
        let identity = Identity::new("com.example", "test", "1.2.3", "A test server").unwrap();
        ServerBuilder::new(identity)
    }

    async fn until_cancelled(
        context: CallContext,
        stopped: &Notify,
    ) -> Result<CallToolResponse, ErrorData> {
        context.cancelled.cancelled().await;
        stopped.notify_one();
        Err(ErrorData::internal_error("stopped", None))
    }

    struct Client {
        lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
        out: WriteHalf<DuplexStream>,
    }

    impl Client {
        fn connect(server: Server) -> Self {
            let (near, far) = tokio::io::duplex(1 << 20);
            tokio::spawn(async move {
                rmcp::serve_server(server, far)
                    .await
                    .ok()?
                    .waiting()
                    .await
                    .ok()
            });
            let (read, out) = tokio::io::split(near);
            Self {
                lines: BufReader::new(read).lines(),
                out,
            }
        }

        async fn send(&mut self, message: Value) {
            self.out
                .write_all(format!("{message}\n").as_bytes())
                .await
                .unwrap();
        }

        async fn next(&mut self) -> Value {
            serde_json::from_str(&self.lines.next_line().await.unwrap().unwrap()).unwrap()
        }

        /// Sends a request with complete metadata, and returns the answer.
        async fn ask(&mut self, method: &str, params: Value) -> Value {
            self.send(request(method, params)).await;
            self.next().await
        }
    }

    fn request(method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "tester", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    }

    #[tokio::test]
    async fn discover_gives_the_version_capabilities_and_identity() {
        let server = builder()
            .instructions("Use it well")
            .tools(Arc::new(Tools::default()))
            .build()
            .unwrap();
        let answer = Client::connect(server)
            .ask("server/discover", json!({}))
            .await;
        let result = &answer["result"];
        assert_eq!(result["supportedVersions"], json!(["2026-07-28"]));
        assert_eq!(result["capabilities"], json!({"tools": {}}));
        assert_eq!(result["instructions"], "Use it well");
        assert_eq!(result["cacheScope"], "private");
        assert!(result["ttlMs"].is_u64());
        let about = &result["_meta"]["io.modelcontextprotocol/serverInfo"];
        assert_eq!(about["name"], "com.example/test");
        assert_eq!(about["version"], "1.2.3");
        assert_eq!(about["description"], "A test server");
    }

    #[tokio::test]
    async fn a_method_with_no_provider_is_not_found_and_not_advertised() {
        let mut client = Client::connect(builder().build().unwrap());
        let discover = client.ask("server/discover", json!({})).await;
        assert_eq!(discover["result"]["capabilities"], json!({}));
        for (method, params) in [
            ("tools/list", json!({})),
            ("tools/call", json!({"name": "x"})),
            ("prompts/list", json!({})),
            ("prompts/get", json!({"name": "x"})),
            ("resources/list", json!({})),
            ("resources/templates/list", json!({})),
            ("resources/read", json!({"uri": "file:///x"})),
            (
                "completion/complete",
                json!({"ref": {"type": "ref/prompt", "name": "x"}, "argument": {"name": "a", "value": "b"}}),
            ),
            ("subscriptions/listen", json!({"notifications": {}})),
            ("tasks/get", json!({"taskId": "x"})),
            ("skills/list", json!({})),
            ("skills/get", json!({"uri": "skill://a/SKILL.md"})),
            ("resources/directory/read", json!({"uri": "skill://a"})),
            ("logging/setLevel", json!({"level": "info"})),
            ("events/list", json!({})),
            ("ping", json!({})),
        ] {
            let answer = client.ask(method, params).await;
            assert_eq!(answer["error"]["code"], -32601, "{method}: {answer}");
        }
    }

    #[tokio::test]
    async fn another_version_is_refused_and_the_supported_one_is_named() {
        let mut client = Client::connect(builder().build().unwrap());
        for version in ["2025-11-25", "2099-01-01"] {
            let mut message = request("server/discover", json!({}));
            message["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] = version.into();
            client.send(message).await;
            let answer = client.next().await;
            assert_eq!(answer["error"]["code"], -32022, "{answer}");
            assert_eq!(answer["error"]["data"]["supported"], json!(["2026-07-28"]));
        }
    }

    #[tokio::test]
    async fn initialize_is_refused_and_the_supported_version_is_named() {
        let old = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "old", "version": "1"}}});
        let mut client = Client::connect(builder().build().unwrap());
        client.send(old).await;
        let answer = client.next().await;
        assert_eq!(answer["error"]["code"], -32022, "{answer}");
        assert_eq!(answer["error"]["data"]["supported"], json!(["2026-07-28"]));
    }

    #[tokio::test]
    async fn a_request_that_lacks_metadata_is_refused() {
        let mut client =
            Client::connect(builder().tools(Arc::new(Tools::default())).build().unwrap());
        for field in ["protocolVersion", "clientCapabilities"] {
            let mut message = request("tools/list", json!({}));
            let meta = message["params"]["_meta"].as_object_mut().unwrap();
            meta.remove(&format!("io.modelcontextprotocol/{field}"))
                .unwrap();
            client.send(message).await;
            let answer = client.next().await;
            assert_eq!(answer["error"]["code"], -32602, "{answer}");
        }
    }

    #[tokio::test]
    async fn tools_are_listed_in_order_over_pages_with_caching_hints() {
        let mut client =
            Client::connect(builder().tools(Arc::new(Tools::default())).build().unwrap());
        let first = client.ask("tools/list", json!({})).await["result"].take();
        assert_eq!(first["tools"].as_array().unwrap().len(), 100);
        assert_eq!(first["tools"][0]["name"], "tool_000");
        assert_eq!(first["cacheScope"], "private");
        assert!(first["ttlMs"].is_u64());
        let next = json!({"cursor": first["nextCursor"]});
        let last = client.ask("tools/list", next).await["result"].take();
        assert_eq!(last["tools"][0]["name"], "tool_100");
        assert_eq!(last["tools"].as_array().unwrap().len(), 50);
        assert!(last.get("nextCursor").is_none());
        for hint in ["cacheScope", "ttlMs"] {
            assert_eq!(last[hint], first[hint], "{hint}");
        }
    }

    #[tokio::test]
    async fn every_client_gets_the_same_lists() {
        let server = builder()
            .tools(Arc::new(Tools::default()))
            .resources(Arc::new(Shelf("b:", &["b:2", "b:1"])))
            .resources(Arc::new(Shelf("a:", &["a:1"])))
            .prompts(Arc::new(Greeting("b")))
            .prompts(Arc::new(Greeting("a")))
            .build()
            .unwrap();
        let mut one = Client::connect(server.clone());
        let mut other = Client::connect(server);
        for kind in ["tools", "resources", "prompts"] {
            let method = format!("{kind}/list");
            let list = one.ask(&method, json!({})).await;
            assert!(list["result"][kind].is_array(), "{list}");
            assert_eq!(list, other.ask(&method, json!({})).await);
        }
    }

    #[tokio::test]
    async fn a_call_reports_progress_and_knows_who_called() {
        let mut client =
            Client::connect(builder().tools(Arc::new(Tools::default())).build().unwrap());
        let mut message = request("tools/call", json!({"name": "tool_001"}));
        message["params"]["_meta"]["progressToken"] = "p1".into();
        client.send(message).await;
        let progress = client.next().await;
        assert_eq!(progress["method"], "notifications/progress");
        assert_eq!(progress["params"]["progressToken"], "p1");
        assert_eq!(progress["params"]["progress"].as_f64(), Some(1.0));
        assert_eq!(progress["params"]["total"].as_f64(), Some(2.0));
        let answer = client.next().await;
        assert_eq!(
            answer["result"]["content"][0]["text"],
            "tool_001 for tester"
        );
    }

    #[tokio::test]
    async fn progress_only_grows_and_ends_with_the_answer() {
        let stopped = Arc::new(Notify::new());
        let tools = Tools {
            stopped: Arc::clone(&stopped),
        };
        let mut client = Client::connect(builder().tools(Arc::new(tools)).build().unwrap());
        let mut message = request("tools/call", json!({"name": "tool_002"}));
        message["params"]["_meta"]["progressToken"] = 7.into();
        client.send(message).await;
        for want in [1.0, 2.0] {
            let progress = client.next().await;
            assert_eq!(progress["params"]["progressToken"], 7, "{progress}");
            assert_eq!(progress["params"]["progress"].as_f64(), Some(want));
        }
        assert!(client.next().await["result"].is_object());
        // The tool left something running that reports once more.
        stopped.notify_one();
        tokio::task::yield_now().await;
        stopped.notified().await;
        let next = client.ask("server/discover", json!({})).await;
        assert!(next["result"].is_object(), "{next}");
    }

    #[tokio::test]
    async fn every_result_has_its_type_and_says_how_long_it_counts() {
        let server = builder()
            .tools(Arc::new(Tools::default()))
            .resources(Arc::new(Shelf("a:", &["a:1"])))
            .prompts(Arc::new(Greeting("hello")))
            .completion(Arc::new(Echo))
            .build();
        let mut client = Client::connect(server.unwrap());
        let of = json!({"type": "ref/prompt", "name": "hello"});
        let argument = json!({"name": "who", "value": ""});
        for (method, params, is_kept) in [
            ("server/discover", json!({}), true),
            ("tools/list", json!({}), true),
            ("prompts/list", json!({}), true),
            ("resources/list", json!({}), true),
            ("resources/templates/list", json!({}), true),
            ("resources/read", json!({"uri": "a:1"}), true),
            ("prompts/get", json!({"name": "hello"}), false),
            ("tools/call", json!({"name": "tool_001"}), false),
            (
                "completion/complete",
                json!({"ref": of, "argument": argument}),
                false,
            ),
        ] {
            let answer = client.ask(method, params).await;
            assert_eq!(answer["id"], 1, "{method}");
            let result = &answer["result"];
            assert_eq!(result["resultType"], "complete", "{method}: {answer}");
            let hints = (result["ttlMs"].is_u64(), result["cacheScope"] == "private");
            assert_eq!(hints, (is_kept, is_kept), "{method}: {answer}");
        }
    }

    #[test]
    fn an_extension_needs_a_name_with_a_prefix() {
        let refused = |identifier| {
            let extension = Extension(identifier, &[]);
            let built = builder().extension(Arc::new(extension)).build();
            built.err() == Some(BuildError::Identifier { identifier })
        };
        for good in ["com.example/echo", "a/b", "x-1.y/a_b.c-d", "com.example/1"] {
            assert!(!refused(good), "{good}");
        }
        for bad in [
            "echo",
            "/echo",
            "com.example/",
            "com..example/a",
            "1com/a",
            "com-/a",
            "com.example/-a",
            "com.example/a b",
            "com.example/a/b",
        ] {
            assert!(refused(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn cancelling_a_request_reaches_the_tool() {
        let stopped = Arc::new(Notify::new());
        let tools = Tools {
            stopped: Arc::clone(&stopped),
        };
        let mut client = Client::connect(builder().tools(Arc::new(tools)).build().unwrap());
        client
            .send(request("tools/call", json!({"name": "wait"})))
            .await;
        let params = json!({"requestId": 1});
        client
            .send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": params}))
            .await;
        tokio::time::timeout(Duration::from_secs(5), stopped.notified())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn an_extension_is_advertised_and_answers_its_methods() {
        let events = Extension("com.example/echo", &["echo/say"]);
        let server = builder().extension(Arc::new(events)).build().unwrap();
        let mut client = Client::connect(server);
        let discover = client.ask("server/discover", json!({})).await;
        assert_eq!(
            discover["result"]["capabilities"],
            json!({"extensions": {"com.example/echo": {}}})
        );
        let answer = client.ask("echo/say", json!({"given": 5})).await;
        assert_eq!(answer["result"]["given"], 5);
        assert_eq!(answer["result"]["resultType"], "complete");
        assert_eq!(
            client.ask("echo/other", json!({})).await["error"]["code"],
            -32601
        );
    }

    #[test]
    fn parts_that_do_not_fit_together_are_refused() {
        let twice = builder()
            .tools(Arc::new(Tools::default()))
            .tools(Arc::new(Tools::default()))
            .build();
        assert_eq!(twice.err(), Some(BuildError::ToolsTwice));
        let same = |a, b| {
            builder()
                .extension(Arc::new(a))
                .extension(Arc::new(b))
                .build()
                .err()
        };
        assert_eq!(
            same(Extension("a/a", &[]), Extension("a/a", &[])),
            Some(BuildError::ExtensionTwice { identifier: "a/a" })
        );
        assert_eq!(
            same(Extension("a/a", &["x/y"]), Extension("b/b", &["x/y"])),
            Some(BuildError::MethodTaken {
                identifier: "b/b",
                method: "x/y"
            })
        );
        for method in ["tools/call", "tasks/get", "server/discover", "ping"] {
            let taken = Extension("a/a", Box::leak(Box::new([method])));
            let error = builder().extension(Arc::new(taken)).build().err();
            assert_eq!(
                error,
                Some(BuildError::MethodTaken {
                    identifier: "a/a",
                    method
                })
            );
        }
        let near = Extension("a/a", &["pings/list"]);
        assert!(builder().extension(Arc::new(near)).build().is_ok());
    }

    #[tokio::test]
    async fn each_resource_is_read_by_the_provider_that_owns_it() {
        let server = builder()
            .resources(Arc::new(Shelf("b:", &["b:2", "b:1"])))
            .resources(Arc::new(Shelf("a:", &["a:1"])))
            .build()
            .unwrap();
        let mut client = Client::connect(server);
        let discover = client.ask("server/discover", json!({})).await;
        assert_eq!(discover["result"]["capabilities"], json!({"resources": {}}));

        let list = client.ask("resources/list", json!({})).await;
        let uris: Vec<_> = list["result"]["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| &one["uri"])
            .collect();
        assert_eq!(uris, ["a:1", "b:1", "b:2"]);
        assert_eq!(list["result"]["cacheScope"], "private");
        let templates = client.ask("resources/templates/list", json!({})).await;
        let first = &templates["result"]["resourceTemplates"][0];
        assert_eq!(first["uriTemplate"], "a:{name}");

        let read = client.ask("resources/read", json!({"uri": "b:9"})).await;
        assert_eq!(read["result"]["contents"][0]["text"], "b:");
        assert_eq!(read["result"]["ttlMs"], 0);
        assert_eq!(read["result"]["cacheScope"], "private");
        let error = client.ask("resources/read", json!({"uri": "c:1"})).await;
        assert_eq!(error["error"]["code"], -32602);
        assert_eq!(error["error"]["data"]["uri"], "c:1");
    }

    #[tokio::test]
    async fn skills_are_listed_found_by_their_uri_and_read_as_folders() {
        let server = builder()
            .resources(Arc::new(Shelf("skill://", &[])))
            .skills(Arc::new(Skills("skill://b/SKILL.md")))
            .skills(Arc::new(Skills("skill://a/SKILL.md")))
            .build();
        let mut client = Client::connect(server.unwrap());
        let about = client.ask("server/discover", json!({})).await;
        assert_eq!(
            about["result"]["capabilities"],
            json!({"resources": {}, "extensions": {"io.modelcontextprotocol/skills": {"directoryRead": true}}})
        );
        let list = client.ask("skills/list", json!({})).await["result"].clone();
        assert_eq!(list["skills"][0]["uri"], "skill://a/SKILL.md");
        assert_eq!(list["skills"][1]["uri"], "skill://b/SKILL.md");
        let uri = json!({"uri": "skill://hidden/SKILL.md"});
        let one = client.ask("skills/get", uri).await["result"].clone();
        assert_eq!(one["skill"]["frontmatter"]["name"], "hidden");
        let uri = json!({"uri": "skill://a"});
        let inside = client.ask("resources/directory/read", uri).await["result"].clone();
        assert_eq!(inside["resources"][0]["uri"], "skill://a/a");
        for result in [list, one, inside] {
            assert_eq!(result["resultType"], "complete");
            assert_eq!(result["cacheScope"], "private");
            assert!(result["ttlMs"].is_u64());
        }
        for method in ["skills/get", "resources/directory/read"] {
            let uri = json!({"uri": "other://a/SKILL.md"});
            assert_eq!(client.ask(method, uri).await["error"]["code"], -32602);
        }
    }

    #[test]
    fn a_skill_that_nobody_can_read_or_that_is_there_twice_stops_the_server() {
        let uri = || "skill://a/SKILL.md".to_owned();
        let skills = || builder().skills(Arc::new(Skills("skill://a/SKILL.md")));
        let without = skills().build().err();
        assert_eq!(without, Some(BuildError::SkillsWithoutResources));
        let other = skills().resources(Arc::new(Shelf("file:///", &[])));
        let unread = Some(BuildError::SkillNotOwned { uri: uri() });
        assert_eq!(other.build().err(), unread);
        let twice = skills()
            .skills(Arc::new(Skills("skill://a/SKILL.md")))
            .resources(Arc::new(Shelf("skill://", &[])));
        let twice = twice.build().err();
        assert_eq!(twice, Some(BuildError::SkillTwice { uri: uri() }));
        let shared = skills()
            .resources(Arc::new(Shelf("skill://", &[])))
            .resources(Arc::new(Shelf("skill://a", &[])));
        let shared = shared.build().err();
        assert_eq!(shared, Some(BuildError::ResourceTwice { uri: uri() }));
    }

    #[test]
    fn a_resource_with_two_owners_or_none_stops_the_server() {
        let build = |shelves: Vec<Shelf>| {
            let all = shelves.into_iter().map(Arc::new);
            all.fold(builder(), |builder, shelf| builder.resources(shelf))
                .build()
                .err()
        };
        let uri = || "a:1".to_owned();
        assert_eq!(
            build(vec![Shelf("a:", &["a:1"]), Shelf("a:", &[])]),
            Some(BuildError::ResourceTwice { uri: uri() })
        );
        assert_eq!(
            build(vec![Shelf("a:", &["a:1", "a:1"])]),
            Some(BuildError::ResourceTwice { uri: uri() })
        );
        assert_eq!(
            build(vec![Shelf("b:", &["a:1"])]),
            Some(BuildError::ResourceNotOwned { uri: uri() })
        );
        assert_eq!(build(vec![Shelf("a:", &["a:1"]), Shelf("b:", &[])]), None);
    }

    #[tokio::test]
    async fn each_prompt_comes_from_the_provider_that_lists_it() {
        let server = builder()
            .prompts(Arc::new(Greeting("b")))
            .prompts(Arc::new(Greeting("a")))
            .build()
            .unwrap();
        let mut client = Client::connect(server);
        let discover = client.ask("server/discover", json!({})).await;
        assert_eq!(discover["result"]["capabilities"], json!({"prompts": {}}));
        let list = client.ask("prompts/list", json!({})).await;
        assert_eq!(list["result"]["prompts"][0]["name"], "a");
        assert_eq!(list["result"]["prompts"][1]["name"], "b");
        assert_eq!(list["result"]["ttlMs"], 300_000);
        let prompt = client.ask("prompts/get", json!({"name": "b"})).await;
        assert_eq!(prompt["result"]["description"], "b");
        let error = client.ask("prompts/get", json!({"name": "c"})).await;
        assert_eq!(error["error"]["code"], -32602);

        let twice = builder()
            .prompts(Arc::new(Greeting("a")))
            .prompts(Arc::new(Greeting("a")));
        let name = "a".to_owned();
        assert_eq!(twice.build().err(), Some(BuildError::PromptTwice { name }));
    }

    #[tokio::test]
    async fn completion_gets_its_values_from_the_owner() {
        let server = builder()
            .resources(Arc::new(Shelf("a:", &[])))
            .prompts(Arc::new(Greeting("hello")))
            .completion(Arc::new(Echo))
            .build()
            .unwrap();
        let mut client = Client::connect(server);
        let discover = client.ask("server/discover", json!({})).await;
        assert_eq!(discover["result"]["capabilities"]["completions"], json!({}));
        let prompt = |name| json!({"type": "ref/prompt", "name": name});
        let template = |uri| json!({"type": "ref/resource", "uri": uri});
        for (reference, argument, want) in [
            (prompt("hello"), "who", json!(["t"])),
            (template("a:{name}"), "name", json!(["given", "t"])),
            (prompt("hello"), "other", Value::Null),
            (prompt("other"), "who", Value::Null),
            (template("a:{name}"), "other", Value::Null),
            (template("b:{name}"), "name", Value::Null),
        ] {
            let params = json!({
                "ref": reference,
                "argument": {"name": argument, "value": "t"},
                "context": {"arguments": {"before": "given"}},
            });
            let answer = client.ask("completion/complete", params).await;
            assert_eq!(answer["result"]["completion"]["values"], want, "{answer}");
            let code = answer["error"]["code"].as_i64();
            assert_eq!(code, want.is_null().then_some(-32602));
        }

        // Refused before anyone looks for the prompt, which can be costly.
        let mut busy = request(
            "completion/complete",
            json!({
                "ref": prompt("other"), "argument": {"name": "who", "value": ""},
            }),
        );
        busy["params"]["_meta"]["io.modelcontextprotocol/clientInfo"]["name"] = "busy".into();
        client.send(busy).await;
        assert_eq!(client.next().await["error"]["code"], -32000);

        let twice = builder()
            .completion(Arc::new(Echo))
            .completion(Arc::new(Echo));
        assert_eq!(twice.build().err(), Some(BuildError::CompletionTwice));
    }

    /// Asks one question before each resource can be read.
    struct Gate;

    impl ResourceProvider for Gate {
        fn resources(&self) -> Vec<Resource> {
            Vec::new()
        }

        fn owns(&self, uri: &str) -> bool {
            uri.starts_with("gate:")
        }

        fn read(
            &self,
            request: ReadResourceRequestParams,
            context: CallContext,
        ) -> Answer<'_, ReadResourceResponse> {
            let question = ElicitRequestParams::UrlElicitationParams {
                meta: None,
                message: "Open the page".to_owned(),
                url: "https://example.com".to_owned(),
                elicitation_id: String::new(),
            };
            let answer = context.input.ask("open", question, &|_| true);
            Box::pin(async move {
                let text = ResourceContents::text("open", request.uri);
                let open = ReadResourceResult::new(vec![text]).with_ttl_ms(5000);
                match answer {
                    Ok(_) if context.input.was_answered() => Ok(open.into()),
                    Err(AskError::Waiting) if context.input.is_waiting() => context.input.respond(),
                    other => Err(ErrorData::internal_error(format!("{other:?}"), None)),
                }
            })
        }
    }

    /// Keeps what came with each request, and takes any answer.
    #[derive(Default)]
    struct Desk(Mutex<Vec<Round>>);

    struct Card(Option<ElicitResult>);

    impl InputProvider for Desk {
        fn begin(&self, round: Round) -> Result<Arc<dyn Questions>, ErrorData> {
            let answer = round.responses.as_ref().and_then(|all| all.get("open"));
            let answer = answer.map(|one| serde_json::from_value(one.clone()).unwrap());
            self.0.lock().unwrap().push(round);
            Ok(Arc::new(Card(answer)))
        }
    }

    impl Questions for Card {
        fn ask(
            &self,
            _: &str,
            _: ElicitRequestParams,
            is_valid: &dyn Fn(&ElicitResult) -> bool,
        ) -> Result<ElicitResult, AskError> {
            let answer = self.0.clone().filter(is_valid);
            answer.ok_or(AskError::Waiting)
        }

        fn is_waiting(&self) -> bool {
            self.0.is_none()
        }

        fn was_answered(&self) -> bool {
            self.0.is_some()
        }

        fn result(&self) -> Result<InputRequiredResult, ErrorData> {
            Ok(InputRequiredResult::new(None, Some("kept".to_owned())))
        }
    }

    #[tokio::test]
    async fn an_answer_reaches_the_request_that_asked_and_no_cache() {
        let desk = Arc::new(Desk::default());
        let input: Arc<dyn InputProvider> = Arc::<Desk>::clone(&desk);
        let server = builder().resources(Arc::new(Gate)).input(input);
        let mut client = Client::connect(server.build().unwrap());
        let first = client.ask("resources/read", json!({"uri": "gate:1"})).await;
        assert_eq!(first["result"]["resultType"], "input_required", "{first}");
        assert_eq!(first["result"]["requestState"], "kept");
        let again = json!({
            "uri": "gate:1",
            "requestState": "kept",
            "inputResponses": {"open": {"action": "accept"}},
        });
        let second = client.ask("resources/read", again).await;
        assert_eq!(second["result"]["contents"][0]["text"], "open", "{second}");
        // The provider allows five seconds, but another request has not been answered by the user.
        assert_eq!(second["result"]["ttlMs"], 0);
        client.ask("resources/read", json!({"uri": "gate:2"})).await;

        let rounds = desk.0.lock().unwrap().clone();
        assert_eq!(rounds[1].state.as_deref(), Some("kept"));
        assert_eq!(rounds[0].subject, rounds[1].subject);
        assert_ne!(rounds[0].subject, rounds[2].subject);
        assert!(rounds[0].subject.to_string().contains("tester"));
    }

    #[tokio::test]
    async fn a_server_that_cannot_ask_says_so() {
        let server = builder().resources(Arc::new(Gate)).build().unwrap();
        let read = json!({"uri": "gate:1"});
        let answer = Client::connect(server).ask("resources/read", read).await;
        assert_eq!(answer["error"]["message"], "Err(Off)");
        let context = CallContext::detached(1, mcpref_core::Caller::claimed("test"));
        assert!(!context.input.is_waiting() && !context.input.was_answered());
        assert!(context.input.respond::<ReadResourceResponse>().is_err());

        let twice = builder()
            .input(Arc::new(Desk::default()))
            .input(Arc::new(Desk::default()));
        assert_eq!(twice.build().err(), Some(BuildError::InputTwice));
    }

    /// Resources that can change while the server runs.
    #[derive(Clone, Default)]
    struct Live(Changes);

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
            Box::pin(async { Err(ErrorData::internal_error("not used", None)) })
        }

        fn changes(&self) -> Option<Changes> {
            Some(self.0.clone())
        }
    }

    /// Keeps the changes that it hears of.
    #[derive(Default)]
    struct Ear(Mutex<Vec<Change>>);

    impl Listener for Ear {
        fn changed(&self, change: &Change) {
            self.0.lock().unwrap().push(change.clone());
        }
    }

    fn listen(changes: &Changes) -> Arc<Ear> {
        let ear = Arc::new(Ear::default());
        let weak = Arc::downgrade(&ear);
        changes.listen(weak);
        ear
    }

    /// Listens from the moment that it is prepared, and sends nothing.
    #[derive(Default)]
    struct Hall(Mutex<Vec<Arc<Ear>>>);

    impl SubscriptionProvider for Hall {
        fn prepare(&self, _: &SubscriptionFilter, sources: &[Changes]) {
            self.0.lock().unwrap().extend(sources.iter().map(listen));
        }

        fn listen<'a>(
            &'a self,
            _: &'a [Changes],
            _: SubscriptionContext,
            closing: CancellationToken,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
            Box::pin(async move { closing.cancelled().await })
        }
    }

    #[test]
    fn every_copy_reports_to_those_that_still_listen() {
        let changes = Changes::default();
        let copy = changes.clone();
        let (stays, leaves) = (listen(&changes), listen(&copy));
        copy.report(&Change::Tools);
        assert_eq!(*leaves.0.lock().unwrap(), [Change::Tools]);
        let gone = Arc::downgrade(&leaves);
        drop(leaves);
        assert!(gone.upgrade().is_none());
        changes.report(&Change::Prompts);
        assert_eq!(*stays.0.lock().unwrap(), [Change::Tools, Change::Prompts]);
    }

    #[tokio::test]
    async fn a_subscription_covers_only_what_can_change_and_ends_with_the_server() {
        let (live, hall) = (Live::default(), Arc::new(Hall::default()));
        let subscriptions: Arc<dyn SubscriptionProvider> = Arc::<Hall>::clone(&hall);
        let server = builder()
            .tools(Arc::new(Tools::default()))
            .resources(Arc::new(live.clone()))
            .resources(Arc::new(Shelf("a:", &[])))
            .subscriptions(subscriptions)
            .build()
            .unwrap();
        let closing = server.closing().clone();
        let mut client = Client::connect(server);
        let about = client.ask("server/discover", json!({})).await;
        let can = json!({"tools": {}, "resources": {"listChanged": true, "subscribe": true}});
        assert_eq!(about["result"]["capabilities"], can);

        let wanted = json!({"toolsListChanged": true, "resourceSubscriptions": ["live:1", "a:1"]});
        let open = client
            .ask("subscriptions/listen", json!({"notifications": wanted}))
            .await;
        let accepted = json!({"resourceSubscriptions": ["live:1"]});
        assert_eq!(open["params"]["notifications"], accepted, "{open}");
        // Only what can change is listened to, and before the client knows that it can rely on it.
        live.0.report(&Change::Resources);
        let ears = hall.0.lock().unwrap().clone();
        assert_eq!(ears.len(), 1);
        assert_eq!(*ears[0].0.lock().unwrap(), [Change::Resources]);

        closing.cancel();
        assert_eq!(client.next().await["result"]["resultType"], "complete");
    }

    #[tokio::test]
    async fn a_change_that_nobody_can_hear_of_is_not_offered() {
        let server = builder().resources(Arc::new(Live::default()));
        let mut client = Client::connect(server.build().unwrap());
        let about = client.ask("server/discover", json!({})).await;
        assert_eq!(about["result"]["capabilities"], json!({"resources": {}}));

        let twice = builder()
            .subscriptions(Arc::new(Hall::default()))
            .subscriptions(Arc::new(Hall::default()));
        assert_eq!(twice.build().err(), Some(BuildError::SubscriptionsTwice));
    }
}
