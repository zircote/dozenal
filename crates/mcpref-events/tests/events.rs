//! What a client hears, and when. The answers are compared with the published schema.

#[cfg(test)]
mod events {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use jiff::Timestamp;
    use mcpref_core::{Caller, Identity, Server, ServerBuilder};
    use mcpref_events::{Access, Event, Feed, PublishError, Registry, RegistryError};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};
    use tokio::time::Instant;

    const SCHEMA: &str = include_str!("events.schema.json");

    /// The file in the repository of the extension, at the commit that `README.md` names.
    const HASH: &str = "9ddab07ffa16820170ba750fb535de99404aba9798959c7ae70bb43a4f017a68";

    fn check(kind: &str, value: &Value) {
        let mut schema: Value = serde_json::from_str(SCHEMA).unwrap();
        schema["$ref"] = format!("#/$defs/{kind}").into();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let wrong: Vec<String> = validator
            .iter_errors(value)
            .map(|e| e.to_string())
            .collect();
        assert!(wrong.is_empty(), "{kind}: {wrong:?} in {value}");
    }

    /// It rains in a town. Nobody hears of rain in Atlantis, and of the rest only while `open` is true.
    struct Rain {
        open: Arc<AtomicBool>,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Place {
        town: String,
    }

    #[derive(Serialize, JsonSchema)]
    struct Fell {
        #[serde(rename(serialize = "town", deserialize = "place"))]
        town: String,
        text: String,
    }

    impl Event for Rain {
        const NAME: &'static str = "rain.fell";
        const TITLE: Option<&'static str> = Some("Rain");
        const DESCRIPTION: &'static str = "It rained.";
        type Arguments = Place;
        type Payload = Fell;

        async fn access(&self, _: &Caller, place: &Place) -> Access {
            let is_open = self.open.load(Ordering::SeqCst);
            assert!(
                is_open || place.town != "broken",
                "the author made a mistake"
            );
            if !is_open && place.town == "stuck" {
                std::future::pending::<()>().await;
            }
            if place.town != "atlantis" && is_open {
                Access::Allowed
            } else {
                Access::Refused
            }
        }

        fn matches(&self, place: &Place, fell: &Fell) -> bool {
            assert_ne!(place.town, "strange", "the author made a mistake");
            place.town == fell.town
        }
    }

    /// Noon on the first day of 2026.
    fn now() -> Timestamp {
        "2026-01-01T12:00:00Z".parse().unwrap()
    }

    struct Sky {
        feed: Feed<Rain>,
        open: Arc<AtomicBool>,
        server: Server,
    }

    impl Sky {
        fn new(keep: usize) -> Self {
            let open = Arc::new(AtomicBool::new(true));
            let feed = Feed::new(
                Rain {
                    open: Arc::clone(&open),
                },
                keep,
            );
            let mut registry = Registry::new();
            registry.add(&feed);
            let events = registry.offer(2, now).unwrap();
            let identity = Identity::new("com.example", "test", "1.0.0", "Test").unwrap();
            let builder = ServerBuilder::new(identity).extension(Arc::new(events));
            Self {
                feed,
                open,
                server: builder.build().unwrap(),
            }
        }

        fn rain(&self, id: &str, town: &str, minutes_ago: i64) {
            let at = now() - jiff::SignedDuration::from_mins(minutes_ago);
            let (town, text) = (town.to_owned(), String::new());
            self.feed.publish(id, at, Fell { town, text }).unwrap();
        }

        fn client(&self) -> Client {
            Client::new(self.server.clone())
        }
    }

    struct Client {
        input: WriteHalf<DuplexStream>,
        output: BufReader<ReadHalf<DuplexStream>>,
        id: u64,
    }

    impl Client {
        fn new(server: Server) -> Self {
            let (near, far) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move {
                let running = rmcp::serve_server(server, far).await.unwrap();
                running.waiting().await
            });
            let (output, input) = tokio::io::split(near);
            let output = BufReader::new(output);
            Self {
                input,
                output,
                id: 0,
            }
        }

        async fn send(&mut self, message: Value) {
            let line = format!("{message}\n");
            self.input.write_all(line.as_bytes()).await.unwrap();
        }

        async fn ask(&mut self, method: &str, mut params: Value) {
            self.id += 1;
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            let id = self.id;
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
                .await;
        }

        async fn next(&mut self) -> Value {
            let mut line = String::new();
            self.output.read_line(&mut line).await.unwrap();
            serde_json::from_str(&line).unwrap()
        }

        async fn poll(&mut self, params: Value) -> Value {
            self.ask("events/poll", params).await;
            let answer = self.next().await;
            check("PollEventsResult", &answer["result"]);
            answer["result"].clone()
        }

        async fn error(&mut self, method: &str, params: Value) -> Value {
            self.ask(method, params).await;
            let answer = self.next().await;
            assert!(answer["error"].is_object(), "{answer}");
            answer["error"].clone()
        }

        /// The next notification, which has to be of this kind and belong to the last request.
        async fn hear(&mut self, kind: &str) -> Value {
            let said = self.next().await;
            let name = format!("notifications/events/{}", kind.to_lowercase());
            assert_eq!(said["method"], name.as_str(), "{said}");
            let of = &said["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"];
            assert_eq!(*of, self.id);
            check(
                &match kind {
                    "Event" => "EventNotification".to_owned(),
                    kind => format!("Events{kind}Notification"),
                },
                &said,
            );
            said["params"].clone()
        }

        async fn end(&mut self) {
            let last = self.next().await;
            assert_eq!(last["id"], self.id, "{last}");
            check("StreamEventsResult", &last["result"]);
        }
    }

    fn oslo() -> Value {
        json!({"name": "rain.fell", "arguments": {"town": "oslo"}})
    }

    fn with(mut params: Value, name: &str, value: impl Into<Value>) -> Value {
        params[name] = value.into();
        params
    }

    fn ids(result: &Value) -> Vec<&str> {
        let events = result["events"].as_array().unwrap().iter();
        events.map(|one| one["eventId"].as_str().unwrap()).collect()
    }

    #[test]
    fn the_schema_is_the_published_one() {
        let hash = Sha256::digest(SCHEMA);
        let hash: Vec<String> = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hash.concat(), HASH);
    }

    #[tokio::test]
    async fn the_list_says_what_there_is() {
        let mut client = Sky::new(9).client();
        client.ask("events/list", json!({})).await;
        let answer = client.next().await;
        check("ListEventsResult", &answer["result"]);
        let shown = &answer["result"]["events"][0];
        assert_eq!(shown["name"], "rain.fell");
        assert_eq!(shown["title"], "Rain");
        assert_eq!(shown["delivery"], json!(["push", "poll"]));
        assert_eq!(shown["inputSchema"]["required"], json!(["town"]));
        // As the server writes it, and not as it would read it.
        let payload = &shown["payloadSchema"]["properties"];
        assert!(payload["town"].is_object() && payload["text"].is_object());
        let error = client.error("events/list", json!({"cursor": "x"})).await;
        assert_eq!(error["code"], -32602);
    }

    #[tokio::test]
    async fn a_poll_gives_what_happened_since_the_last_one() {
        let sky = Sky::new(9);
        let mut client = sky.client();
        sky.rain("before", "oslo", 0);
        let start = client.poll(oslo()).await;
        assert_eq!(ids(&start), Vec::<&str>::new());
        for (id, town) in [
            ("one", "oslo"),
            ("no", "rome"),
            ("two", "oslo"),
            ("3", "oslo"),
        ] {
            sky.rain(id, town, 0);
        }
        let ask = with(oslo(), "cursor", start["cursor"].clone());
        let all = client.poll(ask.clone()).await;
        assert_eq!(ids(&all), ["one", "two", "3"]);
        assert_eq!(all["events"][0]["timestamp"], "2026-01-01T12:00:00Z");
        assert_eq!(all["events"][0]["data"]["town"], "oslo");
        assert_eq!(
            (&all["truncated"], &all["hasMore"]),
            (&json!(false), &json!(false))
        );

        let first = client.poll(with(ask, "maxEvents", 2)).await;
        assert_eq!(
            (ids(&first), &first["hasMore"]),
            (vec!["one", "two"], &json!(true))
        );
        let rest = client
            .poll(with(oslo(), "cursor", first["cursor"].clone()))
            .await;
        assert_eq!((ids(&rest), &rest["hasMore"]), (vec!["3"], &json!(false)));

        // The place moves on when nothing fits, so that it does not grow too old.
        sky.rain("no", "rome", 0);
        let quiet = client
            .poll(with(oslo(), "cursor", rest["cursor"].clone()))
            .await;
        assert_eq!(ids(&quiet), Vec::<&str>::new());
        assert_ne!(quiet["cursor"], rest["cursor"]);
    }

    #[tokio::test]
    async fn a_client_without_a_cursor_starts_now() {
        let sky = Sky::new(9);
        sky.rain("before", "oslo", 1);
        let mut client = sky.client();
        for asks in [oslo(), with(oslo(), "cursor", Value::Null)] {
            let answer = client.poll(asks).await;
            assert!(ids(&answer).is_empty());
            assert_eq!(answer["truncated"], false);
        }
    }

    #[tokio::test]
    async fn a_client_that_missed_something_is_told() {
        let sky = Sky::new(2);
        let mut client = sky.client();
        let start = client.poll(oslo()).await["cursor"].clone();
        for (id, ago) in [("lost", 30), ("old", 20), ("new", 1)] {
            sky.rain(id, "oslo", ago);
        }
        let ask = |cursor: &Value| with(oslo(), "cursor", cursor.clone());
        let late = client.poll(ask(&start)).await;
        assert_eq!(
            (ids(&late), &late["truncated"]),
            (vec!["old", "new"], &json!(true))
        );
        // Such as one from before a restart, whose places mean something else.
        for strange in ["0000000000000000-1", "0", "-", "é"] {
            let other = client.poll(ask(&strange.into())).await;
            assert_eq!(
                (ids(&other), &other["truncated"]),
                (vec!["old", "new"], &json!(true))
            );
        }
        let run = start.as_str().unwrap().split_once('-').unwrap().0;
        let ahead = client.poll(ask(&format!("{run}-99").into())).await;
        assert_eq!(ahead["truncated"], true);
        let kept = json!(format!("{run}-1"));
        let kept = client.poll(ask(&kept)).await;
        assert_eq!(
            (ids(&kept), &kept["truncated"]),
            (vec!["old", "new"], &json!(false))
        );

        let recent = with(ask(&format!("{run}-1").into()), "maxAgeMs", 600_000);
        let recent = client.poll(recent).await;
        assert_eq!(
            (ids(&recent), &recent["truncated"]),
            (vec!["new"], &json!(true))
        );
        let ever = with(ask(&format!("{run}-1").into()), "maxAgeMs", u64::MAX);
        assert_eq!(client.poll(ever).await["truncated"], false);
        // Without a cursor there is nothing to go back to.
        let now = client.poll(with(oslo(), "maxAgeMs", 600_000)).await;
        assert_eq!((ids(&now), &now["truncated"]), (vec![], &json!(false)));
    }

    #[tokio::test]
    async fn a_request_that_cannot_be_met_says_why() {
        let sky = Sky::new(9);
        let mut client = sky.client();
        let place = |town: Value| json!({"name": "rain.fell", "arguments": town});
        for method in ["events/poll", "events/stream"] {
            let error = client.error(method, json!({"name": "snow"})).await;
            check("NotFoundError", &error);
            let error = client
                .error(method, place(json!({"town": "atlantis"})))
                .await;
            check("ForbiddenError", &error);
        }
        let wrong = [
            place(json!({})),
            place(json!({"town": 1})),
            place(json!({"town": "oslo", "twon": "rome"})),
            json!({"arguments": {}}),
            with(oslo(), "cursor", 1),
            with(oslo(), "maxAgeMs", -1),
            with(oslo(), "maxEvents", 0),
            with(oslo(), "heartbeatMs", 0),
        ];
        let methods = ["events/poll", "events/stream"].into_iter();
        for (method, wrong) in methods.flat_map(|method| wrong.iter().map(move |one| (method, one)))
        {
            let error = client.error(method, wrong.clone()).await;
            assert_eq!(error["code"], -32602, "{wrong}");
        }
        for method in ["events/subscribe", "events/unsubscribe"] {
            check("ForbiddenError", &client.error(method, oslo()).await);
        }
        let known = |_: &_| Some(Caller::verified("ana"));
        let mut client = Client::new(sky.server.clone().with_callers(known));
        check(
            "UnsupportedError",
            &client.error("events/subscribe", oslo()).await,
        );
        let error = client
            .error("events/subscribe", json!({"name": "snow"}))
            .await;
        check("NotFoundError", &error);
        let error = client.error("events/unsubscribe", oslo()).await;
        assert_eq!(error["data"]["kind"], "subscription");
        let error = client.error("events/subscribe", json!({})).await;
        assert_eq!(error["code"], -32602);
    }

    #[tokio::test]
    async fn a_stream_tells_what_happens_and_goes_on_from_a_cursor() {
        let sky = Sky::new(9);
        let mut client = sky.client();
        sky.rain("before", "oslo", 0);
        client.ask("events/stream", oslo()).await;
        let active = client.hear("Active").await;
        assert_eq!(
            (&active["truncated"], &active["heartbeatMs"]),
            (&json!(false), &json!(30_000))
        );
        sky.rain("one", "oslo", 0);
        sky.rain("no", "rome", 0);
        let one = client.hear("Event").await;
        assert_eq!(one["eventId"], "one");
        sky.rain("two", "oslo", 0);
        assert_eq!(client.hear("Event").await["eventId"], "two");
        sky.server.closing().cancel();
        client.end().await;

        let again = Sky {
            server: sky.server.clone(),
            ..sky
        };
        let mut client = again.client();
        let poll = with(oslo(), "cursor", one["cursor"].clone());
        assert_eq!(ids(&client.poll(poll).await), ["two"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_stream_has_a_heartbeat() {
        let sky = Sky::new(9);
        for (asked, granted) in [
            (None, 30),
            (Some(20_000), 20),
            (Some(1), 5),
            (Some(1 << 50), 50),
        ] {
            let mut client = sky.client();
            let ask = asked.map_or_else(oslo, |asked: u64| with(oslo(), "heartbeatMs", asked));
            client.ask("events/stream", ask).await;
            let active = client.hear("Active").await;
            assert_eq!(active["heartbeatMs"], granted * 1000);
            sky.rain("no", "rome", 0);
            let since = Instant::now();
            let beat = client.hear("Heartbeat").await;
            let waited = since.elapsed().as_secs();
            assert!((granted..=granted + 1).contains(&waited), "{waited}");
            // The client can go on after the rain in Rome, though it did not hear of it.
            assert_ne!(beat["cursor"], active["cursor"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_when_the_caller_loses_access() {
        let sky = Sky::new(9);
        // With news, and without.
        for town in ["oslo", "rome"] {
            sky.open.store(true, Ordering::SeqCst);
            let mut client = sky.client();
            client.ask("events/stream", oslo()).await;
            client.hear("Active").await;
            sky.open.store(false, Ordering::SeqCst);
            sky.rain("secret", town, 0);
            let since = Instant::now();
            let ended = client.hear("Terminated").await;
            check("ForbiddenError", &ended["error"]);
            assert!(since.elapsed() < Duration::from_secs(60));
            client.end().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_with_a_token_ends_after_an_hour() {
        let sky = Sky::new(9);
        let known = |_: &_| Some(Caller::verified("ana"));
        let mut client = Client::new(sky.server.clone().with_callers(known));
        let since = Instant::now();
        client.ask("events/stream", oslo()).await;
        client.hear("Active").await;
        for _ in 0..119 {
            client.hear("Heartbeat").await;
        }
        let last = client.next().await;
        assert!(last["result"].is_object(), "{last}");
        assert_eq!(since.elapsed().as_secs(), 3600);
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_reads_too_slowly_is_told_that_it_missed_something() {
        let sky = Sky::new(2);
        let mut client = sky.client();
        client.ask("events/stream", oslo()).await;
        client.hear("Active").await;
        let text = "x".repeat(40_000);
        for id in 0..50 {
            let (town, text) = ("oslo".to_owned(), text.clone());
            sky.feed
                .publish(id.to_string(), now(), Fell { town, text })
                .unwrap();
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let mut heard = Vec::new();
        while heard.last() != Some(&"49".to_owned()) {
            let said = client.next().await;
            let missed = said["method"] == "notifications/events/active";
            let kind = missed.then_some("gap");
            let kind = kind.or_else(|| said["params"]["eventId"].as_str()).unwrap();
            assert!(!missed || said["params"]["truncated"] == true, "{said}");
            heard.push(kind.to_owned());
        }
        assert!(heard.contains(&"gap".to_owned()), "{heard:?}");
        assert!(heard.len() < 50, "{heard:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_client_that_loses_access_does_not_get_the_rest() {
        let sky = Sky::new(99);
        let mut client = sky.client();
        client.ask("events/stream", oslo()).await;
        client.hear("Active").await;
        for id in 0..40 {
            let (town, text) = ("oslo".to_owned(), "x".repeat(40_000));
            sky.feed
                .publish(id.to_string(), now(), Fell { town, text })
                .unwrap();
        }
        // The first ones fill the connection, and the server waits.
        tokio::time::sleep(Duration::from_secs(120)).await;
        sky.open.store(false, Ordering::SeqCst);
        let mut heard = 0;
        while client.next().await["method"] == "notifications/events/event" {
            heard += 1;
        }
        assert!((1..10).contains(&heard), "{heard}");
        client.end().await;
    }

    #[tokio::test]
    async fn one_answer_does_not_hold_everything() {
        let sky = Sky::new(99);
        let mut client = sky.client();
        let mut cursor = client.poll(oslo()).await["cursor"].clone();
        for id in 0..40 {
            let (town, text) = ("oslo".to_owned(), "x".repeat(60_000));
            sky.feed
                .publish(id.to_string(), now(), Fell { town, text })
                .unwrap();
        }
        let (mut sizes, mut more) = (Vec::new(), true);
        while more {
            let batch = client.poll(with(oslo(), "cursor", cursor)).await;
            sizes.push(ids(&batch).len());
            cursor = batch["cursor"].clone();
            more = batch["hasMore"] == true;
        }
        assert_eq!(sizes, [18, 18, 4]);
    }

    #[tokio::test]
    async fn the_streams_have_a_limit_and_a_cancelled_one_makes_room() {
        let sky = Sky::new(9);
        let mut open = [sky.client(), sky.client()];
        for client in &mut open {
            client.ask("events/stream", oslo()).await;
            client.hear("Active").await;
        }
        let mut third = sky.client();
        let error = third.error("events/stream", oslo()).await;
        check("ResourceExhaustedError", &error);
        assert_eq!(error["data"], json!({"limit": "streams", "max": 2}));
        // Polls and other requests go on.
        third.poll(oslo()).await;

        let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {
            "requestId": 1,
            "_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"},
        }});
        open[0].send(cancel).await;
        let mut answer = error;
        while answer["method"] != "notifications/events/active" {
            third.ask("events/stream", oslo()).await;
            answer = third.next().await;
            tokio::task::yield_now().await;
        }
        // The cancelled one hears nothing more of the rain.
        sky.rain("one", "oslo", 0);
        assert_eq!(third.hear("Event").await["eventId"], "one");
        open[0].id = 9;
        open[0].poll(oslo()).await;
    }

    #[tokio::test]
    async fn one_caller_does_not_take_every_stream() {
        let sky = Sky::new(9);
        let ana = |_: &_| Some(Caller::verified("ana"));
        let bo = |_: &_| Some(Caller::verified("bo"));
        let mut first = Client::new(sky.server.clone().with_callers(ana));
        first.ask("events/stream", oslo()).await;
        first.hear("Active").await;
        let mut second = Client::new(sky.server.clone().with_callers(ana));
        let error = second.error("events/stream", oslo()).await;
        check("ResourceExhaustedError", &error);
        assert_eq!(error["data"], json!({"limit": "streamsOfCaller", "max": 1}));
        let mut other = Client::new(sky.server.clone().with_callers(bo));
        other.ask("events/stream", oslo()).await;
        other.hear("Active").await;
    }

    fn town(name: &str) -> Value {
        json!({"name": "rain.fell", "arguments": {"town": name}})
    }

    #[tokio::test(start_paused = true)]
    async fn code_that_fails_or_hangs_still_gets_an_answer() {
        let sky = Sky::new(9);
        let mut client = sky.client();
        let start = client.poll(town("strange")).await["cursor"].clone();
        sky.rain("one", "oslo", 0);
        let strange = with(town("strange"), "cursor", start);
        let error = client.error("events/poll", strange).await;
        assert_eq!(error["code"], -32603);
        sky.open.store(false, Ordering::SeqCst);
        for (method, name) in [
            ("events/poll", "broken"),
            ("events/poll", "stuck"),
            ("events/stream", "broken"),
            ("events/stream", "stuck"),
        ] {
            let error = client.error(method, town(name)).await;
            assert_eq!(error["code"], -32603, "{method} {name}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_with_a_reason_when_code_fails_or_hangs() {
        for name in ["strange", "broken", "stuck"] {
            let sky = Sky::new(9);
            let mut client = sky.client();
            client.ask("events/stream", town(name)).await;
            client.hear("Active").await;
            sky.open.store(false, Ordering::SeqCst);
            sky.rain("one", name, 0);
            let said = client.hear("Terminated").await;
            assert_eq!(said["error"]["code"], -32603, "{name}");
            client.end().await;
        }
    }

    #[tokio::test]
    async fn what_cannot_be_sent_is_not_published() {
        let sky = Sky::new(9);
        let (town, text) = ("oslo".to_owned(), "x".repeat(70_000));
        let error = sky
            .feed
            .publish("big", now(), Fell { town, text })
            .unwrap_err();
        assert!(
            matches!(error, PublishError::TooLarge { limit: 65_536, .. }),
            "{error}"
        );
        assert!(error.to_string().contains("send an ID"));
        let error = Feed::new(Plain, 1).publish("text", now(), "hello".to_owned());
        assert_eq!(error, Err(PublishError::NotAnObject { name: "plain" }));
    }

    macro_rules! event {
        ($event:ident, $name:expr, $arguments:ty) => {
            struct $event;

            impl Event for $event {
                const NAME: &'static str = $name;
                const DESCRIPTION: &'static str = "Happens.";
                type Arguments = $arguments;
                type Payload = String;

                async fn access(&self, _: &Caller, _: &$arguments) -> Access {
                    Access::Allowed
                }

                fn matches(&self, _: &$arguments, _: &String) -> bool {
                    true
                }
            }
        };
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Nothing {}

    #[derive(Deserialize, JsonSchema)]
    #[expect(dead_code, reason = "only its schema is read")]
    struct Loose {
        town: String,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only its schema is read")]
    struct Holds {
        inside: Option<Loose>,
    }

    #[derive(Deserialize, JsonSchema)]
    #[schemars(inline)]
    #[expect(dead_code, reason = "only its schema is read")]
    struct Inline {
        town: String,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only its schema is read")]
    struct HoldsInline {
        inside: Option<Inline>,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only its schema is read")]
    struct Routed {
        #[schemars(extend("x-mcp-header" = "Town"))]
        town: String,
    }

    event!(Plain, "plain", Nothing);
    event!(Open, "open", Loose);
    event!(Deep, "deep", Holds);
    event!(DeepInline, "deep-inline", HoldsInline);
    event!(Header, "header", Routed);

    fn refusal<E: Event>(event: E) -> String {
        let mut registry = Registry::new();
        registry.add(&Feed::new(event, 1));
        match registry.offer(1, now) {
            Err(error) => error.to_string(),
            Ok(_) => String::new(),
        }
    }

    #[test]
    fn arguments_that_hide_a_mistake_are_refused_at_the_start() {
        assert_eq!(refusal(Plain), "");
        assert!(refusal(Open).contains("deny_unknown_fields"));
        assert!(refusal(Deep).contains("deny_unknown_fields"));
        assert!(refusal(DeepInline).contains("deny_unknown_fields"));
        assert!(refusal(Header).contains("x-mcp-header"));
        let mut registry = Registry::new();
        let feed = Feed::new(Plain, 1);
        registry.add(&feed).add(&feed);
        let error = registry.offer(1, now).err();
        assert_eq!(error, Some(RegistryError::NameTwice { name: "plain" }));
    }
}
