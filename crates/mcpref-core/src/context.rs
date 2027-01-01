//! What a provider knows about the request it answers.

use std::pin::Pin;
use std::sync::Arc;

use rmcp::model::{
    ClientCapabilities, CustomNotification, Extensions, JsonObject, ProgressNotificationParam,
    ProgressToken, RequestId, ServerNotification,
};
use rmcp::service::{Peer, RequestContext, RoleServer};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{Background, UserInput};

/// Who made a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    name: String,
    verified: bool,
}

impl Caller {
    /// A caller whose token was checked. A transport keeps this beside the request, and [`crate::Server::with_callers`] says
    /// where.
    pub fn verified(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            verified: true,
        }
    }

    /// A caller that only says who it is.
    pub fn claimed(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            verified: false,
        }
    }

    /// The name. Trust it only when [`Self::is_verified`] is true.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether a token proved the name.
    pub const fn is_verified(&self) -> bool {
        self.verified
    }
}

/// Reports how far a call has come, when the client asked for that.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    to: Option<Arc<dyn Reports>>,
}

/// Where the reports of one call go.
trait Reports: std::fmt::Debug + Send + Sync {
    /// Sends a report, if it says more than the last one.
    fn send(&self, done: f64, total: Option<f64>) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// Sends the reports to the client.
#[derive(Debug)]
struct ToClient {
    peer: Peer<RoleServer>,
    token: ProgressToken,
    cancelled: CancellationToken,
    /// The highest value so far. The end of the call sets it to infinity, and nothing is higher.
    last: tokio::sync::Mutex<f64>,
}

impl Progress {
    /// Sends one report. `done` has to grow with each one: a report that does not is dropped, and so is one
    /// that comes after the answer. A report that cannot be sent is dropped too, because it must not stop the
    /// work.
    pub async fn report(&self, done: f64, total: Option<f64>) {
        if let Some(to) = self.to.as_ref().filter(|_| done.is_finite()) {
            to.send(done, total).await;
        }
    }

    /// The call has its answer.
    pub(crate) async fn end(&self) {
        if let Some(to) = &self.to {
            to.send(f64::INFINITY, None).await;
        }
    }
}

impl Reports for ToClient {
    fn send(&self, done: f64, total: Option<f64>) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            // Held while it sends, so that two reports keep their order and none comes after the answer.
            let mut last = self.last.lock().await;
            let is_news = done > *last;
            *last = last.max(done);
            if is_news && done.is_finite() && !self.cancelled.is_cancelled() {
                let mut report = ProgressNotificationParam::new(self.token.clone(), done);
                report.total = total;
                let _ = self.peer.notify_progress(report).await;
            }
            drop(last);
        })
    }
}

/// The key in `_meta` that names the request that a notification belongs to.
const SUBSCRIPTION_ID: &str = "io.modelcontextprotocol/subscriptionId";

/// Sends the notifications of an extension while it answers a request, such as the news of a subscription.
/// Over HTTP, the first one turns the answer into a stream.
#[derive(Debug, Clone, Default)]
pub struct Notices {
    to: Option<(Peer<RoleServer>, RequestId)>,
    /// Is cancelled when the client gives up, and when the request has its answer.
    over: CancellationToken,
}

impl Notices {
    /// The `_meta` of each notification, and of the result, which names the request.
    pub fn meta(&self) -> JsonObject {
        let id = self.to.as_ref().map(|(_, id)| id);
        JsonObject::from_iter(id.map(|id| (SUBSCRIPTION_ID.to_owned(), json!(id))))
    }

    /// Nothing more may be sent for the request.
    pub(crate) fn end(&self) {
        self.over.cancel();
    }

    /// Sends one notification. It waits for a slow client, and is false when nothing more can be sent: the client
    /// is gone or gave up, or the request has its answer.
    pub async fn send(&self, method: &'static str, mut params: JsonObject) -> bool {
        let Some((peer, _)) = &self.to else {
            return false;
        };
        params.insert("_meta".to_owned(), Value::Object(self.meta()));
        let notice = CustomNotification::new(method, Some(Value::Object(params)));
        let notice = ServerNotification::CustomNotification(notice);
        tokio::select! {
            biased;
            () = self.over.cancelled() => false,
            sent = peer.send_notification(notice) => sent.is_ok(),
        }
    }
}

/// The header `Mcp-Name` of a request, which repeats a name in it for whoever passes the request on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameHeader {
    /// It was not sent.
    Missing,
    /// It was sent twice, or is not text.
    Unreadable,
    /// The name.
    Is(String),
}

/// What a provider knows about the request it answers. It never holds the caller's token.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CallContext {
    /// This server's own number for the request. The client chooses the request's ID, so that ID is
    /// never logged.
    pub number: u64,
    /// Who made the request.
    pub caller: Caller,
    /// Is cancelled when the client gives up.
    pub cancelled: CancellationToken,
    /// Reports progress.
    pub progress: Progress,
    /// What the client says it can do.
    pub capabilities: ClientCapabilities,
    /// Asks the user.
    pub input: UserInput,
    /// Runs work that goes on after the call.
    pub background: Background,
    /// Sends the notifications of an extension.
    pub notices: Notices,
    /// Is cancelled when the server stops. An answer that has no end of its own then ends.
    pub closing: CancellationToken,
}

impl CallContext {
    /// A context for a test, with no client behind it.
    pub fn detached(number: u64, caller: Caller) -> Self {
        Self {
            number,
            caller,
            cancelled: CancellationToken::new(),
            progress: Progress::default(),
            capabilities: ClientCapabilities::default(),
            input: UserInput::default(),
            background: Background::default(),
            notices: Notices::default(),
            closing: CancellationToken::new(),
        }
    }

    pub(crate) fn new(
        number: u64,
        request: RequestContext<RoleServer>,
        verified: fn(&Extensions) -> Option<Caller>,
        closing: CancellationToken,
    ) -> Self {
        let caller = verified(&request.extensions).unwrap_or_else(|| {
            Caller::claimed(
                request
                    .client_info()
                    .map_or_else(String::new, |client| client.name),
            )
        });
        let reports = request.meta.get_progress_token().map(|token| {
            let reports: Arc<dyn Reports> = Arc::new(ToClient {
                peer: request.peer.clone(),
                token,
                cancelled: request.ct.clone(),
                last: tokio::sync::Mutex::new(f64::NEG_INFINITY),
            });
            reports
        });
        Self {
            number,
            caller,
            capabilities: request.client_capabilities().unwrap_or_default(),
            notices: Notices {
                to: Some((request.peer, request.id)),
                over: request.ct.child_token(),
            },
            cancelled: request.ct,
            input: UserInput::default(),
            background: Background::default(),
            closing,
            progress: Progress { to: reports },
        }
    }
}
