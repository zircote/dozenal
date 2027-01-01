//! Answers the methods of the extension.

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::Timestamp;
use mcpref_core::{Answer, CallContext, Caller, ExtensionProvider, page};
use rmcp::ErrorData;
use rmcp::model::JsonObject;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::feed::{Place, Reader, oldest};
use crate::places::Places;
use crate::registry::Entry;
use crate::{Access, Delivery, Subscribing, author, fault, stream};

/// How many types of events go on one page of the list.
const PAGE_SIZE: usize = 50;

/// How many occurrences a client gets at once, unless it asks for fewer.
const MOST_EVENTS: usize = 50;

/// When to ask again, in milliseconds.
const NEXT_POLL: u64 = 5000;

/// The events of a server.
pub struct Events {
    entries: BTreeMap<&'static str, Entry>,
    now: fn() -> Timestamp,
    streams: Places,
    delivery: Option<Arc<dyn Delivery>>,
}

/// What a client wants to hear of, and from where on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wanted {
    name: String,
    arguments: Option<JsonObject>,
    cursor: Option<String>,
    max_age_ms: Option<u64>,
    max_events: Option<std::num::NonZeroUsize>,
    heartbeat_ms: Option<std::num::NonZeroU64>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Listed {
    cursor: Option<String>,
}

/// Reads what a client sent. The error says where it is wrong.
pub fn read<T: DeserializeOwned>(params: Option<Value>) -> Result<T, ErrorData> {
    let params = params.unwrap_or_else(|| json!({}));
    serde_path_to_error::deserialize(params).map_err(|error| {
        let text = format!("invalid value at '{}': {}", error.path(), error.inner());
        ErrorData::invalid_params(text, None)
    })
}

fn object(value: Value) -> JsonObject {
    match value {
        Value::Object(object) => object,
        _ => JsonObject::new(),
    }
}

impl Events {
    pub(crate) fn new(
        entries: BTreeMap<&'static str, Entry>,
        streams: usize,
        now: fn() -> Timestamp,
    ) -> Self {
        Self {
            entries,
            now,
            streams: Places::new(streams),
            delivery: None,
        }
    }

    /// Also delivers in this way. Every type of event then offers it.
    #[must_use]
    pub fn with_delivery(mut self, delivery: Arc<dyn Delivery>) -> Self {
        for entry in self.entries.values_mut() {
            if let Some(modes) = entry.shown["delivery"].as_array_mut() {
                modes.push(delivery.mode().into());
            }
        }
        self.delivery = Some(delivery);
        self
    }

    fn list(&self, params: Option<Value>) -> Result<JsonObject, ErrorData> {
        let Listed { cursor } = read(params)?;
        let all = self.entries.iter().collect();
        let page = page(all, cursor.as_deref(), PAGE_SIZE, |(name, _)| name)?;
        let shown: Vec<&Value> = page.items.iter().map(|(_, entry)| &entry.shown).collect();
        let mut result = json!({"events": shown});
        if let Some(next) = page.next {
            result["nextCursor"] = next.into();
        }
        Ok(object(result))
    }

    /// Opens a feed, if the caller may hear of the event.
    async fn open(
        &self,
        wanted: &mut Wanted,
        caller: Caller,
    ) -> Result<(Box<dyn Reader>, Place), ErrorData> {
        let entry = self.entries.get(wanted.name.as_str());
        let entry = entry.ok_or_else(|| fault::not_found("event"))?;
        let reader = (entry.open)(wanted.arguments.take(), caller)?;
        if author::access(reader.as_ref()).await? == Access::Refused {
            return Err(fault::forbidden("no access"));
        }
        let oldest = wanted.max_age_ms.map(|age| oldest((self.now)(), age));
        let place = reader.start(wanted.cursor.as_deref(), oldest);
        Ok((reader, place))
    }

    async fn poll(
        &self,
        params: Option<Value>,
        call: CallContext,
    ) -> Result<JsonObject, ErrorData> {
        let mut wanted: Wanted = read(params)?;
        let (reader, place) = self.open(&mut wanted, call.caller).await?;
        let most = wanted.max_events.map_or(MOST_EVENTS, usize::from);
        let batch = reader.read(place.at, most.min(MOST_EVENTS));
        let events: Vec<JsonObject> = batch.events.into_iter().map(|(one, _)| one).collect();
        Ok(object(json!({
            "events": events,
            "cursor": reader.cursor(batch.next),
            "truncated": place.truncated || batch.start.truncated,
            "hasMore": batch.more,
            "nextPollMs": NEXT_POLL,
        })))
    }

    async fn stream(
        &self,
        params: Option<Value>,
        call: CallContext,
    ) -> Result<JsonObject, ErrorData> {
        let mut wanted: Wanted = read(params)?;
        let (reader, place) = self.open(&mut wanted, call.caller.clone()).await?;
        let _held = self.streams.take(&call.caller)?;
        let heartbeat = stream::heartbeat(wanted.heartbeat_ms);
        stream::run(reader.as_ref(), place, heartbeat, &call).await;
        Ok(object(json!({"_meta": call.notices.meta()})))
    }

    /// The specification refuses a caller without a token before anything else.
    fn subscribes(caller: &Caller) -> Result<(), ErrorData> {
        let verified = caller.is_verified().then_some(());
        verified.ok_or_else(|| fault::forbidden("webhooks need authorization"))
    }

    async fn subscribe(
        &self,
        params: Option<Value>,
        call: CallContext,
    ) -> Result<JsonObject, ErrorData> {
        Self::subscribes(&call.caller)?;
        let Some(delivery) = &self.delivery else {
            let Named { name } = read(params)?;
            let entry = self.entries.get(name.as_str());
            return Err(entry.map_or_else(
                || fault::not_found("event"),
                |_| fault::no_such_delivery("webhook"),
            ));
        };
        let mut wanted: Wanted = read(params.clone())?;
        let (reader, place) = self.open(&mut wanted, call.caller.clone()).await?;
        let subscribing = Subscribing {
            params,
            reader,
            place,
            call,
        };
        delivery.subscribe(subscribing).await
    }

    async fn unsubscribe(
        &self,
        params: Option<Value>,
        caller: Caller,
    ) -> Result<JsonObject, ErrorData> {
        Self::subscribes(&caller)?;
        let Named { .. } = read(params.clone())?;
        match &self.delivery {
            Some(delivery) => delivery.unsubscribe(params, caller).await,
            None => Err(fault::not_found("subscription")),
        }
    }
}

impl ExtensionProvider for Events {
    fn identifier(&self) -> &'static str {
        "io.modelcontextprotocol/events"
    }

    fn methods(&self) -> &'static [&'static str] {
        &[
            "events/list",
            "events/poll",
            "events/stream",
            "events/subscribe",
            "events/unsubscribe",
        ]
    }

    fn named(&self, method: &'static str) -> bool {
        method != "events/list"
    }

    fn handle(
        &self,
        method: &'static str,
        params: Option<Value>,
        context: CallContext,
    ) -> Answer<'_, JsonObject> {
        Box::pin(author::answered(async move {
            match method {
                "events/list" => self.list(params),
                "events/poll" => self.poll(params, context).await,
                "events/stream" => self.stream(params, context).await,
                "events/subscribe" => self.subscribe(params, context).await,
                _ => self.unsubscribe(params, context.caller).await,
            }
        }))
    }
}
