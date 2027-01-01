//! What an author says about a type of event.

use mcpref_core::Caller;
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Whether a caller may hear of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// The caller may.
    Allowed,
    /// The caller may not, or you cannot find out.
    Refused,
}

/// A type of event.
pub trait Event: Send + Sync + 'static {
    /// The name, such as `incident.created`. If the arguments or the payload change so that an old client
    /// fails, use a new name.
    const NAME: &'static str;

    /// A name for people.
    const TITLE: Option<&'static str> = None;

    /// What the event is, and when it happens.
    const DESCRIPTION: &'static str;

    /// What a client can choose, such as a filter. A struct with `#[serde(deny_unknown_fields)]`, so that a
    /// mistake in a filter does not give the client more than it asked for. In an enum with a tag, write a
    /// variant without fields as `All {}`, not `All`, which ignores other names without a sign in the schema.
    type Arguments: DeserializeOwned + JsonSchema + Send + Sync + 'static;

    /// What the client gets. Keep it small: enough to know what happened, and not all of the content.
    type Payload: Serialize + JsonSchema + Send + Sync + 'static;

    /// Whether this caller may hear of the event with these arguments. The server asks at the start, before it
    /// sends anything, and at least once a minute while a stream is open. Without authorization, the name of
    /// the caller is only what the client says.
    fn access(
        &self,
        caller: &Caller,
        arguments: &Self::Arguments,
    ) -> impl Future<Output = Access> + Send;

    /// Whether these arguments ask for this one.
    fn matches(&self, arguments: &Self::Arguments, payload: &Self::Payload) -> bool;
}

/// Stops the build for a name or a description that a client could not use.
pub const fn check(name: &str, description: &str) {
    let name = name.as_bytes();
    assert!(
        !name.is_empty() && name.len() <= 128,
        "an event's name needs 1 to 128 characters"
    );
    let mut at = 0;
    while at < name.len() {
        let ok = name[at].is_ascii_alphanumeric() || matches!(name[at], b'_' | b'-' | b'.' | b'/');
        assert!(
            ok,
            "an event's name may hold only letters, digits, '_', '-', '.', and '/'"
        );
        at += 1;
    }
    assert!(
        !description.trim_ascii().is_empty(),
        "an event needs a description"
    );
}
