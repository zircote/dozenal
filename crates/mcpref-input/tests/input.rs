//! A tool that asks the user, seen by a client.

#[cfg(test)]
mod input {
    use std::io;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::audit::{AuditLog, Sink};
    use mcpref_core::{
        Answer, CallContext, Caller, Identity, PromptProvider, ResourceProvider, Server,
        ServerBuilder,
    };
    use mcpref_input::{KeyError, Reply, SignedInput, form, page};
    use mcpref_tools::{Limits, ReadTool, Registry, Text, ToolError, WriteTool};
    use rmcp::ServiceExt;
    use rmcp::model::{
        GetPromptRequestParams, GetPromptResponse, GetPromptResult, Prompt,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
        ResourceContents,
    };
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

    #[derive(Serialize, Deserialize, JsonSchema)]
    struct Trip {
        /// Where to go.
        place: String,
        /// Why.
        #[serde(default)]
        reason: String,
    }

    #[derive(Debug, Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Seat {
        Window,
        Aisle,
    }

    #[derive(Debug, Deserialize, JsonSchema)]
    struct Choice {
        /// Where to sit.
        seat: Seat,
        bags: u8,
        note: Option<String>,
    }

    #[derive(Debug, Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum Meal {
        /// Without meat.
        Garden,
        /// With fish.
        Sea,
        Any,
    }

    /// Every way to write a choice.
    #[derive(Debug, Deserialize, JsonSchema)]
    #[expect(dead_code, reason = "the test reads them as text")]
    struct Extras {
        /// What to eat.
        meal: Meal,
        other_meal: Option<Meal>,
        other_seat: Option<Seat>,
        /// JSON text does not give this number back exactly.
        #[serde(default = "tip")]
        tip: f32,
    }

    const fn tip() -> f32 {
        0.03
    }

    /// Goes up with each question, as live data may.
    static COPIES: AtomicU32 = AtomicU32::new(3);

    #[derive(Deserialize, JsonSchema)]
    struct Nested {
        #[expect(dead_code, reason = "only its schema is used")]
        choices: Vec<Choice>,
    }

    /// Asks for a seat, then asks to open a page, then gives a long answer.
    struct Book;

    impl ReadTool for Book {
        const NAME: &'static str = "mcpref_book";
        const DESCRIPTION: &'static str = "Books a trip.";
        const OPEN_WORLD: bool = false;
        type Input = Trip;
        type Output = Text;

        async fn run(&self, input: Trip, context: CallContext) -> Result<Text, ToolError> {
            if input.place == "nested" {
                form::<Nested>(&context, "nested", "Which ones?")?;
            }
            if input.place == "extras" {
                let extras = form::<Extras>(&context, "extras", "What else?")?;
                return Ok(Text(format!("{extras:?}")));
            }
            if input.place == "live" {
                let copies = COPIES.fetch_add(1, Ordering::Relaxed);
                page(
                    &context,
                    "live",
                    format!("Remove {copies}?"),
                    "https://example.com",
                )?;
                return Ok(Text("removed".to_owned()));
            }
            if input.place == "twice" {
                page(&context, "sure", "Remove A?", "https://example.com")?;
                page(&context, "sure", "Remove B?", "https://example.com")?;
            }
            if input.place == "optional" {
                let _ = page(&context, "look", "Look?", "https://example.com");
                return Err(ToolError::new("no such trip"));
            }
            if input.place == "http" {
                page(&context, "pay", "Pay here", "http://example.com")?;
            }
            let Reply::Accepted(choice) = form::<Choice>(&context, "seat", "Which seat?")? else {
                return Err(ToolError::new("not booked: the user said no"));
            };
            let paid = page(&context, "pay", "Pay here", "https://example.com/pay")?;
            let Choice { seat, bags, note } = choice;
            Ok(Text(format!(
                "{} {seat:?} {bags} {note:?} {paid:?}",
                input.place
            )))
        }

        fn sample() -> Trip {
            Trip {
                place: "Oslo".to_owned(),
                reason: String::new(),
            }
        }
    }

    /// Asks before it changes anything.
    struct Remove;

    impl WriteTool for Remove {
        const NAME: &'static str = "mcpref_remove";
        const DESCRIPTION: &'static str = "Removes a trip.";
        type Input = Trip;
        type Output = Text;

        fn target(_: &Trip) -> String {
            "a trip".to_owned()
        }

        fn stand_in() -> (Self, Trip) {
            (Self, Book::sample())
        }

        async fn run(&self, trip: Trip, context: CallContext) -> Result<Text, ToolError> {
            let seen = page(&context, "look", "Look first", "https://example.com");
            if trip.place == "optional" {
                return Err(ToolError::new("no such trip"));
            }
            seen?;
            Ok(Text("done".to_owned()))
        }
    }

    /// Asks the user to look at a page, and says whether they still have to.
    fn is_unseen(context: &CallContext) -> bool {
        page(context, "look", "Look first", "https://example.com").is_err()
    }

    /// A resource and a prompt that ask, too.
    struct Shelf;

    impl ResourceProvider for Shelf {
        fn resources(&self) -> Vec<Resource> {
            vec![Resource::new("test:a", "a")]
        }

        fn owns(&self, uri: &str) -> bool {
            uri == "test:a"
        }

        fn read(
            &self,
            request: ReadResourceRequestParams,
            context: CallContext,
        ) -> Answer<'_, ReadResourceResponse> {
            if is_unseen(&context) {
                return Box::pin(std::future::ready(context.input.respond()));
            }
            let text = ResourceContents::text("yes", request.uri);
            let result = ReadResourceResult::new(vec![text]).with_ttl_ms(5);
            Box::pin(async move { Ok(result.into()) })
        }
    }

    impl PromptProvider for Shelf {
        fn prompts(&self) -> Vec<Prompt> {
            vec![Prompt::new("a", None::<&str>, None)]
        }

        fn get(
            &self,
            _: GetPromptRequestParams,
            context: CallContext,
        ) -> Answer<'_, GetPromptResponse> {
            if is_unseen(&context) {
                return Box::pin(std::future::ready(context.input.respond()));
            }
            let result = GetPromptResult::default().with_description("yes");
            Box::pin(async move { Ok(result.into()) })
        }
    }

    #[derive(Clone, Default)]
    struct Records(Arc<Mutex<Vec<Value>>>);

    impl Sink for Records {
        fn append(&mut self, line: &[u8]) -> io::Result<()> {
            let record = serde_json::from_slice(line)?;
            self.0.lock().unwrap().push(record);
            Ok(())
        }
    }

    fn server(input: SignedInput, records: Records) -> Server {
        let mut registry = Registry::new();
        registry.read(Book).write(Remove);
        // So short that a result is whole only because the user was asked.
        let limits = Limits {
            characters: 5,
            ..Limits::default()
        };
        let audit = AuditLog::new(records, Timestamp::now);
        let identity = Identity::new("com.example", "mcpref", "1.0.0", "Test").unwrap();
        ServerBuilder::new(identity)
            .tools(Arc::new(registry.offer(limits, Some(audit)).unwrap()))
            .resources(Arc::new(Shelf))
            .prompts(Arc::new(Shelf))
            .input(Arc::new(input))
            .build()
            .unwrap()
    }

    fn signed() -> SignedInput {
        SignedInput::new(vec![7; 32]).unwrap()
    }

    struct Client {
        input: WriteHalf<DuplexStream>,
        output: BufReader<ReadHalf<DuplexStream>>,
        name: &'static str,
        elicitation: Value,
        records: Records,
    }

    impl Client {
        fn new(input: SignedInput) -> Self {
            let (near, far) = tokio::io::duplex(1 << 16);
            let records = Records::default();
            let server = server(input, records.clone());
            tokio::spawn(async move {
                let running = server.serve(far).await.unwrap();
                running.waiting().await.unwrap()
            });
            let (output, input) = tokio::io::split(near);
            Self {
                input,
                output: BufReader::new(output),
                name: "test",
                elicitation: json!({"form": {}, "url": {}}),
                records,
            }
        }

        /// Calls the tool, and also sends `more`.
        async fn book(&mut self, arguments: Value, more: Value) -> Value {
            let mut params = more;
            params["name"] = json!("mcpref_book");
            params["arguments"] = arguments;
            self.ask("tools/call", params).await
        }

        async fn ask(&mut self, method: &str, mut params: Value) -> Value {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": self.name, "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {"elicitation": self.elicitation},
            });
            let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
            let line = format!("{request}\n");
            self.input.write_all(line.as_bytes()).await.unwrap();
            let mut line = String::new();
            self.output.read_line(&mut line).await.unwrap();
            serde_json::from_str(&line).unwrap()
        }
    }

    fn oslo() -> Value {
        json!({"place": "Oslo", "reason": "fun"})
    }

    fn seat() -> Value {
        json!({"seat": {"action": "accept", "content": {"seat": "window", "bags": 2}}})
    }

    /// The keys of the questions in an answer.
    fn asked(answer: &Value) -> Vec<&str> {
        let questions = answer["result"]["inputRequests"].as_object();
        let questions = questions.into_iter().flatten();
        questions.map(|(key, _)| key.as_str()).collect()
    }

    fn text(answer: &Value) -> &str {
        answer["result"]["content"][0]["text"].as_str().unwrap()
    }

    #[tokio::test]
    async fn the_user_is_asked_in_rounds_and_the_result_is_whole() {
        let mut client = Client::new(signed());
        let first = client.book(oslo(), json!({})).await;
        assert_eq!(first["result"]["resultType"], "input_required");
        let question = &first["result"]["inputRequests"]["seat"];
        assert_eq!(question["method"], "elicitation/create");
        assert_eq!(question["params"]["mode"], "form");
        assert_eq!(question["params"]["message"], "Which seat?");
        let schema = &question["params"]["requestedSchema"];
        assert_eq!(schema["required"], json!(["seat", "bags"]));
        assert_eq!(
            schema["properties"]["seat"]["enum"],
            json!(["window", "aisle"])
        );
        assert_eq!(schema["properties"]["seat"]["description"], "Where to sit.");
        assert_eq!(schema["properties"]["note"]["type"], "string");

        // The order of the arguments does not matter.
        let same = json!({"reason": "fun", "place": "Oslo"});
        let more =
            json!({"requestState": first["result"]["requestState"], "inputResponses": seat()});
        let second = client.book(same, more).await;
        assert_eq!(asked(&second), ["pay"], "{second}");
        let question = &second["result"]["inputRequests"]["pay"]["params"];
        assert_eq!(question["mode"], "url");
        assert_eq!(question["url"], "https://example.com/pay");

        // The first answer is not sent again: the state holds it.
        let more = json!({
            "requestState": second["result"]["requestState"],
            "inputResponses": {"pay": {"action": "accept"}},
        });
        let third = client.book(oslo(), more).await;
        assert_eq!(third["result"]["resultType"], "complete");
        let want = "Oslo Window 2 None Accepted(())";
        assert_eq!(text(&third), want);
    }

    #[tokio::test]
    async fn state_is_refused_unless_it_is_whole_fresh_and_for_this_request() {
        let mut client = Client::new(signed());
        let first = client.book(oslo(), json!({})).await;
        let state = first["result"]["requestState"].as_str().unwrap().to_owned();
        let more = |state: &str| json!({"requestState": state, "inputResponses": seat()});
        let (start, end) = state.split_at(state.len() / 2);
        let letter = if end.starts_with('A') { "B" } else { "A" };
        let changed = format!("{start}{letter}{}", &end[1..]);
        let elsewhere = json!({"place": "Rome", "reason": "fun"});

        let mut wrong = vec![
            client.book(oslo(), more(&changed)).await,
            client.book(oslo(), more("")).await,
            client.book(elsewhere, more(&state)).await,
        ];
        client.name = "other";
        wrong.push(client.book(oslo(), more(&state)).await);
        let other_key = SignedInput::new(vec![8; 32]).unwrap();
        wrong.push(Client::new(other_key).book(oslo(), more(&state)).await);
        let mut short = Client::new(signed().lifetime(Duration::from_millis(1)));
        let old = short.book(oslo(), json!({})).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        let old = old["result"]["requestState"].as_str().unwrap();
        wrong.push(short.book(oslo(), more(old)).await);
        for answer in wrong {
            assert_eq!(answer["error"]["code"], -32602, "{answer}");
            let message = answer["error"]["message"].as_str().unwrap();
            assert!(message.starts_with("requestState was changed"), "{message}");
        }

        client.name = "test";
        let right = client.book(oslo(), more(&state)).await;
        assert_eq!(asked(&right), ["pay"]);
    }

    #[tokio::test]
    async fn an_answer_that_is_missing_or_does_not_fit_is_asked_for_again() {
        let mut client = Client::new(signed());
        let first = client.book(oslo(), json!({})).await;
        let state = &first["result"]["requestState"];
        let wrong = json!({"seat": {"action": "accept", "content": {"seat": "roof", "bags": 2}}});
        let unasked = json!({"pay": {"action": "accept"}});
        for more in [
            json!({"requestState": state}),
            json!({"requestState": state, "inputResponses": wrong}),
            json!({"requestState": state, "inputResponses": unasked}),
            // Without the state, nobody can tell what the answer is for.
            json!({"inputResponses": seat()}),
        ] {
            assert_eq!(asked(&client.book(oslo(), more).await), ["seat"]);
        }
        // The answer to a question that was not asked is not kept either.
        let more = json!({"requestState": state, "inputResponses": {
            "seat": seat()["seat"], "pay": {"action": "accept"},
        }});
        assert_eq!(asked(&client.book(oslo(), more).await), ["pay"]);
        let more = json!({"requestState": state, "inputResponses": {"seat": 7}});
        let answer = client.book(oslo(), more).await;
        assert_eq!(answer["error"]["code"], -32602);
    }

    #[tokio::test]
    async fn a_user_who_says_no_is_not_asked_again() {
        let mut client = Client::new(signed());
        let first = client.book(oslo(), json!({})).await;
        for action in ["decline", "cancel"] {
            let more = json!({
                "requestState": first["result"]["requestState"],
                "inputResponses": {"seat": {"action": action}},
            });
            let answer = client.book(oslo(), more).await;
            assert_eq!(answer["result"]["isError"], true, "{answer}");
        }
    }

    #[tokio::test]
    async fn a_client_is_never_asked_for_what_it_cannot_show() {
        let mut client = Client::new(signed());
        client.elicitation = json!({"url": {}});
        let refused = client.book(oslo(), json!({})).await;
        assert_eq!(refused["error"]["code"], -32021);
        let needs = &refused["error"]["data"]["requiredCapabilities"];
        assert_eq!(needs, &json!({"elicitation": {"form": {}}}));

        // An empty object means forms only.
        client.elicitation = json!({});
        let first = client.book(oslo(), json!({})).await;
        assert_eq!(asked(&first), ["seat"]);
        let more =
            json!({"requestState": first["result"]["requestState"], "inputResponses": seat()});
        let refused = client.book(oslo(), more).await;
        assert_eq!(refused["error"]["code"], -32021);
        let needs = &refused["error"]["data"]["requiredCapabilities"];
        assert_eq!(needs, &json!({"elicitation": {"url": {}}}));
    }

    #[tokio::test]
    async fn a_question_that_cannot_be_shown_is_an_error() {
        let mut client = Client::new(signed());
        for place in ["nested", "http"] {
            let answer = client.book(json!({"place": place}), json!({})).await;
            assert_eq!(answer["result"]["isError"], true, "{answer}");
        }
    }

    #[test]
    fn an_address_that_a_client_cannot_open_is_refused_with_the_reason() {
        let context = CallContext::detached(1, Caller::claimed("test"));
        for (address, why) in [
            ("http://example.com", "start with https://"),
            ("https://example.com/order 5", "is not valid"),
            ("https://example.com/\u{7}", "is not valid"),
            ("https://?id=5", "its address"),
            ("https://:443/a", "its address"),
        ] {
            let error = page(&context, "pay", "Pay here", address).unwrap_err();
            let text = error.to_string();
            assert!(text.contains("to a page") && text.contains(why), "{text}");
        }
    }

    #[tokio::test]
    async fn every_way_to_write_a_choice_can_be_shown_and_answered() {
        let mut client = Client::new(signed());
        let place = json!({"place": "extras"});
        let first = client.book(place.clone(), json!({})).await;
        let schema = &first["result"]["inputRequests"]["extras"]["params"]["requestedSchema"];
        assert_eq!(schema["required"], json!(["meal"]), "{first}");
        let titled = json!([
            {"const": "any", "title": "any"},
            {"const": "garden", "title": "Without meat."},
            {"const": "sea", "title": "With fish."},
        ]);
        let fields = &schema["properties"];
        let meal = json!({"type": "string", "description": "What to eat.", "oneOf": titled});
        assert_eq!(fields["meal"], meal);
        let other = json!({"type": "string", "oneOf": titled});
        assert_eq!(fields["other_meal"], other);
        let seat = json!({"type": "string", "enum": ["window", "aisle"]});
        assert_eq!(fields["other_seat"], seat);

        let content = json!({"meal": "sea", "other_seat": "aisle"});
        let more = json!({
            "requestState": first["result"]["requestState"],
            "inputResponses": {"extras": {"action": "accept", "content": content}},
        });
        let second = client.book(place, more).await;
        let want =
            "Accepted(Extras { meal: Sea, other_meal: None, other_seat: Some(Aisle), tip: 0.03 })";
        assert_eq!(text(&second), want);
    }

    #[tokio::test]
    async fn a_yes_to_one_question_is_no_yes_to_another() {
        let mut client = Client::new(signed());
        let place = json!({"place": "live"});
        let shown = |answer: &Value| {
            let question = &answer["result"]["inputRequests"]["live"]["params"];
            question["message"].as_str().map(str::to_owned)
        };
        let first = client.book(place.clone(), json!({})).await;
        assert_eq!(shown(&first).as_deref(), Some("Remove 3?"));
        let more = json!({
            "requestState": first["result"]["requestState"],
            "inputResponses": {"live": {"action": "accept"}},
        });
        let second = client.book(place, more).await;
        assert_eq!(shown(&second).as_deref(), Some("Remove 4?"), "{second}");
    }

    #[tokio::test]
    async fn two_questions_with_one_name_are_an_error() {
        let mut client = Client::new(signed());
        let place = json!({"place": "twice"});
        let first = client.book(place.clone(), json!({})).await;
        let more = json!({
            "requestState": first["result"]["requestState"],
            "inputResponses": {"sure": {"action": "accept"}},
        });
        let second = client.book(place, more).await;
        assert!(text(&second).contains("'sure'"), "{second}");
    }

    #[tokio::test]
    async fn an_error_after_a_question_that_was_passed_over_is_told() {
        let mut client = Client::new(signed());
        let place = json!({"place": "optional"});
        let answer = client.book(place, json!({})).await;
        assert_eq!(answer["result"]["isError"], true, "{answer}");
        assert_eq!(text(&answer), "no such trip");
    }

    #[test]
    fn a_short_key_is_refused() {
        let error = SignedInput::new(vec![7; 31]).err().unwrap();
        assert_eq!(error, KeyError::TooShort { length: 31 });
        assert!(SignedInput::with_random_key().is_ok());
    }

    #[tokio::test]
    async fn resources_and_prompts_can_ask_too() {
        let mut client = Client::new(signed());
        let state = |answer: &Value| {
            let state = &answer["result"]["requestState"];
            json!({"requestState": state, "inputResponses": {"look": {"action": "accept"}}})
        };
        let first = client.ask("resources/read", json!({"uri": "test:a"})).await;
        assert_eq!(asked(&first), ["look"], "{first}");
        let mut again = state(&first);
        again["uri"] = json!("test:a");
        let read = client.ask("resources/read", again).await;
        assert_eq!(read["result"]["contents"][0]["text"], "yes");
        // A client that kept this would give it to a request without the answer.
        assert_eq!(read["result"]["ttlMs"], 0);

        let first = client.ask("prompts/get", json!({"name": "a"})).await;
        assert_eq!(asked(&first), ["look"], "{first}");
        let mut again = state(&first);
        again["name"] = json!("a");
        let elsewhere = client.ask("tools/call", again.clone()).await;
        // An unknown tool has the same code, so look at the reason.
        let reason = elsewhere["error"]["message"].as_str().unwrap();
        assert!(reason.starts_with("requestState was changed"), "{reason}");
        let prompt = client.ask("prompts/get", again).await;
        assert_eq!(prompt["result"]["description"], "yes");
    }

    #[tokio::test]
    async fn the_audit_log_tells_a_question_from_a_change() {
        let mut client = Client::new(signed());
        let mut params = json!({"name": "mcpref_remove", "arguments": oslo()});
        let first = client.ask("tools/call", params.clone()).await;
        params["requestState"] = first["result"]["requestState"].clone();
        params["inputResponses"] = json!({"look": {"action": "accept"}});
        let second = client.ask("tools/call", params).await;
        assert_eq!(text(&second), "done");
        // An error of its own is no question, although one waits.
        let params = json!({"name": "mcpref_remove", "arguments": {"place": "optional"}});
        let failed = client.ask("tools/call", params).await;
        assert_eq!(text(&failed), "no such trip");
        // Nobody is asked when the client cannot show the question.
        client.elicitation = json!({"form": {}});
        let params = json!({"name": "mcpref_remove", "arguments": oslo()});
        let refused = client.ask("tools/call", params).await;
        assert_eq!(refused["error"]["code"], -32021);
        let records = client.records.0.lock().unwrap().clone();
        let outcomes: Vec<_> = records
            .iter()
            .filter_map(|one| one["outcome"].as_str())
            .collect();
        assert_eq!(outcomes, ["input_required", "ok", "error", "refused"]);
    }
}
