//! Limits how many streams are open.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use mcpref_core::Caller;
use rmcp::ErrorData;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::fault;

/// One caller may have this part of all streams, so that it does not keep the others out.
const SHARE: usize = 4;

/// The streams that may be open.
pub struct Places {
    all: Arc<Semaphore>,
    most: usize,
    /// Those of each caller, as long as it has one open.
    callers: Mutex<BTreeMap<String, Weak<Semaphore>>>,
}

/// What an open stream holds.
pub struct Held {
    _own: Option<OwnedSemaphorePermit>,
    _shared: OwnedSemaphorePermit,
}

impl Places {
    pub fn new(most: usize) -> Self {
        let most = most.min(Semaphore::MAX_PERMITS);
        Self {
            all: Arc::new(Semaphore::new(most)),
            most,
            callers: Mutex::default(),
        }
    }

    /// Makes room for one more stream of this caller. Without a token the name of a caller is only what it
    /// says, so all of those callers share one limit.
    pub fn take(&self, caller: &Caller) -> Result<Held, ErrorData> {
        let own = caller.is_verified().then(|| self.own(caller.name()));
        let own = own.transpose()?;
        let shared = Arc::clone(&self.all).try_acquire_owned();
        let shared = shared.map_err(|_| fault::exhausted("streams", self.most))?;
        Ok(Held {
            _own: own,
            _shared: shared,
        })
    }

    fn own(&self, name: &str) -> Result<OwnedSemaphorePermit, ErrorData> {
        let most = self.most.div_ceil(SHARE);
        let mut callers = self.callers.lock().unwrap_or_else(PoisonError::into_inner);
        callers.retain(|_, places| places.strong_count() > 0);
        let known = callers.get(name).and_then(Weak::upgrade);
        let places = known.unwrap_or_else(|| {
            let places = Arc::new(Semaphore::new(most));
            callers.insert(name.to_owned(), Arc::downgrade(&places));
            places
        });
        drop(callers);
        let place = places.try_acquire_owned();
        place.map_err(|_| fault::exhausted("streamsOfCaller", most))
    }
}
