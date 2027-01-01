//! The list of every type of event.

use std::collections::BTreeMap;

use jiff::Timestamp;
use mcpref_core::Caller;
use rmcp::ErrorData;
use rmcp::handler::server::common::{schema_for_input, schema_for_output};
use rmcp::model::JsonObject;
use serde_json::{Value, json};

use crate::feed::{FeedReader, Reader};
use crate::{Event, Events, Feed};

/// Why the events cannot be offered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RegistryError {
    /// Two types have the same name.
    #[error("two events are named '{name}'; rename one")]
    NameTwice {
        /// The name.
        name: &'static str,
    },
    /// The arguments cannot be used.
    #[error("the arguments of the event '{name}' cannot be used: {reason}")]
    Arguments {
        /// The event.
        name: &'static str,
        /// What is wrong.
        reason: String,
    },
}

type Open = dyn Fn(Option<JsonObject>, Caller) -> Result<Box<dyn Reader>, ErrorData> + Send + Sync;

/// One type of event, with its types hidden.
pub struct Entry {
    /// As clients see it.
    pub shown: Value,
    pub open: Box<Open>,
}

/// Collects the types of events.
#[derive(Default)]
pub struct Registry {
    entries: BTreeMap<&'static str, Entry>,
    error: Option<RegistryError>,
}

impl Registry {
    /// A registry with no events.
    pub fn new() -> Self {
        Self::default()
    }

    /// Offers what is published to this feed.
    pub fn add<E: Event>(&mut self, feed: &Feed<E>) -> &mut Self {
        let name = E::NAME;
        match entry(feed.clone()) {
            Ok(entry) => {
                if self.entries.insert(name, entry).is_some() {
                    self.error.get_or_insert(RegistryError::NameTwice { name });
                }
            },
            Err(reason) => {
                self.error
                    .get_or_insert(RegistryError::Arguments { name, reason });
            },
        }
        self
    }

    /// Makes the events ready for clients. At most `streams` of them may stay open at once. `now` tells the time.
    pub fn offer(self, streams: usize, now: fn() -> Timestamp) -> Result<Events, RegistryError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(Events::new(self.entries, streams, now)),
        }
    }
}

fn entry<E: Event>(feed: Feed<E>) -> Result<Entry, String> {
    let arguments = schema_for_input::<E::Arguments>()?;
    check_arguments(&Value::Object(JsonObject::clone(&arguments)))?;
    let mut shown = json!({
        "name": E::NAME,
        "description": E::DESCRIPTION,
        "delivery": ["push", "poll"],
        "inputSchema": *arguments,
        "payloadSchema": *schema_for_output::<E::Payload>(),
    });
    if let Some(title) = E::TITLE {
        shown["title"] = title.into();
    }
    let open = move |arguments: Option<JsonObject>, caller| {
        let arguments = Value::Object(arguments.unwrap_or_default());
        let arguments = serde_path_to_error::deserialize(arguments).map_err(|error| {
            let text = format!("invalid arguments at '{}': {}", error.path(), error.inner());
            ErrorData::invalid_params(text, None)
        })?;
        let reader: Box<dyn Reader> = Box::new(FeedReader::new(feed.clone(), caller, arguments));
        Ok(reader)
    };
    Ok(Entry {
        shown,
        open: Box::new(open),
    })
}

/// Refuses a struct that ignores a name that it does not know. Also refuses `x-mcp-header`: this server does
/// not compare the headers that it stands for.
fn check_arguments(schema: &Value) -> Result<(), String> {
    if schema.get("x-mcp-header").is_some() {
        return Err("`x-mcp-header` works only for tools; remove it".to_owned());
    }
    // An optional struct can have the type `["object", "null"]`.
    let kind = &schema["type"];
    let kinds = kind
        .as_array()
        .map_or_else(|| std::slice::from_ref(kind), Vec::as_slice);
    if kinds.iter().any(|kind| kind == "object") && schema.get("additionalProperties").is_none() {
        return Err(
            "every struct in them needs `#[serde(deny_unknown_fields)]`, so that a mistake in a filter is refused"
                .to_owned(),
        );
    }
    let inside = match schema {
        Value::Object(fields) => fields.values().collect(),
        Value::Array(items) => items.iter().collect(),
        _ => Vec::new(),
    };
    inside.into_iter().try_for_each(check_arguments)
}
