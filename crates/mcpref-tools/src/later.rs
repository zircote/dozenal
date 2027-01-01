//! Work that a tool leaves for a task.

use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mcpref_core::audit::Change;
use mcpref_core::log::{Event, Outcome};
use mcpref_core::{
    AskError, Background, CallContext, Job, JobContext, JobEnd, Progress, Questions, TaskControl,
    UserInput, Waiting,
};
use rmcp::ErrorData;
use rmcp::model::{
    CallToolResult, ContentBlock, ElicitRequestParams, ElicitResult, InputRequiredResult,
};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::registry::{Entry, shown};
use crate::run::{Guard, Limits, measure, record, shorten, start, what_next};
use crate::{Output, ToolError};

/// The result of work, and why it cannot be shown if that is so.
type Made = Result<CallToolResult, ToolError>;
type Work = Pin<Box<dyn Future<Output = Result<Made, ToolError>> + Send>>;

const CANCELLED: &str = "the task was cancelled";

/// What a tool's work came to.
pub enum Ended {
    /// It is done.
    Done(CallToolResult),
    /// It goes on as a task.
    Later(Later),
}

/// Work that goes on as a task, after the call has its answer.
pub struct Later {
    pub(crate) lifetime: Duration,
    work: Box<dyn FnOnce(CallContext, Arc<dyn TaskControl>) -> Work + Send>,
}

impl Later {
    /// Work that may take as long as `lifetime`. The operator can allow less.
    pub fn new<O, W, F>(lifetime: Duration, work: W) -> Self
    where
        O: Output,
        W: FnOnce(CallContext, Arc<dyn TaskControl>) -> F + Send + 'static,
        F: Future<Output = Result<O, ToolError>> + Send + 'static,
    {
        Self {
            lifetime,
            work: Box::new(|context, control| {
                let work = work(context, control);
                Box::pin(async { work.await.map(Output::into_result) })
            }),
        }
    }

    /// Makes the job for the task. If nobody starts it, the change that belongs to it is recorded as refused.
    pub(crate) fn into_job(
        self,
        entry: &Entry,
        limits: Limits,
        change: Option<Change>,
        context: CallContext,
    ) -> Job {
        let records = Records {
            change,
            is_started: false,
        };
        let entry = entry.clone();
        Job {
            owner: context.caller.clone(),
            lifetime: self.lifetime,
            writes: entry.writes,
            run: Box::new(move |given| {
                Box::pin(run(entry, limits, self.work, records, context, given))
            }),
        }
    }
}

struct Records {
    change: Option<Change>,
    is_started: bool,
}

impl Drop for Records {
    fn drop(&mut self) {
        if let Some(change) = self.change.take().filter(|_| !self.is_started) {
            record(change, Outcome::Refused);
        }
    }
}

/// Logs how the task ended, also when the server stops before that.
struct Finished {
    number: u64,
    name: &'static str,
    since: Instant,
    outcome: Outcome,
}

impl Drop for Finished {
    fn drop(&mut self) {
        Event::new("task_finished")
            .request(self.number)
            .subject(self.name)
            .outcome(self.outcome)
            .took(self.since.elapsed())
            .info();
    }
}

