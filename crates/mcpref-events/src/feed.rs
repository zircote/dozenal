//! Keeps what happened, for the clients that have not heard of it yet.

use std::collections::VecDeque;
use std::hash::{BuildHasher, RandomState};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::{SignedDuration, Timestamp};
use mcpref_core::Caller;
use rmcp::model::JsonObject;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::event::check;
use crate::{Access, Event};

/// The largest payload, in bytes of JSON.
const LARGEST: usize = 64 * 1024;

/// About how many bytes of payloads go into one answer.
const FULL: usize = 1024 * 1024;

/// Why something was not published.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PublishError {
    /// The payload is not a JSON object.
    #[error("the payload of '{name}' is not a JSON object; use a struct with named fields")]
    NotAnObject {
        /// The type of event.
        name: &'static str,
    },
    /// The payload is too large.
    #[error(
        "the payload of '{name}' has {size} bytes, and may have {limit}; send an ID, and let a tool give the rest"
    )]
    TooLarge {
        /// The type of event.
        name: &'static str,
        /// How large it is.
        size: usize,
        /// How large it may be.
        limit: usize,
    },
}

/// Something that happened.
struct Occurrence<P> {
    id: String,
    at: Timestamp,
    payload: P,
    data: JsonObject,
    size: usize,
}

/// The latest occurrences. The first one has the position `first`, and each next one the next number.
struct Kept<P> {
    first: u64,
    all: VecDeque<Arc<Occurrence<P>>>,
}

impl<P> Kept<P> {
    fn end(&self) -> u64 {
        self.first.saturating_add(count(self.all.len()))
    }

    fn add(&mut self, one: Occurrence<P>, keep: usize) {
        self.all.push_back(Arc::new(one));
        if self.all.len() > keep {
            self.all.pop_front();
            self.first = self.first.saturating_add(1);
        }
    }

    /// What is there from this position on.
    fn from(&self, at: u64) -> impl Iterator<Item = &Arc<Occurrence<P>>> {
        let before = at.saturating_sub(self.first);
        let before = usize::try_from(before).unwrap_or(usize::MAX);
        self.all.iter().skip(before)
    }

    /// Where a client goes on that was at `known`, or at a place that nobody knows.
    fn place(&self, known: Option<u64>, oldest: Option<Timestamp>) -> Place {
        let known = known.filter(|at| (self.first..=self.end()).contains(at));
        // After a restart, everything here is new to the client.
        let from = known.unwrap_or(self.first);
        let is_old = |one: &&Arc<Occurrence<P>>| oldest.is_some_and(|oldest| one.at < oldest);
        let old = count(self.from(from).take_while(is_old).count());
        Place {
            at: from.saturating_add(old),
            truncated: known.is_none() || old > 0,
        }
    }

    /// The first position from this one on that is still there, and everything after it.
    fn rest(&self, from: u64) -> (u64, Vec<Arc<Occurrence<P>>>) {
        let at = from.max(self.first);
        (at, self.from(at).cloned().collect())
    }
}

struct Inner<E: Event> {
    event: E,
    keep: usize,
    /// Tells this feed from the one before a restart, whose positions mean something else.
    run: String,
    kept: Mutex<Kept<E::Payload>>,
    /// Changes when something is published.
    news: watch::Sender<()>,
}

/// Where an author publishes one type of event. A copy publishes to the same feed.
///
/// It is in memory. A restart loses what it holds, and another copy of the server has its own.
pub struct Feed<E: Event>(Arc<Inner<E>>);

impl<E: Event> Clone for Feed<E> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<E: Event> Feed<E> {
    /// A feed that keeps this many of the latest occurrences, and at least one. A client that is further
    /// behind is told that it missed some.
    pub fn new(event: E, keep: usize) -> Self {
        const { check(E::NAME, E::DESCRIPTION) };
        Self(Arc::new(Inner {
            event,
            keep: keep.max(1),
            run: format!("{:016x}", RandomState::new().hash_one(E::NAME)),
            kept: Mutex::new(Kept {
                first: 0,
                all: VecDeque::new(),
            }),
            news: watch::Sender::new(()),
        }))
    }

    /// Tells the clients what happened, and when. It never waits for a client.
    ///
    /// Use the ID that the other system gave it, so that a client that hears of it twice can tell. Publish
    /// what happened after it happened, in that order.
    pub fn publish(
        &self,
        id: impl Into<String>,
        at: Timestamp,
        payload: E::Payload,
    ) -> Result<(), PublishError> {
        let name = E::NAME;
        let Ok(Value::Object(data)) = serde_json::to_value(&payload) else {
            return Err(PublishError::NotAnObject { name });
        };
        let size = serde_json::to_vec(&data).map_or(usize::MAX, |text| text.len());
        if size > LARGEST {
            let limit = LARGEST;
            return Err(PublishError::TooLarge { name, size, limit });
        }
        let id = id.into();
        let one = Occurrence {
            id,
            at,
            payload,
            data,
            size,
        };
        self.0.kept().add(one, self.0.keep);
        self.0.news.send_replace(());
        Ok(())
    }
}

