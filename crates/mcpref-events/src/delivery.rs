//! Another way to deliver events, which goes on after the request that asked for it.

use mcpref_core::{Answer, CallContext, Caller};
use rmcp::model::JsonObject;
use serde_json::Value;

use crate::{Place, Reader};

/// A caller with a token that wants to subscribe. The event exists, its arguments are right, and the caller may
/// hear of it now.
pub struct Subscribing {
    /// What the client sent.
    pub params: Option<Value>,
    /// Gives the events. Ask it for the access again before each delivery.
    pub reader: Box<dyn Reader>,
    /// Where a new subscription starts.
    pub place: Place,
    /// The request.
    pub call: CallContext,
}

/// Delivers events to a place that the client names, for `events/subscribe`. It keeps the subscriptions, so a
/// project can write its own if they have to outlast a restart.
///
/// Only callers with a token get here.
pub trait Delivery: Send + Sync {
    /// Its name in the list of events.
    fn mode(&self) -> &'static str;

    /// Starts a subscription, or keeps it alive.
    fn subscribe(&self, subscribing: Subscribing) -> Answer<'_, JsonObject>;

    /// Ends a subscription of this caller. Nobody else can.
    fn unsubscribe(&self, params: Option<Value>, caller: Caller) -> Answer<'_, JsonObject>;
}
