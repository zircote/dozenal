//! One subscription, and the task that delivers its events.
//!
//! Each event is sent and repeated by itself, so one that the address refuses does not hold up the others. The
//! cursor in a message is always one that the client can keep: everything before it has arrived, or was given
//! up.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use jiff::Timestamp;
use mcpref_core::log::{Event, Outcome};
use mcpref_events::{Access, Reader, fault};
use mcpref_https::Fault;
use rmcp::ErrorData;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::address::Address;
use crate::message::Message;
use crate::post::{Office, Places, reason};
use crate::secret::{Secret, Secrets};
use crate::store::Store;

/// How many events of one subscription are on their way at once, or wait to be sent again.
const WINDOW: usize = 8;

/// How long to wait before each attempt. The waits add up to 455 seconds, so all the attempts take at least about
/// 8 minutes, and longer when the receiver answers slowly.
const WAITS: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(300),
];

/// How long the author's check of the access may take. It holds a place that other callers wait for.
const CHECK: Duration = Duration::from_secs(5);

/// How long the last secret still counts after the client has changed it. It is longer than all attempts.
const GRACE: Duration = Duration::from_secs(600);

/// How the deliveries went.
#[derive(Default)]
struct Status {
    last: Option<Timestamp>,
    error: Option<&'static str>,
    failed_since: Option<Timestamp>,
}

struct State {
    secrets: Secrets,
    /// Everything before this position has arrived, or was given up.
    settled: u64,
    status: Status,
}

/// A subscription.
pub struct Line {
    pub id: String,
    pub owner: String,
    pub address: Address,
    pub reader: Arc<dyn Reader>,
    /// How much one caller may have on its way at once.
    pub places: Arc<Semaphore>,
    /// Cancelled when the client ends it.
    pub ended: CancellationToken,
    until: watch::Sender<Instant>,
    state: Mutex<State>,
}

/// What became of a message.
enum Fate {
    /// It has arrived, or was given up.
    Settled,
    /// The caller may not hear of the event any more.
    Refused,
}

