//! What an address gets, and what the client hears. The messages are compared with the published schema.

#[cfg(test)]
mod webhooks {
    use std::cell::OnceCell;
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use hmac::{Hmac, KeyInit, Mac};
    use http::{Request, Uri};
    use jiff::{SignedDuration, Timestamp};
    use mcpref_core::{CallContext, Caller, ExtensionProvider};
    use mcpref_events::{Access, Event, Events, Feed, Registry};
    use mcpref_events_webhook::{Limits, Post, Trusted, Webhooks};
    use mcpref_https::{Fault, Reply};
    use rmcp::ErrorData;
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use sha2::Sha256;
    use tokio::time::{Instant, sleep};
    use tokio_util::sync::CancellationToken;

    const SCHEMA: &str = include_str!("../../mcpref-events/tests/events.schema.json");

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

    const OPEN: u8 = 0;
    const CLOSED: u8 = 1;
    const BROKEN: u8 = 2;
    const STUCK: u8 = 3;

    /// It rains in a town. Who may hear of it changes with `door`.
    struct Rain {
        door: Arc<AtomicU8>,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Place {
        town: String,
    }

    #[derive(Serialize, JsonSchema)]
    struct Fell {
        town: String,
    }

    impl Event for Rain {
        const NAME: &'static str = "rain.fell";
        const DESCRIPTION: &'static str = "It rained.";
        type Arguments = Place;
        type Payload = Fell;

        async fn access(&self, _: &Caller, _: &Place) -> Access {
            let door = self.door.load(Ordering::SeqCst);
            assert_ne!(door, BROKEN, "the author made a mistake");
            if door == STUCK {
                std::future::pending::<()>().await;
            }
            if door == OPEN {
                Access::Allowed
            } else {
                Access::Refused
            }
        }

        fn matches(&self, place: &Place, fell: &Fell) -> bool {
            assert_ne!(fell.town, "atlantis", "the author made a mistake");
            place.town == fell.town
        }
    }

    thread_local! {
        static START: OnceCell<Instant> = const { OnceCell::new() };
    }

    /// The clock of the test, which starts at noon on the first day of 2026.
    fn now() -> Timestamp {
        let noon: Timestamp = "2026-01-01T12:00:00Z".parse().unwrap();
        let since = START.with(|start| start.get_or_init(Instant::now).elapsed());
        noon + SignedDuration::try_from(since).unwrap()
    }

    /// A message that arrived.
    #[derive(Clone)]
    struct Got {
        url: String,
        headers: http::HeaderMap,
        raw: Vec<u8>,
        body: Value,
    }

    impl Got {
        fn header(&self, name: &str) -> &str {
            self.headers[name].to_str().unwrap()
        }

