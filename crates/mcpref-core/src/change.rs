//! How a provider says that something changed while the server runs.

use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use rmcp::model::SubscriptionFilter;
use rmcp::service::SubscriptionContext;
use tokio_util::sync::CancellationToken;

/// Something that a client may have an old copy of.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Change {
    /// The list of tools.
    Tools,
    /// The list of prompts.
    Prompts,
    /// The list of resources, or of templates.
    Resources,
    /// What is in one resource.
    Resource {
        /// Its URI.
        uri: String,
    },
}

/// Hears of each change.
pub trait Listener: Send + Sync {
    /// Takes note of a change. It must not block, because the provider waits for it.
    fn changed(&self, change: &Change);
}

/// Where a provider reports changes. Every copy reaches the same listeners.
///
/// A provider keeps one, returns a copy from its function `changes`, and calls [`Self::report`]
/// after each change. Without a subscription, a report costs next to nothing.
#[derive(Clone, Default)]
pub struct Changes(Arc<Mutex<Vec<Weak<dyn Listener>>>>);

impl Changes {
    /// Tells every listener. Call it after the change, so that a client that reads again gets the new
    /// state.
    pub fn report(&self, change: &Change) {
        let mut listeners = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|one| one.strong_count() > 0);
        let live: Vec<_> = listeners.iter().filter_map(Weak::upgrade).collect();
        drop(listeners);
        for listener in live {
            listener.changed(change);
        }
    }

    /// Adds a listener, which hears of changes until it is dropped.
    pub fn listen(&self, listener: Weak<dyn Listener>) {
        let mut listeners = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|one| one.strong_count() > 0);
        listeners.push(listener);
    }
}

/// Passes changes on to clients: `subscriptions/listen`.
pub trait SubscriptionProvider: Send + Sync {
    /// Starts to take note of changes. The server calls this before it tells the client that the
    /// subscription is open, so that no change is lost in between.
    fn prepare(&self, accepted: &SubscriptionFilter, sources: &[Changes]);

    /// Sends the changes until the client leaves or `closing` is cancelled.
    fn listen<'a>(
        &'a self,
        sources: &'a [Changes],
        subscription: SubscriptionContext,
        closing: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}
