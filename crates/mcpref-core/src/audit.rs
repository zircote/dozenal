//! The record of every change: one line before it, and one line after.
//!
//! The first line has to be written before the change is made. If the second one cannot be written,
//! it is kept and written first when the next change asks for a record, and until that works no
//! change is made.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::json;

use crate::log::{Clock, Event, Outcome};
use crate::{AuditError, Caller};

/// Where the records go.
pub trait Sink: Send {
    /// Writes one line and makes sure that it is kept.
    fn append(&mut self, line: &[u8]) -> io::Result<()>;
}

impl Sink for File {
    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        self.write_all(line)?;
        // Only a file on a disk can be told to keep it. A pipe or a device refuses.
        if self.metadata()?.is_file() {
            self.sync_data()?;
        }
        Ok(())
    }
}

struct Records {
    sink: Box<dyn Sink>,
    /// Lines that could not be written yet, oldest first. Each belongs to a change that was running or that was
    /// refused just now, so there are never many more than the server runs at once.
    owed: VecDeque<String>,
    /// Whether the last write failed, and may have left half a line.
    torn: bool,
}

impl Records {
    fn write(&mut self, line: &str) -> io::Result<()> {
        let start = if self.torn { "\n" } else { "" };
        let result = self.sink.append(format!("{start}{line}\n").as_bytes());
        self.torn = result.is_err();
        result
    }

    fn settle(&mut self) -> io::Result<()> {
        while let Some(line) = self.owed.front().cloned() {
            self.write(&line)?;
            self.owed.pop_front();
        }
        Ok(())
    }
}

/// The audit log. A copy writes to the same place.
#[derive(Clone)]
pub struct AuditLog {
    records: Arc<Mutex<Records>>,
    run: Arc<str>,
    clock: Clock,
}

impl AuditLog {
    /// Starts an audit log. The records of one run of the program share a `run` value, because the
    /// numbers of its requests start again each time.
    pub fn new(sink: impl Sink + 'static, clock: Clock) -> Self {
        let run = format!("{}-{}", clock().as_millisecond(), std::process::id());
        let records = Records {
            sink: Box::new(sink),
            owed: VecDeque::new(),
            torn: false,
        };
        Self {
            records: Arc::new(Mutex::new(records)),
            run: run.into(),
            clock,
        }
    }

    /// Records that a change is about to be made. Make it only when this returns `Ok`. It waits for the disk, so
    /// do not call it on a thread of the runtime.
    pub fn begin(
        &self,
        request: u64,
        caller: &Caller,
        action: &'static str,
        target: &str,
    ) -> Result<Change, AuditError> {
        let line = json!({
            "at": (self.clock)().to_string(),
            "run": &*self.run,
            "request": request,
            "record": "started",
            "client": caller.name(),
            "client_verified": caller.is_verified(),
            "action": action,
            "target": target,
        })
        .to_string();
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        let mut written = records.settle();
        if written.is_ok() {
            written = records.write(&line);
            if written.is_err() {
                // The whole line may be there all the same. It must not look like a change that was made.
                records
                    .owed
                    .push_back(self.ended(request, action, Outcome::Refused));
            }
        }
        drop(records);
        written.map_err(|source| AuditError::Write { source })?;
        Ok(Change {
            log: self.clone(),
            request,
            action,
            outcome: Outcome::Aborted,
        })
    }

    fn ended(&self, request: u64, action: &'static str, outcome: Outcome) -> String {
        json!({
            "at": (self.clock)().to_string(),
            "run": &*self.run,
            "request": request,
            "record": "ended",
            "action": action,
            "outcome": outcome.as_str(),
        })
        .to_string()
    }

    fn end(&self, request: u64, action: &'static str, outcome: Outcome) {
        let line = self.ended(request, action, outcome);
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        records.owed.push_back(line);
        let settled = records.settle();
        drop(records);
        if settled.is_err() {
            Event::new("audit_failed")
                .request(request)
                .subject(action)
                .error();
        }
    }
}

/// A change that has its first record. Dropping it writes the second one, as `aborted` unless told otherwise.
#[must_use = "dropping a change records it as aborted"]
pub struct Change {
    log: AuditLog,
    request: u64,
    action: &'static str,
    outcome: Outcome,
}

impl Change {
    /// Records how the change ended.
    pub fn finish(mut self, outcome: Outcome) {
        self.outcome = outcome;
    }

    /// Says what to record when the change is dropped. It holds even if the server stops first.
    pub const fn if_dropped(&mut self, outcome: Outcome) {
        self.outcome = outcome;
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        self.log.end(self.request, self.action, self.outcome);
    }
}