impl<E: Event> Inner<E> {
    fn kept(&self) -> MutexGuard<'_, Kept<E::Payload>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The position in a cursor of this feed.
    fn position(&self, cursor: &str) -> Option<u64> {
        let (run, at) = cursor.split_once('-')?;
        at.parse().ok().filter(|_| run == self.run)
    }
}

fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

/// Where a client starts or goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// The position.
    pub at: u64,
    /// Whether the client missed something.
    pub truncated: bool,
}

/// What a client gets next.
pub struct Batch {
    /// Where it starts. That is later than asked for if the feed no longer holds what comes before.
    pub start: Place,
    /// Each occurrence, and the position after it.
    pub events: Vec<(JsonObject, u64)>,
    /// The position after everything that was looked at.
    pub next: u64,
    /// Whether there is more to look at already.
    pub more: bool,
}

impl Batch {
    /// Nothing yet.
    pub const fn empty(start: Place) -> Self {
        Self {
            start,
            events: Vec::new(),
            next: start.at,
            more: false,
        }
    }
}

/// Whether the caller may hear of the event, once the author's code has found out.
pub type Checking<'a> = Pin<Box<dyn Future<Output = Access> + Send + 'a>>;

/// A feed for one caller, with arguments that were accepted. The types of the event are hidden.
pub trait Reader: Send + Sync {
    /// The name of the type of event.
    fn name(&self) -> &'static str;
    /// Asks whether the caller may hear of the event now.
    fn access(&self) -> Checking<'_>;
    /// Where to start. `oldest` is the earliest time that the client still wants to hear of.
    fn start(&self, cursor: Option<&str>, oldest: Option<Timestamp>) -> Place;
    /// What happened from this position on. It gives at most `most` occurrences, which is at least 1.
    fn read(&self, from: u64, most: usize) -> Batch;
    /// The position as the client keeps it.
    fn cursor(&self, at: u64) -> String;
    /// Changes when something is published.
    fn news(&self) -> watch::Receiver<()>;
}

pub struct FeedReader<E: Event> {
    feed: Feed<E>,
    caller: Caller,
    arguments: E::Arguments,
}

impl<E: Event> FeedReader<E> {
    pub const fn new(feed: Feed<E>, caller: Caller, arguments: E::Arguments) -> Self {
        Self {
            feed,
            caller,
            arguments,
        }
    }
}

impl<E: Event> Reader for FeedReader<E> {
    fn name(&self) -> &'static str {
        E::NAME
    }

    fn access(&self) -> Checking<'_> {
        Box::pin(self.feed.0.event.access(&self.caller, &self.arguments))
    }

    fn start(&self, cursor: Option<&str>, oldest: Option<Timestamp>) -> Place {
        let feed = &self.feed.0;
        let Some(cursor) = cursor else {
            let at = feed.kept().end();
            let truncated = false;
            return Place { at, truncated };
        };
        feed.kept().place(feed.position(cursor), oldest)
    }

    fn read(&self, from: u64, most: usize) -> Batch {
        let (at, left) = self.feed.0.kept().rest(from);
        let truncated = at > from;
        let mut batch = Batch::empty(Place { at, truncated });
        let mut bytes = 0_usize;
        // The author's code runs here, so the feed is not locked.
        for one in left {
            if batch.events.len() >= most || bytes >= FULL {
                batch.more = true;
                break;
            }
            batch.next = batch.next.saturating_add(1);
            if self.feed.0.event.matches(&self.arguments, &one.payload) {
                bytes = bytes.saturating_add(one.size);
                let shown = json!({
                    "eventId": one.id,
                    "name": E::NAME,
                    "timestamp": one.at.to_string(),
                    "data": one.data,
                });
                let shown = shown.as_object().cloned().unwrap_or_default();
                batch.events.push((shown, batch.next));
            }
        }
        batch
    }

    fn cursor(&self, at: u64) -> String {
        format!("{}-{at}", self.feed.0.run)
    }

    fn news(&self) -> watch::Receiver<()> {
        self.feed.0.news.subscribe()
    }
}

/// The earliest time that is at most this long ago.
pub fn oldest(now: Timestamp, milliseconds: u64) -> Timestamp {
    let age = i64::try_from(milliseconds).unwrap_or(i64::MAX);
    let age = SignedDuration::from_millis(age);
    now.checked_sub(age).unwrap_or(Timestamp::MIN)
}