        fn signature(&self, secret: &str) -> String {
            let key = STANDARD.decode(secret.trim_start_matches("whsec_"));
            let mut mac = Hmac::<Sha256>::new_from_slice(&key.unwrap()).unwrap();
            let (id, at) = (self.header("webhook-id"), self.header("webhook-timestamp"));
            mac.update(format!("{id}.{at}.").as_bytes());
            mac.update(&self.raw);
            format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes()))
        }
    }

    /// The receivers of the world. What one says depends on its path and on the number of the event.
    #[derive(Default)]
    struct World {
        got: Mutex<Vec<Got>>,
        /// What the receivers say to an event instead of 200: its ID, and the status or the fault.
        bad: Mutex<Vec<(String, Result<u16, Fault>)>>,
        /// The requests to `/crowded` that ask about the address, and those that bring something.
        asks: Crowd,
        brings: Crowd,
    }

    /// Requests that are here at the same moment.
    #[derive(Default)]
    struct Crowd {
        here: AtomicUsize,
        most: AtomicUsize,
        /// While it is set, nobody leaves.
        is_held: AtomicBool,
    }

    /// The longest time that a test waits for another thread. It is long, because the computer may be busy.
    const PATIENCE: Duration = Duration::from_secs(20);

    impl Crowd {
        fn pass(&self, address: &Uri) {
            if address.path() != "/crowded" {
                return;
            }
            let here = self.here.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(here, Ordering::SeqCst);
            let since = std::time::Instant::now();
            std::thread::sleep(Duration::from_millis(50));
            while self.is_held.load(Ordering::SeqCst) && since.elapsed() < PATIENCE {
                std::thread::sleep(Duration::from_millis(1));
            }
            self.here.fetch_sub(1, Ordering::SeqCst);
        }

        fn hold(&self, is_held: bool) {
            self.is_held.store(is_held, Ordering::SeqCst);
        }

        fn most(&self) -> usize {
            self.most.load(Ordering::SeqCst)
        }

        fn here(&self) -> usize {
            self.here.load(Ordering::SeqCst)
        }

        /// Waits until this many are here.
        async fn has(&self, number: usize) {
            let since = std::time::Instant::now();
            while self.here() != number {
                assert!(since.elapsed() < PATIENCE, "{} are here", self.here());
                tokio::task::yield_now().await;
            }
        }
    }

    impl World {
        fn leads_outside(address: &Uri) -> Result<(), Fault> {
            let is_inside = address.host() == Some("inside.example");
            (!is_inside).then_some(()).ok_or(Fault::Unreachable)
        }
    }

    impl Post for World {
        fn check(&self, address: &Uri) -> Result<(), Fault> {
            self.asks.pass(address);
            Self::leads_outside(address)
        }

        fn send(&self, request: Request<Vec<u8>>) -> Result<Reply, Fault> {
            Self::leads_outside(request.uri())?;
            let (head, raw) = request.into_parts();
            let body: Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(head.method, "POST");
            check("WebhookBody", &body);
            let got = Got {
                url: head.uri.to_string(),
                headers: head.headers,
                raw,
                body: body.clone(),
            };
            self.got.lock().unwrap().push(got);
            let reply = |status, body: Value| Reply {
                status,
                body: body.to_string().into_bytes(),
            };
            if body["type"] == "verification" {
                self.asks.pass(&head.uri);
                let echo = json!({"challenge": body["challenge"]});
                return match head.uri.path() {
                    "/deaf" => Ok(reply(200, json!({"challenge": "something else"}))),
                    "/silent" => Ok(reply(204, json!(null))),
                    "/broken" => Ok(reply(500, echo)),
                    "/moved" => Ok(reply(302, echo)),
                    "/slow" => Err(Fault::TimedOut),
                    "/unsafe" => Err(Fault::Tls),
                    _ => Ok(reply(200, echo)),
                };
            }
            self.brings.pass(&head.uri);
            self.answer(&body["eventId"])
                .map(|status| reply(status, json!(null)))
        }
    }

    impl World {
        fn answer(&self, event: &Value) -> Result<u16, Fault> {
            let bad = self.bad.lock().unwrap().clone();
            let bad = bad.into_iter().find(|(id, _)| event == id.as_str());
            bad.map_or(Ok(200), |(_, bad)| bad)
        }

        fn got(&self) -> Vec<Got> {
            self.got.lock().unwrap().clone()
        }

        fn events(&self) -> Vec<Got> {
            let mut got = self.got();
            got.retain(|one| one.body["type"] != "verification");
            got
        }

        fn ids(&self) -> Vec<String> {
            let id = |one: &Got| one.body["eventId"].as_str().unwrap_or("").to_owned();
            self.events().iter().map(id).collect()
        }

        fn say(&self, event: &str, what: Result<u16, Fault>) {
            let mut bad = self.bad.lock().unwrap();
            bad.retain(|(id, _)| id != event);
            bad.push((event.to_owned(), what));
        }
    }

    struct Sky {
        feed: Feed<Rain>,
        door: Arc<AtomicU8>,
        world: Arc<World>,
        events: Events,
        closing: CancellationToken,
    }

    fn secret(byte: u8) -> String {
        format!("whsec_{}", STANDARD.encode([byte; 32]))
    }

    fn at(url: &str) -> Value {
        json!({
            "name": "rain.fell",
            "arguments": {"town": "oslo"},
            "delivery": {"mode": "webhook", "url": url, "secret": secret(1)},
        })
    }

    const HOOK: &str = "https://hooks.example/a";

    fn with(mut params: Value, path: &str, value: impl Into<Value>) -> Value {
        match path.split_once('.') {
            Some((first, second)) => params[first][second] = value.into(),
            None => params[path] = value.into(),
        }
        params
    }

    fn some_seconds() -> Duration {
        Duration::from_secs(2)
    }

    impl Sky {
        fn new() -> Self {
            Self::with(20, Limits::default())
        }

        fn with(keep: usize, limits: Limits) -> Self {
            now();
            let door = Arc::new(AtomicU8::new(OPEN));
            let rain = Rain {
                door: Arc::clone(&door),
            };
            let feed = Feed::new(rain, keep);
            let world = Arc::new(World::default());
            let post: Arc<dyn Post> = Arc::<World>::clone(&world);
            let trusted: Vec<Trusted> = ["https://Friend.example", "https://inside.example:443/"]
                .map(|text| text.parse().unwrap())
                .into();
            let webhooks = Webhooks::new(post, trusted, limits, now).unwrap();
            let mut registry = Registry::new();
            registry.add(&feed);
            let events = registry.offer(2, now).unwrap();
            Self {
                feed,
                door,
                world,
                events: events.with_delivery(Arc::new(webhooks)),
                closing: CancellationToken::new(),
            }
        }

        fn rain(&self, id: &str) {
            let town = "oslo".to_owned();
            self.feed.publish(id, now(), Fell { town }).unwrap();
        }

        async fn ask(
            &self,
            method: &'static str,
            who: &str,
            params: Value,
        ) -> Result<Value, ErrorData> {
            let mut call = CallContext::detached(1, Caller::verified(who));
            call.closing = self.closing.clone();
            let answer = self.events.handle(method, Some(params), call).await;
            answer.map(Value::Object)
        }

        async fn subscribe(&self, params: Value) -> Value {
            let answer = self.ask("events/subscribe", "ana", params).await.unwrap();
            let whole = with(answer.clone(), "resultType", "complete");
            check("SubscribeEventsResult", &whole);
            answer
        }

        /// `subscribe`, for a task of its own.
        async fn start(self: Arc<Self>, who: String, params: Value) -> Result<Value, ErrorData> {
            self.ask("events/subscribe", &who, params).await
        }

        async fn refused(&self, method: &'static str, who: &str, params: Value) -> Value {
            let error = self.ask(method, who, params).await.unwrap_err();
            serde_json::to_value(error).unwrap()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_gets_signed_events_after_it_agreed() {
        let sky = Sky::new();
        let list = sky.ask("events/list", "ana", json!({})).await.unwrap();
        let modes = &list["events"][0]["delivery"];
        assert_eq!(*modes, json!(["push", "poll", "webhook"]));

        sky.rain("before");
        let answer = sky.subscribe(at(HOOK)).await;
        assert_eq!(answer["truncated"], false);
        assert!(answer.get("deliveryStatus").is_none());
        sky.rain("one");
        sleep(some_seconds()).await;

        let got = sky.world.got();
        let [asked, event] = got.as_slice() else {
            unreachable!("{} messages", got.len());
        };
        assert_eq!(asked.body["type"], "verification");
        assert!(asked.header("webhook-id").starts_with("msg_verification_"));
        assert_eq!(event.body["eventId"], "one");
        assert_eq!(event.body["data"], json!({"town": "oslo"}));
        assert!(event.header("webhook-id").starts_with("msg_"));
        for one in [asked, event] {
            assert_eq!(one.url, HOOK);
            assert_eq!(one.header("content-type"), "application/json");
            assert_eq!(one.header("x-mcp-subscription-id"), answer["id"]);
            assert_eq!(one.header("webhook-signature"), one.signature(&secret(1)));
            let at: i64 = one.header("webhook-timestamp").parse().unwrap();
            assert!((now().as_second() - at) < 5);
        }
        assert_ne!(event.body["cursor"], answer["cursor"]);
        let again = sky.subscribe(at(HOOK)).await;
        assert_eq!(again["cursor"], event.body["cursor"]);
        assert_eq!(again["id"], answer["id"]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_that_does_not_agree_gets_nothing() {
        let sky = Sky::new();
        for (path, reason) in [
            ("deaf", "challenge_failed"),
            ("silent", "challenge_failed"),
            ("broken", "challenge_failed"),
            ("moved", "challenge_failed"),
            ("slow", "timeout"),
            ("unsafe", "tls_error"),
        ] {
            let url = format!("https://hooks.example/{path}");
            let error = sky.refused("events/subscribe", "ana", at(&url)).await;
            check("CallbackEndpointError", &error);
            assert_eq!(error["data"], json!({"reason": reason}), "{path}");
        }
        sky.rain("one");
        sleep(some_seconds()).await;
        assert!(sky.world.events().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_request_is_refused() {
        let sky = Sky::new();
        let long = format!("https://hooks.example/{}", "a".repeat(2048));
        for (path, value, code) in [
            ("delivery.url", "http://hooks.example/a", -32602),
            ("delivery.url", "https://ana:pw@hooks.example/a", -32602),
            ("delivery.url", "hooks.example", -32602),
            ("delivery.url", "https:///a", -32602),
            ("delivery.url", &long, -32602),
            ("delivery.secret", "whsec_c2hvcnQ=", -32602),
            ("delivery.secret", &"a".repeat(40), -32602),
            ("delivery.mode", "pigeon", -32026),
            ("ttlMs", "soon", -32602),
            ("name", "snow.fell", -32023),
        ] {
            let params = with(at(HOOK), path, value);
            let error = sky.refused("events/subscribe", "ana", params).await;
            assert_eq!(error["code"], code, "{path} {value}: {error}");
        }
        assert!(sky.world.got().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_caller_who_may_hear_of_it_can_subscribe() {
        let sky = Sky::new();
        for method in ["events/subscribe", "events/unsubscribe"] {
            // Whatever else is wrong with the request.
            let call = CallContext::detached(1, Caller::claimed("ana"));
            let answer = sky.events.handle(method, Some(json!({})), call).await;
            assert_eq!(answer.unwrap_err().code.0, -32024);
        }
        sky.door.store(CLOSED, Ordering::SeqCst);
        let error = sky.refused("events/subscribe", "ana", at(HOOK)).await;
        assert_eq!(error["code"], -32024);
        assert!(sky.world.got().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_is_asked_once_for_each_caller() {
        let sky = Sky::new();
        let bergen = with(at(HOOK), "arguments.town", "bergen");
        let first = sky.subscribe(at(HOOK)).await;
        let second = sky.subscribe(bergen).await;
        sky.subscribe(at(HOOK)).await;
        assert_ne!(first["id"], second["id"]);
        assert_eq!(sky.world.got().len(), 1);
        let other = sky.ask("events/subscribe", "bo", at(HOOK)).await.unwrap();
        assert_ne!(first["id"], other["id"]);
        assert_eq!(sky.world.got().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_trusted_host_is_not_asked_but_still_checked() {
        let sky = Sky::new();
        sky.subscribe(at("https://friend.example/x")).await;
        sky.subscribe(at("https://FRIEND.example:443/y")).await;
        sky.subscribe(at("https://friend.example./z")).await;
        assert!(sky.world.got().is_empty());
        sky.subscribe(at("https://friend.example:8443/x")).await;
        sky.subscribe(at("https://friend.example.hooks.example/x"))
            .await;
        assert_eq!(sky.world.got().len(), 2);
        let inside = at("https://inside.example/x");
        let error = sky.refused("events/subscribe", "ana", inside).await;
        assert_eq!(error["data"], json!({"reason": "connection_refused"}));
    }

    #[test]
    fn a_trusted_host_is_a_whole_host() {
        for bad in [
            "hooks.example",
            "http://hooks.example",
            "https://hooks.example/a",
            "https://hooks.example/?a",
            "https://a@hooks.example",
            "",
        ] {
            assert!(bad.parse::<Trusted>().is_err(), "{bad}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_event_is_sent_again_until_it_arrives() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        sky.world.say("one", Err(Fault::TimedOut));
        sky.rain("one");
        sleep(some_seconds()).await;
        let status = sky.subscribe(at(HOOK)).await["deliveryStatus"].clone();
        assert_eq!(status["lastError"], "timeout");
        assert_eq!(status["lastDeliveryAt"], json!(null));
        assert!(status["failedSince"].is_string());
        sky.world.say("one", Ok(503));
        sleep(Duration::from_secs(6)).await;
        sky.world.say("one", Ok(200));
        sleep(Duration::from_mins(9)).await;

        let got = sky.world.events();
        assert_eq!(got.len(), 3);
        for pair in got.windows(2) {
            assert_eq!(pair[0].header("webhook-id"), pair[1].header("webhook-id"));
            let at = |one: &Got| one.header("webhook-timestamp").to_owned();
            assert_ne!(at(&pair[0]), at(&pair[1]));
            let signature = pair[1].signature(&secret(1));
            assert_eq!(pair[1].header("webhook-signature"), signature);
        }
        let status = sky.subscribe(at(HOOK)).await["deliveryStatus"].clone();
        assert_eq!(status["lastError"], json!(null));
        assert!(status["lastDeliveryAt"].is_string());
        assert!(status.get("failedSince").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn an_event_that_cannot_arrive_is_given_up() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        for (id, status, attempts) in [
            ("gone", 410, 1),
            ("large", 413, 1),
            ("moved", 301, 5),
            ("refused", 404, 5),
        ] {
            sky.world.say(id, Ok(status));
            sky.rain(id);
            sleep(Duration::from_mins(12)).await;
            let answer = sky.subscribe(at(HOOK)).await;
            let sent = sky.world.ids().iter().filter(|one| *one == id).count();
            assert_eq!(sent, attempts, "{id}");
            assert_eq!(answer["deliveryStatus"]["lastError"], "http_4xx");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_fails_holds_up_only_the_cursor() {
        let sky = Sky::new();
        let start = sky.subscribe(at(HOOK)).await["cursor"].clone();
        sky.world.say("one", Ok(500));
        sky.rain("one");
        sky.rain("two");
        sleep(some_seconds()).await;
        let got = sky.world.events();
        let two = got.iter().find(|one| one.body["eventId"] == "two").unwrap();
        // The client can ask for the first one again.
        assert_eq!(two.body["cursor"], start);
        assert_eq!(sky.subscribe(at(HOOK)).await["cursor"], start);
        sky.world.say("one", Ok(200));
        sleep(Duration::from_secs(10)).await;
        assert_ne!(sky.subscribe(at(HOOK)).await["cursor"], start);
        assert_eq!(sky.world.ids().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_window_waits_and_loses_nothing() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        let all: Vec<String> = (0..20).map(|number| format!("e{number}")).collect();
        for id in &all {
            sky.world.say(id, Ok(500));
        }
        for id in &all {
            sky.rain(id);
        }
        sleep(some_seconds()).await;
        assert_eq!(sky.world.ids().len(), 8);
        for id in &all {
            sky.world.say(id, Ok(200));
        }
        sleep(Duration::from_secs(30)).await;
        let mut arrived = sky.world.ids().split_off(8);
        arrived.sort();
        let mut all = all.clone();
        all.sort();
        assert_eq!(arrived, all);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_hears_more_once_the_access_is_gone() {
        for (door, code) in [(CLOSED, -32024), (BROKEN, -32603)] {
            let sky = Sky::new();
            sky.subscribe(at(HOOK)).await;
            // It fails first, and is not sent again.
            sky.world.say("one", Ok(500));
            sky.rain("one");
            sleep(some_seconds()).await;
            sky.door.store(door, Ordering::SeqCst);
            sky.rain("two");
            sleep(Duration::from_mins(10)).await;
            let got = sky.world.events();
            assert_eq!(got.len(), 2);
            assert_eq!(got[1].body["type"], "terminated");
            assert_eq!(got[1].body["error"]["code"], code);
            let id = got[1].header("webhook-id");
            assert!(id.starts_with("msg_terminated_"));
            let gone = sky.refused("events/unsubscribe", "ana", at(HOOK)).await;
            assert_eq!(gone["code"], -32023);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_of_the_access_that_hangs_is_made_again() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        sky.door.store(STUCK, Ordering::SeqCst);
        sky.rain("one");
        sleep(Duration::from_secs(8)).await;
        assert!(sky.world.ids().is_empty());
        sky.door.store(OPEN, Ordering::SeqCst);
        let status = sky.subscribe(at(HOOK)).await["deliveryStatus"].clone();
        assert_eq!(status["lastError"], "timeout");
        sleep(Duration::from_mins(1)).await;
        assert_eq!(sky.world.ids(), ["one"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_subscription_ends_unless_it_is_renewed() {
        let sky = Sky::new();
        let minute = || with(at(HOOK), "ttlMs", 60_000);
        sky.subscribe(minute()).await;
        sleep(Duration::from_secs(50)).await;
        sky.subscribe(minute()).await;
        sleep(Duration::from_secs(50)).await;
        sky.rain("one");
        sleep(some_seconds()).await;
        assert_eq!(sky.world.ids(), ["one"]);
        sleep(Duration::from_secs(10)).await;
        sky.rain("two");
        sleep(some_seconds()).await;
        assert_eq!(sky.world.ids(), ["one"]);
        let gone = sky.refused("events/unsubscribe", "ana", at(HOOK)).await;
        assert_eq!(gone["data"]["kind"], "subscription");
    }

    #[tokio::test(start_paused = true)]
    async fn a_shorter_time_counts_at_once() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        // By now the server waits for the end of the hour.
        sleep(some_seconds()).await;
        sky.subscribe(with(at(HOOK), "ttlMs", 60_000)).await;
        sleep(Duration::from_secs(61)).await;
        sky.rain("one");
        sleep(some_seconds()).await;
        assert!(sky.world.ids().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn the_time_always_has_an_end() {
        let sky = Sky::new();
        for (asked, minutes) in [
            (json!(null), 60),
            (json!(1), 1),
            (json!(600_000), 10),
            (json!(u64::MAX), 60),
        ] {
            let before = now();
            let answer = sky.subscribe(with(at(HOOK), "ttlMs", asked)).await;
            let end: Timestamp = answer["refreshBefore"].as_str().unwrap().parse().unwrap();
            let granted = end.duration_since(before).as_secs();
            assert!((minutes * 60..minutes * 60 + 5).contains(&granted));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_owner_can_end_a_subscription() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        let other = sky.refused("events/unsubscribe", "bo", at(HOOK)).await;
        assert_eq!(other["code"], -32023);
        sky.rain("one");
        sleep(some_seconds()).await;
        let ended = sky.ask("events/unsubscribe", "ana", at(HOOK)).await;
        assert_eq!(ended.unwrap(), json!({}));
        sky.rain("two");
        sleep(some_seconds()).await;
        assert_eq!(sky.world.ids(), ["one"]);
        let again = sky.refused("events/unsubscribe", "ana", at(HOOK)).await;
        assert_eq!(again["code"], -32023);
    }

    #[tokio::test(start_paused = true)]
    async fn both_secrets_count_after_a_change() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        sky.subscribe(with(at(HOOK), "delivery.secret", secret(2)))
            .await;
        sky.rain("one");
        sleep(Duration::from_mins(11)).await;
        sky.rain("two");
        sleep(some_seconds()).await;
        let got = sky.world.events();
        let (new, old) = (got[0].signature(&secret(2)), got[0].signature(&secret(1)));
        assert_eq!(
            got[0].header("webhook-signature"),
            format!("{new} {old}").as_str()
        );
        let new = got[1].signature(&secret(2));
        assert_eq!(got[1].header("webhook-signature"), new);
    }

    #[tokio::test(start_paused = true)]
    async fn the_client_hears_that_it_missed_something() {
        let sky = Sky::with(2, Limits::default());
        sky.subscribe(at(HOOK)).await;
        for id in ["one", "two", "three", "four"] {
            sky.rain(id);
        }
        sleep(some_seconds()).await;
        let got = sky.world.events();
        let gap = got.iter().find(|one| one.body["type"] == "gap").unwrap();
        assert!(gap.header("webhook-id").starts_with("msg_gap_"));
        assert_eq!(got.len(), 3);
        let resumed = with(at(HOOK), "cursor", gap.body["cursor"].clone());
        sky.ask("events/unsubscribe", "ana", at(HOOK))
            .await
            .unwrap();
        // From the cursor of the gap on, nothing is missing.
        assert_eq!(sky.subscribe(resumed).await["truncated"], false);
        sleep(some_seconds()).await;
        let mut ids = sky.world.ids().split_off(3);
        ids.sort();
        assert_eq!(ids, ["four", "three"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_goes_on_from_its_cursor() {
        let sky = Sky::new();
        let cursor = sky.subscribe(at(HOOK)).await["cursor"].clone();
        sky.ask("events/unsubscribe", "ana", at(HOOK))
            .await
            .unwrap();
        sky.rain("one");
        let answer = sky.subscribe(with(at(HOOK), "cursor", cursor)).await;
        assert_eq!(answer["truncated"], false);
        sleep(some_seconds()).await;
        assert_eq!(sky.world.ids(), ["one"]);
        let unknown = with(at("https://hooks.example/b"), "cursor", "old-7");
        assert_eq!(sky.subscribe(unknown).await["truncated"], true);
    }

    #[tokio::test(start_paused = true)]
    async fn there_is_a_limit_for_one_caller_and_for_all() {
        let sky = Sky::with(9, Limits { all: 3, each: 2 });
        let url = |number: u8| at(&format!("https://friend.example/{number}"));
        sky.subscribe(url(1)).await;
        sky.subscribe(url(2)).await;
        let error = sky.refused("events/subscribe", "ana", url(3)).await;
        assert_eq!(error["code"], -32025);
        assert_eq!(error["data"], json!({"limit": "subscriptions", "max": 2}));
        // Renewing needs no room.
        sky.subscribe(url(1)).await;
        sky.ask("events/subscribe", "bo", url(1)).await.unwrap();
        let error = sky.refused("events/subscribe", "cy", url(1)).await;
        assert_eq!(error["data"]["max"], 3);
        sky.ask("events/unsubscribe", "ana", url(1)).await.unwrap();
        sky.ask("events/subscribe", "cy", url(1)).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_can_make_the_server_flood_an_address() {
        let sky = Sky::new();
        let deaf = || at("https://hooks.example/deaf");
        for _ in 0..10 {
            let error = sky.refused("events/subscribe", "ana", deaf()).await;
            assert_eq!(error["code"], -32027);
        }
        let error = sky.refused("events/subscribe", "ana", deaf()).await;
        assert_eq!(error["code"], -32025);
        let error = sky.refused("events/subscribe", "bo", deaf()).await;
        assert_eq!(error["code"], -32027);
        // The same host with a dot at its end is still the same host.
        let dotted = || at("https://hooks.example./deaf");
        let error = sky.refused("events/subscribe", "ana", dotted()).await;
        assert_eq!(error["code"], -32025);
        for number in 0..100 {
            let who = format!("caller {number}");
            sky.refused("events/subscribe", &who, deaf()).await;
        }
        assert_eq!(sky.world.got().len(), 60);
        sleep(Duration::from_secs(61)).await;
        let error = sky.refused("events/subscribe", "ana", deaf()).await;
        assert_eq!(error["code"], -32027);
    }

    #[tokio::test(start_paused = true)]
    async fn a_mistake_in_the_event_ends_the_subscription() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        let town = "atlantis".to_owned();
        sky.feed.publish("one", now(), Fell { town }).unwrap();
        sleep(some_seconds()).await;
        let last = sky.world.got()[1].body.clone();
        assert_eq!(last["type"], "terminated");
        assert_eq!(last["error"]["code"], -32603);
        let gone = sky.refused("events/unsubscribe", "ana", at(HOOK)).await;
        assert_eq!(gone["code"], -32023);
    }

    #[tokio::test(start_paused = true)]
    async fn one_caller_takes_only_some_of_the_places() {
        let sky = Sky::new();
        for port in 1..=3 {
            let url = format!("https://friend.example:{port}/crowded");
            sky.subscribe(at(&url)).await;
        }
        for number in 0..8 {
            sky.rain(&number.to_string());
        }
        sleep(Duration::from_secs(60)).await;
        assert_eq!(sky.world.ids().len(), 24);
        assert!(sky.world.brings.most() <= 8);
    }

    /// Subscribes to all of these at the same moment.
    async fn crowd(sky: &Arc<Sky>, all: impl Iterator<Item = Value>) {
        let mut asks = tokio::task::JoinSet::new();
        for params in all {
            let sky = Arc::clone(sky);
            asks.spawn(async move { sky.subscribe(params).await });
        }
        assert_eq!(asks.join_all().await.len(), 20);
        assert!(sky.world.asks.most() <= 4);
    }

    #[tokio::test(start_paused = true)]
    async fn a_caller_who_subscribes_often_takes_only_some_of_the_places() {
        let hosts = (0..20).map(|number| at(&format!("https://h{number}.example/crowded")));
        crowd(&Arc::new(Sky::new()), hosts).await;
        // The host is trusted, so nobody asks it.
        let known = at("https://friend.example/crowded");
        let towns = (0..20).map(|number| format!("town {number}"));
        let towns = towns.map(|town| with(known.clone(), "arguments", json!({"town": town})));
        crowd(&Arc::new(Sky::new()), towns).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_subscription_gives_no_new_places() {
        let sky = Sky::new();
        let address = || at("https://friend.example/crowded");
        let start = sky.subscribe(address()).await["cursor"].clone();
        sky.world.brings.hold(true);
        for number in 0..8 {
            sky.rain(&number.to_string());
        }
        sky.world.brings.has(8).await;
        // A new address does not have to wait for them.
        sky.subscribe(at(HOOK)).await;
        assert_eq!(sky.world.brings.here(), 8);
        let ended = sky.ask("events/unsubscribe", "ana", address()).await;
        assert!(ended.is_ok());
        sky.subscribe(with(address(), "cursor", start)).await;
        let since = std::time::Instant::now();
        while since.elapsed() < Duration::from_millis(200) {
            tokio::task::yield_now().await;
        }
        assert_eq!(sky.world.brings.most(), 8);
        sky.world.brings.hold(false);
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_hears_which_limit_it_met() {
        let sky = Arc::new(Sky::new());
        sky.world.asks.hold(true);
        let mut asks = Vec::new();
        for number in 0..64 {
            let url = format!("https://friend.example/crowded?{number}");
            let (sky, who) = (Arc::clone(&sky), format!("caller {}", number / 4));
            asks.push(tokio::spawn(sky.start(who, at(&url))));
        }
        sky.world.asks.has(64).await;
        let late = tokio::spawn(Arc::clone(&sky).start("ana".to_owned(), at(HOOK)));
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(11)).await;
        let error = late.await.unwrap().unwrap_err();
        assert_eq!(
            error.data,
            Some(json!({"limit": "requestsAtOnce", "max": 64}))
        );
        sky.world.asks.hold(false);
        for one in asks {
            assert!(one.await.unwrap().is_ok());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn many_last_messages_take_only_some_of_the_places() {
        let sky = Sky::new();
        for number in 0..20 {
            let url = format!("https://friend.example/crowded?{number}");
            sky.subscribe(at(&url)).await;
        }
        sky.door.store(CLOSED, Ordering::SeqCst);
        sky.rain("one");
        sleep(Duration::from_mins(1)).await;
        assert_eq!(sky.world.got().len(), 20);
        assert!(sky.world.brings.most() <= 8);
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_that_waits_too_long_is_not_asked() {
        let sky = Arc::new(Sky::new());
        sky.world.asks.hold(true);
        let start = |params| {
            let sky = Arc::clone(&sky);
            tokio::spawn(sky.start("ana".to_owned(), params))
        };
        let slow = [1, 2, 3, 4].map(|n| start(at(&format!("https://h{n}.example/crowded"))));
        sky.world.asks.has(4).await;
        let victim = |number| at(&format!("https://hooks.example/{number}"));
        let late: Vec<_> = (0..10).map(|number| start(victim(number))).collect();
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(11)).await;
        for one in late {
            let error = one.await.unwrap().unwrap_err();
            assert_eq!(error.code.0, -32025);
        }
        sky.world.asks.hold(false);
        for one in slow {
            assert!(one.await.unwrap().is_ok());
        }
        // Nobody asked the address, so none of the ten was counted.
        for number in 0..10 {
            sky.subscribe(victim(number)).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_caller_can_ask_only_some_addresses() {
        let sky = Sky::new();
        for number in 0..30 {
            sky.subscribe(at(&format!("https://h{number}.example/x")))
                .await;
        }
        let one_more = || at("https://more.example/x");
        let error = sky.refused("events/subscribe", "ana", one_more()).await;
        assert_eq!(error["data"]["max"], 30, "{error}");
        assert!(sky.ask("events/subscribe", "bo", one_more()).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn the_same_request_twice_delivers_once() {
        let sky = Sky::new();
        let ask = || sky.subscribe(at(HOOK));
        let (one, two) = tokio::join!(ask(), ask());
        assert_eq!(one["id"], two["id"]);
        sky.rain("one");
        sleep(some_seconds()).await;
        assert_eq!(sky.world.ids(), ["one"]);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_sent_once_the_server_stops() {
        let sky = Sky::new();
        sky.subscribe(at(HOOK)).await;
        sky.closing.cancel();
        sky.rain("one");
        sleep(some_seconds()).await;
        assert!(sky.world.ids().is_empty());
    }
}