async fn run(
    entry: Entry,
    limits: Limits,
    work: Box<dyn FnOnce(CallContext, Arc<dyn TaskControl>) -> Work + Send>,
    mut records: Records,
    mut context: CallContext,
    given: JobContext,
) -> JobEnd {
    records.is_started = true;
    let mut finished = Finished {
        number: context.number,
        name: entry.name,
        since: Instant::now(),
        outcome: Outcome::Aborted,
    };
    let control = Arc::new(Speaker {
        control: given.control,
        is_open: Mutex::new(true),
    });
    // Before the task, or in it.
    let was_answered = context.input.was_answered();
    let cancelled = CancellationToken::new();
    // The call has its answer, so what belongs to it has no use any more.
    context.cancelled = cancelled.clone();
    context.progress = Progress::default();
    context.background = Background::default();
    context.input = UserInput::new(Arc::new(NotHere));
    let stopped = Arc::new(OnceLock::new());
    let guard = Guard::new(records.change.take(), Arc::clone(&stopped), given.place);
    let with: Arc<dyn TaskControl> = Arc::clone(&control) as _;
    let mut thread = start(
        move || work(context, with),
        guard,
        stopped,
        // The audit log and the task look at the same error, so they say the same.
        |result, guard| {
            guard.ended = Some(match result {
                Ok(_) => Outcome::Ok,
                Err(error) if error.is_cancelled() => Outcome::Cancelled,
                Err(_) => Outcome::Error,
            });
        },
    );
    let (outcome, message) = tokio::select! {
        biased;
        ended = &mut thread.handle => match ended {
            Ok(Ok(made)) => {
                let made = made.or_else(|error| shown(entry.writes, error));
                let made = made.and_then(|result| {
                    measure(&entry, limits, result, was_answered || control.was_answered())
                });
                finished.outcome = made.as_ref().map_or(Outcome::Error, |_| Outcome::Ok);
                return JobEnd::Done(made.unwrap_or_else(|error| failure(&shorten(limits, error))));
            },
            // Work that waited for the user. Any other error may say what was changed, so it is shown.
            Ok(Err(error)) if error.is_cancelled() => (Outcome::Cancelled, CANCELLED),
            Ok(Err(error)) => {
                finished.outcome = Outcome::Error;
                // The message of a tool that writes may say what was already changed.
                let error = if entry.writes { error } else { shorten(limits, error) };
                return JobEnd::Done(failure(&error));
            },
            Err(_) => (Outcome::Panicked, crate::run::FAULT),
        },
        () = control.cancelled() => (Outcome::Cancelled, CANCELLED),
        () = tokio::time::sleep(given.lifetime) => (Outcome::TimedOut, "the task took too long"),
    };
    cancelled.cancel();
    thread.stop(outcome);
    finished.outcome = outcome;
    let message = format!("{message}{}", what_next(&entry, outcome));
    control.close(message.clone());
    if outcome == Outcome::Cancelled {
        return JobEnd::Cancelled;
    }
    JobEnd::Failed(ErrorData::internal_error(message, None))
}

/// Work that blocks goes on after its task has ended. What it still says must not replace the last message, which
/// may warn that the change was made.
struct Speaker {
    control: Arc<dyn TaskControl>,
    is_open: Mutex<bool>,
}

impl Speaker {
    fn close(&self, message: String) {
        let mut is_open = self.is_open.lock().unwrap_or_else(PoisonError::into_inner);
        *is_open = false;
        self.control.say(message);
        drop(is_open);
    }
}

impl TaskControl for Speaker {
    fn ask(&self, key: String, question: ElicitRequestParams) -> Waiting<'_, Option<Value>> {
        self.control.ask(key, question)
    }

    fn was_answered(&self) -> bool {
        self.control.was_answered()
    }

    fn say(&self, message: String) {
        let is_open = self.is_open.lock().unwrap_or_else(PoisonError::into_inner);
        if *is_open {
            self.control.say(message);
        }
        drop(is_open);
    }

    fn cancelled(&self) -> Waiting<'_, ()> {
        self.control.cancelled()
    }
}

/// The call has its answer, so its own way to ask leads nowhere.
struct NotHere;

impl Questions for NotHere {
    fn ask(
        &self,
        _: &str,
        _: ElicitRequestParams,
        _: &dyn Fn(&ElicitResult) -> bool,
    ) -> Result<ElicitResult, AskError> {
        Err(AskError::InTask)
    }

    fn is_waiting(&self) -> bool {
        false
    }

    fn was_answered(&self) -> bool {
        false
    }

    fn result(&self) -> Result<InputRequiredResult, ErrorData> {
        Err(ErrorData::internal_error("nothing to ask", None))
    }
}

/// The result that shows an error to the model.
pub fn failure(error: &ToolError) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}
