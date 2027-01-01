//! Answers `events/subscribe` and `events/unsubscribe`.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use mcpref_core::{Answer, Caller};
use mcpref_events::{Delivery, Subscribing, fault, read};
use rmcp::ErrorData;
use rmcp::model::JsonObject;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

use crate::address::{Address, Trusted};
use crate::identity::identify;
use crate::line::{Courier, Line};
use crate::message::Message;
use crate::post::{MOST_AT_ONCE, Office, Places, Post, reason};
use crate::secret::{Names, Secret, Secrets, same};
use crate::store::{Errand, Store};

const MODE: &str = "webhook";

/// The shortest time that a client gets, so that it does not come back all the time.
const SHORTEST: Duration = Duration::from_secs(60);

/// The longest time that a client gets. By then the token of the caller may have expired, so the client has to
/// come back with a valid one.
const LONGEST: Duration = Duration::from_secs(3600);

/// How long a new subscription waits for the other questions of the same caller.
const PATIENCE: Duration = Duration::from_secs(10);

/// How many subscriptions there may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Of all callers together.
    pub all: usize,
    /// Of one caller.
    pub each: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            all: 1000,
            each: 100,
        }
    }
}

/// The system gives no random numbers, so nothing can be sent safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the system gave no random numbers for the webhooks")]
pub struct NoRandom;

/// Delivers events to webhooks. The subscriptions are in memory.
pub struct Webhooks {
    office: Arc<Office>,
    store: Arc<Store>,
    trusted: Vec<Trusted>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wanted {
    name: String,
    arguments: Option<JsonObject>,
    delivery: Target,
    ttl_ms: Option<NonZeroU64>,
}

#[derive(Deserialize)]
struct Target {
    mode: String,
    url: String,
    secret: String,
}

#[derive(Deserialize)]
struct Ended {
    name: String,
    arguments: Option<JsonObject>,
    delivery: Place,
}

#[derive(Deserialize)]
struct Place {
    url: String,
}

/// How long the subscription lasts for the time that the client suggests. It always has an end.
fn granted(suggested: Option<NonZeroU64>) -> Duration {
    suggested.map_or(LONGEST, |time| {
        Duration::from_millis(time.get()).clamp(SHORTEST, LONGEST)
    })
}

impl Webhooks {
    /// No subscriptions yet. `now` tells the time.
    pub fn new(
        post: Arc<dyn Post>,
        trusted: Vec<Trusted>,
        limits: Limits,
        now: fn() -> Timestamp,
    ) -> Result<Self, NoRandom> {
        let names = Names::new().ok_or(NoRandom)?;
        Ok(Self {
            office: Arc::new(Office::new(post, names, now)),
            store: Arc::new(Store::new(limits)),
            trusted,
        })
    }

    async fn begin(&self, asked: Subscribing) -> Result<JsonObject, ErrorData> {
        let wanted: Wanted = read(asked.params)?;
        if wanted.delivery.mode != MODE {
            return Err(fault::no_such_delivery(&wanted.delivery.mode));
        }
        let wrong = |text: &'static str| ErrorData::invalid_params(text, None);
        let address = Address::read(wanted.delivery.url).ok_or_else(|| {
            wrong("invalid value at 'delivery.url': give an https address of at most 2048 characters, without a password")
        })?;
        let secret = Secret::read(&wanted.delivery.secret).ok_or_else(|| {
            wrong("invalid value at 'delivery.secret': give 'whsec_' and the Base64 form of 24 to 64 random bytes")
        })?;
        let owner = asked.call.caller.name();
        let arguments = wanted.arguments.unwrap_or_default();
        let id = identify(owner, &address.text, &wanted.name, &arguments);
        let time = granted(wanted.ttl_ms);
        if let Some(answer) = self.renew(&id, &secret, time) {
            return Ok(answer);
        }
        self.store.room(owner)?;
        self.confirm(owner, &address, &id, &secret).await?;
        // The same request may have come twice, and the other one was faster.
        if let Some(answer) = self.renew(&id, &secret, time) {
            return Ok(answer);
        }
        let (before, until) = self.until(time);
        let reader = Arc::from(asked.reader);
        let who = (id, owner.to_owned(), address);
        let places = self.store.places(owner, Errand::Deliver);
        let line = Line::new(who, reader, places, secret, (asked.place.at, until));
        let line = self.store.add(line)?;
        let answer = json!({
            "id": line.id,
            "refreshBefore": before,
            "cursor": line.cursor(),
            "truncated": asked.place.truncated,
        });
        let courier = Courier {
            line,
            office: Arc::clone(&self.office),
            store: Arc::clone(&self.store),
        };
        tokio::spawn(courier.run(asked.call.closing));
        Ok(object(answer))
    }

