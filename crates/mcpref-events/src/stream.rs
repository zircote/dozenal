//! Sends events to a client as they happen, as notifications that belong to its request.

use std::num::NonZeroU64;
use std::time::Duration;

use mcpref_core::{CallContext, Notices};
use rmcp::model::JsonObject;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::feed::{Place, Reader};
use crate::{Access, author, fault};

/// How long a stream may be silent, unless the client suggests something else.
const USUAL_HEARTBEAT: Duration = Duration::from_secs(30);
const SHORTEST_HEARTBEAT: Duration = Duration::from_secs(5);
/// Many proxies close a connection that is silent for a minute.
const LONGEST_HEARTBEAT: Duration = Duration::from_secs(50);

/// How long a stream lasts if the caller has a token. Its token may have expired meanwhile, so the client has
/// to come back with a valid one. It goes on from its cursor and misses nothing.
const LONGEST_STREAM: Duration = Duration::from_secs(3600);

/// How many events are sent between two checks of the access.
const AT_ONCE: usize = 50;

/// The time between two heartbeats that a client gets, for the one that it suggests.
pub fn heartbeat(suggested: Option<NonZeroU64>) -> Duration {
    suggested.map_or(USUAL_HEARTBEAT, |suggested| {
        Duration::from_millis(suggested.get()).clamp(SHORTEST_HEARTBEAT, LONGEST_HEARTBEAT)
    })
}

/// Why a stream ends while the client still listens.
struct Over;

struct Stream<'a> {
    reader: &'a dyn Reader,
    notices: &'a Notices,
    heartbeat: Duration,
    /// When the client has to hear something again.
    due: Instant,
    /// When the access was last checked.
    checked: Instant,
}

/// Sends events until the client leaves, the server stops, or the caller loses access.
pub async fn run(reader: &dyn Reader, start: Place, heartbeat: Duration, call: &CallContext) {
    let end = Instant::now().checked_add(LONGEST_STREAM);
    let end = end.filter(|_| call.caller.is_verified());
    let ended = async {
        match end {
            Some(end) => tokio::time::sleep_until(end).await,
            None => std::future::pending().await,
        }
    };
    let mut stream = Stream {
        reader,
        notices: &call.notices,
        heartbeat,
        due: Instant::now(),
        checked: Instant::now(),
    };
    tokio::select! {
        // In this order, so that nothing more is sent once there is a reason to end.
        biased;
        () = call.cancelled.cancelled() => {},
        () = call.closing.cancelled() => {},
        () = ended => {},
        Over = stream.tell(start) => {},
    }
}

impl Stream<'_> {
    async fn send(&mut self, method: &'static str, params: Value) -> Result<(), Over> {
        let params = match params {
            Value::Object(params) => params,
            _ => JsonObject::new(),
        };
        if !self.notices.send(method, params).await {
            return Err(Over);
        }
        let now = Instant::now();
        self.due = now.checked_add(self.heartbeat).unwrap_or(now);
        Ok(())
    }

    /// Confirms where the client stands.
    async fn confirm(&mut self, place: Place) -> Result<(), Over> {
        let params = json!({
            "cursor": self.reader.cursor(place.at),
            "truncated": place.truncated,
            "heartbeatMs": u64::try_from(self.heartbeat.as_millis()).unwrap_or(u64::MAX),
        });
        self.send("notifications/events/active", params).await
    }

    /// Checks the access if that was long ago. A slow client can take long for one batch.
    async fn check_again(&mut self) -> Result<(), Over> {
        if self.checked.elapsed() > LONGEST_HEARTBEAT {
            self.check().await?;
        }
        Ok(())
    }

    /// Ends the stream if the caller may not hear of the event any more.
    async fn check(&mut self) -> Result<(), Over> {
        let error = match author::access(self.reader).await {
            Ok(Access::Allowed) => {
                self.checked = Instant::now();
                return Ok(());
            },
            Ok(Access::Refused) => fault::forbidden("access revoked"),
            Err(error) => error,
        };
        let params = json!({"error": error});
        self.send("notifications/events/terminated", params).await?;
        Err(Over)
    }

    async fn tell(&mut self, start: Place) -> Over {
        match author::caught(self.tell_all(start)).await {
            Ok(Err(Over)) => {},
            Ok(Ok(never)) => match never {},
            Err(error) => {
                let params = json!({"error": error});
                let _ = self.send("notifications/events/terminated", params).await;
            },
        }
        Over
    }

    async fn tell_all(&mut self, start: Place) -> Result<std::convert::Infallible, Over> {
        let mut news = self.reader.news();
        self.confirm(start).await?;
        let mut at = start.at;
        loop {
            news.borrow_and_update();
            at = self.catch_up(at).await?;
            tokio::select! {
                _ = news.changed() => {},
                () = tokio::time::sleep_until(self.due) => {
                    self.check().await?;
                    let params = json!({"cursor": self.reader.cursor(at)});
                    self.send("notifications/events/heartbeat", params).await?;
                },
            }
        }
    }

    /// Sends everything that has happened since. Gives the position after it.
    async fn catch_up(&mut self, mut at: u64) -> Result<u64, Over> {
        loop {
            let batch = self.reader.read(at, AT_ONCE);
            if batch.start.truncated || !batch.events.is_empty() {
                self.check().await?;
            }
            if batch.start.truncated {
                self.confirm(batch.start).await?;
            }
            for (mut event, after) in batch.events {
                self.check_again().await?;
                event.insert("cursor".to_owned(), self.reader.cursor(after).into());
                self.send("notifications/events/event", Value::Object(event))
                    .await?;
            }
            at = batch.next;
            if !batch.more {
                return Ok(at);
            }
        }
    }
}
