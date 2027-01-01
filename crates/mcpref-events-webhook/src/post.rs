//! Brings a message to its address.

use std::sync::Arc;

use http::{Request, Uri};
use jiff::Timestamp;
use mcpref_https::{Fault, Outside, Reply};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::address::Address;
use crate::message::Message;
use crate::secret::Names;

/// How many requests may be on their way at once. Each has a thread.
pub const MOST_AT_ONCE: usize = 64;

/// Sends requests to addresses that a stranger chose. Both functions block, and end by themselves in a few
/// seconds.
pub trait Post: Send + Sync + 'static {
    /// Whether the server may go to the address now.
    fn check(&self, address: &Uri) -> Result<(), Fault>;

    /// Sends a request. It has to make the same check again, and to connect to the place that it checked.
    fn send(&self, request: Request<Vec<u8>>) -> Result<Reply, Fault>;
}

impl Post for Outside {
    fn check(&self, address: &Uri) -> Result<(), Fault> {
        Self::check(self, address)
    }

    fn send(&self, request: Request<Vec<u8>>) -> Result<Reply, Fault> {
        Self::send(self, request)
    }
}

/// The word of the specification for a fault. The client hears nothing else.
pub const fn reason(fault: Fault) -> &'static str {
    match fault {
        Fault::Unreachable => "connection_refused",
        Fault::TimedOut => "timeout",
        Fault::Tls => "tls_error",
    }
}

/// What one request holds while it is on its way: a place of its caller, and one that all callers share.
pub struct Places {
    _own: Option<OwnedSemaphorePermit>,
    _shared: Option<OwnedSemaphorePermit>,
}

impl Places {
    pub const fn new(
        own: Option<OwnedSemaphorePermit>,
        shared: Option<OwnedSemaphorePermit>,
    ) -> Self {
        Self {
            _own: own,
            _shared: shared,
        }
    }
}

/// What every subscription needs to send something.
pub struct Office {
    post: Arc<dyn Post>,
    pub names: Names,
    pub now: fn() -> Timestamp,
    places: Arc<Semaphore>,
}

impl Office {
    pub fn new(post: Arc<dyn Post>, names: Names, now: fn() -> Timestamp) -> Self {
        let places = Arc::new(Semaphore::new(MOST_AT_ONCE));
        Self {
            post,
            names,
            now,
            places,
        }
    }

    /// Waits until one more request of this caller may be on its way. First for a place of its own, so that a
    /// caller with a slow address does not take the places of the others.
    pub async fn places(&self, own: &Arc<Semaphore>) -> Places {
        let own = Arc::clone(own).acquire_owned().await.ok();
        Places::new(own, self.shared().await)
    }

    /// Waits for one of the places that all callers share. The caller needs one of its own first.
    pub async fn shared(&self) -> Option<OwnedSemaphorePermit> {
        Arc::clone(&self.places).acquire_owned().await.ok()
    }

    /// Checks where an address leads. It keeps `places` as `send` does.
    pub async fn check(&self, address: &Address, places: Places) -> Result<(), Fault> {
        let (post, uri) = (Arc::clone(&self.post), address.uri.clone());
        let work = tokio::task::spawn_blocking(move || {
            let _places = places;
            post.check(&uri)
        });
        work.await.unwrap_or(Err(Fault::Unreachable))
    }

    /// Sends a message that is signed for this second. It keeps `places` until the request has ended, also if
    /// nobody waits for the answer any more.
    pub async fn send(
        &self,
        to: &Address,
        subscription: &str,
        message: &Message,
        signed: (i64, String),
        places: Places,
    ) -> Result<Reply, Fault> {
        let (at, signature) = signed;
        let request = Request::post(&to.uri)
            .header("content-type", "application/json")
            .header("webhook-id", &message.id)
            .header("webhook-timestamp", at)
            .header("webhook-signature", signature)
            .header("x-mcp-subscription-id", subscription)
            .body(message.body.clone())
            .map_err(|_| Fault::Unreachable)?;
        let post = Arc::clone(&self.post);
        let work = tokio::task::spawn_blocking(move || {
            let _places = places;
            post.send(request)
        });
        work.await.unwrap_or(Err(Fault::Unreachable))
    }
}