impl Line {
    pub fn new(
        (id, owner, address): (String, String, Address),
        reader: Arc<dyn Reader>,
        places: Arc<Semaphore>,
        secret: Secret,
        (from, until): (u64, Instant),
    ) -> Self {
        Self {
            id,
            owner,
            address,
            reader,
            places,
            ended: CancellationToken::new(),
            until: watch::Sender::new(until),
            state: Mutex::new(State {
                secrets: Secrets::new(secret),
                settled: from,
                status: Status::default(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_over(&self) -> bool {
        *self.until.borrow() <= Instant::now()
    }

    /// Keeps the subscription alive until then, and takes the client's new secret.
    pub fn renew(&self, secret: Secret, until: Instant) {
        let now = Instant::now();
        let grace = now.checked_add(GRACE).unwrap_or(now);
        self.state().secrets.replace(secret, grace);
        self.until.send_replace(until);
    }

    /// The position that the client can keep, as a cursor.
    pub fn cursor(&self) -> String {
        let settled = self.state().settled;
        self.reader.cursor(settled)
    }

    /// How the deliveries went, as the client sees it.
    pub fn status(&self) -> Value {
        let state = self.state();
        let status = &state.status;
        let text = |at: Timestamp| at.to_string();
        let mut shown = json!({
            "active": true,
            "lastDeliveryAt": status.last.map(text),
            "lastError": status.error,
        });
        if let Some(since) = status.failed_since {
            shown["failedSince"] = text(since).into();
        }
        drop(state);
        shown
    }

    fn record(&self, now: Timestamp, error: Option<&'static str>) {
        let status = &mut self.state().status;
        status.error = error;
        if error.is_some() {
            status.failed_since.get_or_insert(now);
        } else {
            status.last = Some(now);
            status.failed_since = None;
        }
    }

    /// Sends a message once. Says whether it is settled, so that it must not be sent again.
    async fn attempt(&self, office: &Office, message: &Message, places: Places) -> bool {
        let at = (office.now)().as_second();
        let signature = self.state().secrets.sign(&message.id, at, &message.body);
        let Some(signature) = signature else {
            return true;
        };
        let signed = (at, signature);
        let sent = office
            .send(&self.address, &self.id, message, signed, places)
            .await;
        let (error, settled) = match sent {
            Ok(reply) => match reply.status {
                200..=299 => (None, true),
                // The receiver does not want this one, or cannot take it.
                410 | 413 => (Some("http_4xx"), true),
                500..=599 => (Some("http_5xx"), false),
                // Also for a redirect, which the specification has no word for. The address is wrong then, too.
                _ => (Some("http_4xx"), false),
            },
            Err(fault) => (Some(reason(fault)), false),
        };
        self.record((office.now)(), error);
        settled
    }

    /// Sends a message until it is settled or has had its attempts.
    async fn send(self: Arc<Self>, office: Arc<Office>, message: Message) -> Fate {
        for wait in WAITS {
            tokio::time::sleep(wait).await;
            let places = office.places(&self.places).await;
            // Last, because the waiting may have taken long.
            match tokio::time::timeout(CHECK, self.reader.access()).await {
                Ok(Access::Allowed) => {},
                Ok(Access::Refused) => return Fate::Refused,
                // Nobody knows whether the caller may, so nothing is sent, and the next attempt asks again.
                Err(_) => {
                    self.record((office.now)(), Some(reason(Fault::TimedOut)));
                    continue;
                },
            }
            if self.attempt(&office, &message, places).await {
                return Fate::Settled;
            }
        }
        Event::new("webhook_given_up")
            .subject(self.reader.name())
            .warn();
        Fate::Settled
    }
}

/// Why the server ends a subscription.
#[derive(Clone, Copy)]
enum Why {
    /// The caller may not hear of the event any more.
    Refused,
    /// The author's code panicked, so nobody knows whether the caller may.
    Panicked,
}

impl Why {
    const fn outcome(self) -> Outcome {
        match self {
            Self::Refused => Outcome::Refused,
            Self::Panicked => Outcome::Panicked,
        }
    }
}

/// What is on its way.
struct Flight {
    /// Where to read next.
    next: u64,
    /// The positions of the messages that are not settled.
    open: BTreeSet<u64>,
    sends: JoinSet<(u64, Fate)>,
}

/// Delivers the events of one subscription until it ends.
pub struct Courier {
    pub line: Arc<Line>,
    pub office: Arc<Office>,
    pub store: Arc<Store>,
}

/// Takes the subscription out of the store however the task ends, also if the author's code panics.
impl Drop for Courier {
    fn drop(&mut self) {
        self.store.remove(&self.line);
    }
}

impl Courier {
    pub async fn run(self, closing: CancellationToken) {
        let name = self.line.reader.name();
        Event::new("webhook_started").subject(name).info();
        let ended = |outcome| {
            Event::new("webhook_ended")
                .subject(name)
                .outcome(outcome)
                .info();
        };
        tokio::select! {
            // In this order, so that nothing more is sent once there is a reason to end.
            biased;
            () = closing.cancelled() => ended(Outcome::Aborted),
            () = self.line.ended.cancelled() => ended(Outcome::Ok),
            () = self.over() => ended(Outcome::TimedOut),
            why = self.deliver() => {
                ended(why.outcome());
                self.terminate(why).await;
            },
        }
    }

    /// Waits until the subscription is over and out of the store. The client can renew it until then.
    async fn over(&self) {
        let mut until = self.line.until.subscribe();
        loop {
            let due = *until.borrow_and_update();
            tokio::select! {
                () = tokio::time::sleep_until(due) => {
                    if self.store.expire(&self.line) {
                        return;
                    }
                },
                _ = until.changed() => {},
            }
        }
    }

    /// Sends events until the caller may not hear of them any more, or nobody knows whether it may.
    async fn deliver(&self) -> Why {
        let mut news = self.line.reader.news();
        let next = self.line.state().settled;
        let mut flight = Flight {
            next,
            open: BTreeSet::new(),
            sends: JoinSet::new(),
        };
        loop {
            news.borrow_and_update();
            if self.fill(&mut flight).is_none() {
                return Why::Panicked;
            }
            let settled = flight.open.first().copied().unwrap_or(flight.next);
            self.line.state().settled = settled;
            tokio::select! {
                Some(done) = flight.sends.join_next() => match done {
                    Ok((at, Fate::Settled)) => {
                        flight.open.remove(&at);
                    },
                    Ok((_, Fate::Refused)) => return Why::Refused,
                    Err(_) => return Why::Panicked,
                },
                _ = news.changed(), if flight.open.len() < WINDOW => {},
            }
        }
    }

    /// Starts to send what is new, as far as there is room. `None` if the author's code panicked, because then
    /// nobody knows what the caller may have.
    fn fill(&self, flight: &mut Flight) -> Option<()> {
        let reader = &self.line.reader;
        let names = &self.office.names;
        loop {
            let room = WINDOW.saturating_sub(flight.open.len());
            if room == 0 {
                return Some(());
            }
            let read = AssertUnwindSafe(|| reader.read(flight.next, room));
            let batch = catch_unwind(read).ok()?;
            if batch.start.truncated {
                let after = batch.start.at;
                self.launch(flight, after, |cursor| Message::gap(names, &cursor));
                continue;
            }
            for (event, after) in batch.events {
                self.launch(flight, after, |cursor| Message::event(names, event, cursor));
            }
            flight.next = batch.next;
            if !batch.more {
                return Some(());
            }
        }
    }

    /// Starts to send the message between the next position and `after`.
    fn launch(&self, flight: &mut Flight, after: u64, message: impl FnOnce(String) -> Message) {
        // What came before may still fail, and the client must be able to ask for it again.
        let safe = flight.open.first().copied().unwrap_or(after);
        let message = message(self.line.reader.cursor(safe));
        let at = std::mem::replace(&mut flight.next, after);
        flight.open.insert(at);
        let send = Arc::clone(&self.line).send(Arc::clone(&self.office), message);
        flight.sends.spawn(async move { (at, send.await) });
    }

    /// Tells the client why nothing more comes. By then the subscription is gone.
    async fn terminate(&self, why: Why) {
        self.store.remove(&self.line);
        let error = match why {
            Why::Refused => fault::forbidden("access revoked"),
            Why::Panicked => ErrorData::internal_error("the event failed", None),
        };
        let message = Message::terminated(&self.office.names, &error);
        let office = &self.office;
        self.line
            .attempt(office, &message, office.places(&self.line.places).await)
            .await;
    }
}