    /// When a subscription ends that starts now, as the client reads it and as the server counts.
    fn until(&self, time: Duration) -> (String, Instant) {
        let shown = (self.office.now)();
        let shown = shown.checked_add(SignedDuration::try_from(time).unwrap_or_default());
        let now = Instant::now();
        let shown = shown.unwrap_or(Timestamp::MAX).to_string();
        (shown, now.checked_add(time).unwrap_or(now))
    }

    /// Keeps a subscription alive, if there is one. It goes on where it is, whatever cursor the client sent.
    fn renew(&self, id: &str, secret: &Secret, time: Duration) -> Option<JsonObject> {
        let (before, until) = self.until(time);
        let line = self
            .store
            .renew(id, |line| line.renew(secret.clone(), until))?;
        Some(object(json!({
            "id": line.id,
            "refreshBefore": before,
            "cursor": line.cursor(),
            "truncated": false,
            "deliveryStatus": line.status(),
        })))
    }

    /// Waits until this caller may ask one more address, but not for long, because the client waits too.
    async fn places(&self, owner: &str) -> Result<Places, ErrorData> {
        let own = self.store.places(owner, Errand::Ask);
        let now = Instant::now();
        let by = now.checked_add(PATIENCE).unwrap_or(now);
        let own = timeout_at(by, own.acquire_owned()).await;
        let own = own.map_err(|_| fault::exhausted("verificationsAtOnce", Errand::Ask.most()))?;
        let shared = timeout_at(by, self.office.shared()).await;
        let shared = shared.map_err(|_| fault::exhausted("requestsAtOnce", MOST_AT_ONCE))?;
        Ok(Places::new(own.ok(), shared))
    }

    /// Makes sure that the address wants the events. Otherwise anyone could make this server flood somebody
    /// else.
    async fn confirm(
        &self,
        owner: &str,
        address: &Address,
        id: &str,
        secret: &Secret,
    ) -> Result<(), ErrorData> {
        let failed = |fault| fault::callback(reason(fault));
        let is_trusted = self.trusted.iter().any(|one| one.holds(address));
        if is_trusted || self.store.has_asked(owner, address) {
            let checked = self.office.check(address, self.places(owner).await?).await;
            return checked.map_err(failed);
        }
        let names = &self.office.names;
        let challenge = names.next();
        let message = Message::verification(names, &challenge);
        let sent = {
            let places = self.places(owner).await?;
            // After the waiting, so that the questions of many minutes cannot go out in one.
            self.store.may_ask(owner, address)?;
            let at = (self.office.now)().as_second();
            let signature = Secrets::new(secret.clone()).sign(&message.id, at, &message.body);
            let signed = (at, signature.unwrap_or_default());
            self.office
                .send(address, id, &message, signed, places)
                .await
        };
        let reply = sent.map_err(failed)?;
        let said: Option<Value> = serde_json::from_slice(&reply.body).ok();
        let said = said.as_ref().and_then(|said| said["challenge"].as_str());
        let agreed = (200..300).contains(&reply.status) && same(&challenge, said.unwrap_or(""));
        let agreed = agreed.then_some(());
        agreed.ok_or_else(|| fault::callback("challenge_failed"))
    }
}

fn object(value: Value) -> JsonObject {
    match value {
        Value::Object(object) => object,
        _ => JsonObject::new(),
    }
}

impl Delivery for Webhooks {
    fn mode(&self) -> &'static str {
        MODE
    }

    fn subscribe(&self, subscribing: Subscribing) -> Answer<'_, JsonObject> {
        Box::pin(self.begin(subscribing))
    }

    fn unsubscribe(&self, params: Option<Value>, caller: Caller) -> Answer<'_, JsonObject> {
        Box::pin(async move {
            let ended: Ended = read(params)?;
            let arguments = ended.arguments.unwrap_or_default();
            let id = identify(caller.name(), &ended.delivery.url, &ended.name, &arguments);
            let ended = self.store.end(&id).then(JsonObject::new);
            ended.ok_or_else(|| fault::not_found("subscription"))
        })
    }
}
