//! Every subscription of this server.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use mcpref_events::fault;
use rmcp::ErrorData;
use tokio::sync::Semaphore;

use crate::address::Address;
use crate::line::Line;
use crate::pace::Pace;
use crate::webhooks::Limits;

/// What a request is for. Each caller has places for both, so that slow deliveries do not hold up a new
/// subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Errand {
    /// Brings a message to a subscription.
    Deliver,
    /// Checks or asks a new address.
    Ask,
}

impl Errand {
    /// How many of these one caller may have on their way at once.
    pub const fn most(self) -> usize {
        match self {
            Self::Deliver => 8,
            Self::Ask => 4,
        }
    }
}

/// How many new addresses may be asked in a minute: by one caller, by one caller on one host, and on one host.
const ASKS_OF_CALLER: usize = 30;
const ASKS_OF_CALLER_ON_HOST: usize = 10;
const ASKS_ON_HOST: usize = 60;

#[derive(Default)]
struct Kept {
    lines: BTreeMap<String, Arc<Line>>,
    /// The places of each caller. They stay as long as a subscription or a request holds them.
    places: BTreeMap<(String, Errand), Weak<Semaphore>>,
    asks: Pace,
}

/// The subscriptions, by ID. The owner is a part of the ID.
pub struct Store {
    limits: Limits,
    kept: Mutex<Kept>,
}

impl Kept {
    fn of<'a>(&'a self, owner: &'a str) -> impl Iterator<Item = &'a Arc<Line>> {
        self.lines.values().filter(move |line| line.owner == owner)
    }

    fn room(&self, owner: &str, limits: Limits) -> Result<(), ErrorData> {
        let full = |most| fault::exhausted("subscriptions", most);
        if self.lines.len() >= limits.all {
            return Err(full(limits.all));
        }
        if self.of(owner).count() >= limits.each {
            return Err(full(limits.each));
        }
        Ok(())
    }

    fn places(&mut self, owner: &str, errand: Errand) -> Arc<Semaphore> {
        self.places.retain(|_, places| places.strong_count() > 0);
        let key = (owner.to_owned(), errand);
        let known = self.places.get(&key).and_then(Weak::upgrade);
        known.unwrap_or_else(|| {
            let places = Arc::new(Semaphore::new(errand.most()));
            self.places.insert(key, Arc::downgrade(&places));
            places
        })
    }

    fn add(&mut self, limits: Limits, line: Line) -> Result<Arc<Line>, ErrorData> {
        self.room(&line.owner, limits)?;
        let line = Arc::new(line);
        let old = self.lines.insert(line.id.clone(), Arc::clone(&line));
        // The same request came twice at the same moment. Only one of them may deliver.
        if let Some(old) = old {
            old.ended.cancel();
        }
        Ok(line)
    }

    fn remove(&mut self, line: &Arc<Line>, only_if: impl FnOnce(&Line) -> bool) -> bool {
        // The client may have made a new one with the same ID.
        let is_here = self
            .lines
            .get(&line.id)
            .is_some_and(|one| Arc::ptr_eq(one, line));
        if is_here && !only_if(line) {
            return false;
        }
        if is_here {
            self.lines.remove(&line.id);
        }
        true
    }
}

impl Store {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            kept: Mutex::default(),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Renews the subscription with this ID, if there is one.
    pub fn renew(&self, id: &str, renew: impl FnOnce(&Line)) -> Option<Arc<Line>> {
        let kept = self.kept();
        // One that is over is as good as gone, even if its task has not noticed yet.
        let line = kept.lines.get(id).filter(|line| !line.is_over()).cloned();
        if let Some(line) = &line {
            renew(line);
        }
        drop(kept);
        line
    }

    /// Whether there is room for one more.
    pub fn room(&self, owner: &str) -> Result<(), ErrorData> {
        self.kept().room(owner, self.limits)
    }

    /// How much this caller may have on its way at once, for all of its subscriptions together.
    pub fn places(&self, owner: &str, errand: Errand) -> Arc<Semaphore> {
        self.kept().places(owner, errand)
    }

    pub fn add(&self, line: Line) -> Result<Arc<Line>, ErrorData> {
        self.kept().add(self.limits, line)
    }

    /// Whether the address already gets events of this caller, so that it has said that it wants them.
    pub fn has_asked(&self, owner: &str, address: &Address) -> bool {
        self.kept()
            .of(owner)
            .any(|line| line.address.text == address.text)
    }

    /// Counts one more question to an address, unless there were too many in this minute.
    pub fn may_ask(&self, owner: &str, address: &Address) -> Result<(), ErrorData> {
        let host = address.host();
        let all = [
            (format!("caller {owner}"), ASKS_OF_CALLER),
            (format!("both {host} {owner}"), ASKS_OF_CALLER_ON_HOST),
            (format!("host {host}"), ASKS_ON_HOST),
        ];
        let asked = self.kept().asks.take(&all);
        asked.map_err(|most| fault::exhausted("verificationsPerMinute", most))
    }

    /// Ends the subscription with this ID.
    pub fn end(&self, id: &str) -> bool {
        let line = self.kept().lines.remove(id);
        line.is_some_and(|line| {
            line.ended.cancel();
            !line.is_over()
        })
    }

    /// Takes the subscription out if its time is over. Says whether it is out.
    pub fn expire(&self, line: &Arc<Line>) -> bool {
        self.kept().remove(line, Line::is_over)
    }

    pub fn remove(&self, line: &Arc<Line>) {
        self.kept().remove(line, |_| true);
    }
}
