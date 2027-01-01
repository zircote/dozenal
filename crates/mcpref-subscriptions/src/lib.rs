//! Tells clients what changed, over `subscriptions/listen`.
//!
//! A change that a client has not been told about yet is noted once, however often it happens. So a slow
//! client cannot make the server collect more and more.

use std::collections::BTreeSet;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use mcpref_core::{Change, Changes, Listener, SubscriptionProvider};
use rmcp::model::{CancelledNotificationParam, NotificationMetaObject, SubscriptionFilter};
use rmcp::service::{SubscriptionContext, SubscriptionSendError, SubscriptionSink};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

/// How long an ear waits for its subscription, which never comes if the client left just then.
const LONGEST_START: Duration = Duration::from_secs(60);

/// The subscriptions.
#[derive(Default)]
pub struct Subscriptions {
    /// Ears that listen already, for subscriptions that the client does not know to be open yet.
    prepared: Mutex<Vec<(Instant, Arc<Ear>)>>,
}

/// Collects what one client has not been told yet.
struct Ear {
    accepted: SubscriptionFilter,
    news: Mutex<BTreeSet<Change>>,
    wake: Notify,
}

impl Ear {
    fn new(accepted: &SubscriptionFilter, sources: &[Changes]) -> Arc<Self> {
        let ear = Arc::new(Self {
            accepted: accepted.clone(),
            news: Mutex::default(),
            wake: Notify::new(),
        });
        for source in sources {
            let weak = Arc::downgrade(&ear);
            let weak: Weak<dyn Listener> = weak;
            source.listen(weak);
        }
        ear
    }

    fn wants(&self, change: &Change) -> bool {
        let accepted = &self.accepted;
        match change {
            Change::Tools => accepted.tools_list_changed == Some(true),
            Change::Prompts => accepted.prompts_list_changed == Some(true),
            Change::Resources => accepted.resources_list_changed == Some(true),
            Change::Resource { uri } => {
                let uris = accepted.resource_subscriptions.as_ref();
                uris.is_some_and(|uris| uris.contains(uri))
            },
            _ => false,
        }
    }

    /// Notes everything that the client asked to hear about.
    fn assume_all(&self) {
        let uris = self.accepted.resource_subscriptions.iter().flatten();
        let resources = uris.map(|uri| Change::Resource { uri: uri.clone() });
        for change in [Change::Tools, Change::Prompts, Change::Resources]
            .into_iter()
            .chain(resources)
        {
            self.changed(&change);
        }
    }

    fn news(&self) -> MutexGuard<'_, BTreeSet<Change>> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends the news as it comes, until the client is gone.
    async fn tell(&self, sink: &SubscriptionSink) -> Result<(), SubscriptionSendError> {
        loop {
            self.wake.notified().await;
            let news = std::mem::take(&mut *self.news());
            for change in news {
                send(sink, change).await?;
            }
        }
    }
}

impl Listener for Ear {
    fn changed(&self, change: &Change) {
        if self.wants(change) {
            self.news().insert(change.clone());
            self.wake.notify_one();
        }
    }
}

async fn send(sink: &SubscriptionSink, change: Change) -> Result<(), SubscriptionSendError> {
    match change {
        Change::Tools => sink.notify_tool_list_changed().await,
        Change::Prompts => sink.notify_prompt_list_changed().await,
        Change::Resources => sink.notify_resource_list_changed().await,
        Change::Resource { uri } => sink.notify_resource_updated(uri).await,
        _ => Ok(()),
    }
}

/// Says that the server ends the subscription. The specification asks for this and for the result, which `rmcp`
/// sends next.
async fn say_goodbye(subscription: &SubscriptionContext) {
    let id = subscription.request_context().id.clone();
    let mut meta = NotificationMetaObject::new();
    meta.set_subscription_id(id.clone());
    let mut end = CancelledNotificationParam::new(Some(id), None);
    end.meta = Some(meta);
    // A client that is gone needs no goodbye.
    let sent = subscription.request_context().peer.notify_cancelled(end);
    let _ = sent.await;
}

impl Subscriptions {
    fn prepared(&self) -> MutexGuard<'_, Vec<(Instant, Arc<Ear>)>> {
        self.prepared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The ear that has listened longest for such a subscription.
    ///
    /// `rmcp` does not say which one was prepared for this request, so it may belong to another client. What it
    /// has heard therefore goes to the others like it too: a client may be told twice, but never too little.
    fn take(&self, accepted: &SubscriptionFilter) -> Option<Arc<Ear>> {
        let mut prepared = self.prepared();
        let at = prepared
            .iter()
            .position(|(_, ear)| ear.accepted == *accepted)?;
        let taken = prepared.remove(at).1;
        let others = prepared.iter().map(|(_, ear)| ear);
        let others: Vec<_> = others
            .filter(|ear| ear.accepted == *accepted)
            .cloned()
            .collect();
        drop(prepared);
        let news = taken.news().clone();
        for ear in others {
            for change in &news {
                ear.changed(change);
            }
        }
        Some(taken)
    }
}

impl SubscriptionProvider for Subscriptions {
    fn prepare(&self, accepted: &SubscriptionFilter, sources: &[Changes]) {
        let ear = Ear::new(accepted, sources);
        let mut prepared = self.prepared();
        prepared.retain(|(since, _)| since.elapsed() < LONGEST_START);
        prepared.push((Instant::now(), ear));
    }

    fn listen<'a>(
        &'a self,
        sources: &'a [Changes],
        subscription: SubscriptionContext,
        closing: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let accepted = subscription.accepted();
            let ear = self.take(accepted).unwrap_or_else(|| {
                // It took too long to start, so nobody knows what this client has missed.
                let ear = Ear::new(accepted, sources);
                ear.assume_all();
                ear
            });
            tokio::select! {
                // First, because the end of the server also cancels its requests.
                biased;
                () = closing.cancelled() => say_goodbye(&subscription).await,
                () = subscription.cancelled() => {},
                _ = ear.tell(subscription.sink()) => {},
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> SubscriptionFilter {
        let mut filter = SubscriptionFilter::default();
        filter.tools_list_changed = Some(true);
        filter
    }

    /// Two clients want the same, and the second one starts to listen first.
    #[test]
    fn a_client_that_is_overtaken_still_hears_what_it_missed() {
        let subscriptions = Subscriptions::default();
        let source = Changes::default();
        subscriptions.prepare(&tools(), std::slice::from_ref(&source));
        source.report(&Change::Tools);
        subscriptions.prepare(&tools(), std::slice::from_ref(&source));
        let second = subscriptions.take(&tools()).unwrap();
        let first = subscriptions.take(&tools()).unwrap();
        assert!(second.news().contains(&Change::Tools));
        assert!(first.news().contains(&Change::Tools));
        assert!(subscriptions.take(&tools()).is_none());
    }

    #[test]
    fn a_late_start_assumes_that_everything_changed() {
        let ear = Ear::new(&tools(), &[]);
        ear.assume_all();
        assert_eq!(ear.news().iter().collect::<Vec<_>>(), [&Change::Tools]);
    }
}
