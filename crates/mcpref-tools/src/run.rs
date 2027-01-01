//! Runs a call, and keeps one that goes wrong from hurting the others.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use mcpref_core::audit::{AuditLog, Change};
use mcpref_core::log::{Event, Outcome};
use mcpref_core::{Answer, CallContext, Job, ToolProvider, UserInput};
use rmcp::ErrorData;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, CreateTaskResult,
    JsonObject, Tool,
};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, oneshot};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio_util::sync::CancellationToken;

use crate::input::names;
use crate::later::failure;
use crate::registry::Entry;
use crate::{Ended, ToolError};

pub const FAULT: &str = "the tool failed; this is a fault in the server";

/// A tool at work.
pub type Work = Pin<Box<dyn Future<Output = Result<Ended, ToolError>> + Send>>;

/// How much the tools may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The longest result or error of a tool that only reads, in characters. It also holds for the
    /// error when a call is refused. An error of under about 70 characters is always kept, because the text
    /// that would replace it is as long.
    pub characters: usize,
    /// How many calls may run at once, up to [`Limits::MOST_CALLS`].
    /// 0 counts as 1, because a server that runs no calls would say for ever that it is busy.
    pub calls: usize,
}

impl Limits {
    /// The most calls that can run at once. Each has a thread of its own, and the runtime has 512 of
    /// those, which the input and output need too.
    pub const MOST_CALLS: u16 = 256;
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            characters: 25_000,
            calls: 32,
        }
    }
}

/// The tools, ready for calls.
pub struct Tools {
    entries: BTreeMap<&'static str, Entry>,
    limits: Limits,
    places: Arc<Semaphore>,
    /// Calls that wait for their first record. They have no place above, so that tools that read go on.
    waiting: Arc<Semaphore>,
    /// Held while a first record is written. If the disk hangs, one thread waits for it, and not one for each call.
    recorder: Arc<Semaphore>,
    audit: Option<AuditLog>,
}

impl Tools {
    pub(crate) fn new(entries: Vec<Entry>, limits: Limits, audit: Option<AuditLog>) -> Self {
        let on = entries
            .into_iter()
            .filter(|entry| audit.is_some() || !entry.writes);
        let calls = limits.calls.clamp(1, usize::from(Limits::MOST_CALLS));
        Self {
            entries: on.map(|entry| (entry.name, entry)).collect(),
            limits,
            places: Arc::new(Semaphore::new(calls)),
            waiting: Arc::new(Semaphore::new(calls)),
            recorder: Arc::new(Semaphore::new(1)),
            audit,
        }
    }

    async fn run(
        &self,
        entry: &Entry,
        arguments: JsonObject,
        mut context: CallContext,
    ) -> (Outcome, Result<Reply, ToolError>) {
        let kept = context.clone();
        let (cancelled, input) = (&kept.cancelled, &kept.input);
        // The work sees a token of its own, which is also cancelled when its time is over.
        let own = cancelled.child_token();
        let mut task = match self.admit(entry, arguments, &context).await {
            Ok(running) => {
                context.cancelled = own.clone();
                running.start(context)
            },
            Err((outcome, error)) => return (outcome, Err(shorten(self.limits, error))),
        };
        // In this order, so that work which has ended is never reported as stopped.
        let (outcome, message) = tokio::select! {
            biased;
            ended = &mut task.handle => match ended {
                Ok(Ok((Ended::Done(result), _))) => {
                    let result = measure(entry, self.limits, result, input.was_answered());
                    let outcome = result.as_ref().map_or(Outcome::Error, |_| Outcome::Ok);
                    return (outcome, result.map(|result| Reply::Give(result.into())));
                },
                Ok(Ok((Ended::Later(later), guard))) => {
                    let change = guard.and_then(|mut guard| guard.change.take());
                    if cancelled.is_cancelled() {
                        // Nobody would learn the ID of the task.
                        if let Some(change) = change {
                            record(change, Outcome::Cancelled);
                        }
                        return (Outcome::Cancelled, Err(ToolError::new(CANCELLED)));
                    }
                    return hand_over(later.into_job(entry, self.limits, change, kept.clone()), &kept).await;
                },
                Ok(Err(error)) if error.is_waiting() => return (outcome(&error, input), Err(error)),
                // The message of a tool that writes may say what was already changed.
                Ok(Err(error)) if entry.writes => return (Outcome::Error, Err(error)),
                Ok(Err(error)) => return (Outcome::Error, Err(shorten(self.limits, error))),
                Err(_) => (Outcome::Panicked, FAULT),
            },
            () = cancelled.cancelled() => (Outcome::Cancelled, CANCELLED),
            () = tokio::time::sleep(entry.time_limit) => (Outcome::TimedOut, "the tool took too long"),
        };
        task.stop(outcome);
        own.cancel();
        let next = what_next(entry, outcome);
        (outcome, Err(ToolError::new(format!("{message}{next}"))))
    }

    /// Everything that has to be true before the work starts.
    async fn admit(
        &self,
        entry: &Entry,
        arguments: JsonObject,
        context: &CallContext,
    ) -> Result<Running, (Outcome, ToolError)> {
        let refused = |message: String| (Outcome::Refused, ToolError::new(message));
        let busy = || refused("the server is busy; try again in a moment".to_owned());
        if self.places.available_permits() == 0 {
            return Err(busy());
        }
        // The tool's author wrote a part of this too. A panic here would skip the event for the call.
        let ready = catch_unwind(AssertUnwindSafe(|| (entry.start)(arguments)))
            .map_err(|_| (Outcome::Panicked, ToolError::new(FAULT)))?
            .map_err(|error| (Outcome::Refused, error))?;
        let change = match (&self.audit, &ready.target) {
            (_, None) => None,
            (None, Some(_)) => return Err(refused("this tool is off".to_owned())),
            (Some(audit), Some(target)) => {
                let waiting = Arc::clone(&self.waiting).try_acquire_owned();
                let _waiting = waiting.map_err(|_| busy())?;
                let begun = self.begin(audit, target, entry, context);
                let begun = tokio::select! {
                    biased;
                    begun = begun => begun,
                    () = context.cancelled.cancelled() => {
                        return Err((Outcome::Cancelled, ToolError::new(CANCELLED)));
                    },
                    // The same limit as for the work, whose time starts only after this.
                    () = tokio::time::sleep(entry.time_limit) => {
                        let why = "the audit log took too long, so nothing was changed";
                        return Err((Outcome::TimedOut, ToolError::new(why)));
                    },
                };
                Some(begun.map_err(refused)?)
            },
        };
        // The first record can take a while, and nothing was changed yet.
        if context.cancelled.is_cancelled() {
            return Err((Outcome::Cancelled, ToolError::new(CANCELLED)));
        }
        let place = Arc::clone(&self.places).try_acquire_owned();
        let place: Box<dyn Send> = Box::new(place.map_err(|_| busy())?);
        let stopped = Arc::new(OnceLock::new());
        let guard = Guard::new(change.and_then(Begun::start), Arc::clone(&stopped), place);
        Ok(Running {
            work: ready.work,
            guard,
            stopped,
        })
    }
}

impl Tools {
    /// Writes the first record on a thread of its own, because a slow disk must not hold up the other requests.
    async fn begin(
        &self,
        audit: &AuditLog,
        target: &str,
        entry: &Entry,
        context: &CallContext,
    ) -> Result<Begun, String> {
        let stops = |_| "the server stops, so nothing was changed".to_owned();
        let turn = Arc::clone(&self.recorder).acquire_owned().await;
        let turn = turn.map_err(|error| stops(error.to_string()))?;
        let (audit, target) = (audit.clone(), target.to_owned());
        let cancelled = context.cancelled.clone();
        let (number, caller, name) = (context.number, context.caller.clone(), entry.name);
        let (give, take) = oneshot::channel();
        spawn_blocking(move || {
            let begun = audit.begin(number, &caller, name, &target);
            drop(turn);
            let begun = begun.map(|change| Begun {
                change: Some(change),
                cancelled,
            });
            // If nobody waits any more, this drops the change.
            let _ = give.send(begun);
        });
        let begun = take.await.map_err(|error| stops(error.to_string()))?;
        begun.map_err(|error| error.to_string())
    }
}

/// A change with its first record, whose work has not started. Dropping it records that nothing was changed.
struct Begun {
    change: Option<Change>,
    cancelled: CancellationToken,
}

impl Begun {
    /// From here on, the work may change something.
    fn start(mut self) -> Option<Change> {
        self.change.take()
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        let Some(change) = self.change.take() else {
            return;
        };
        let gave_up = self.cancelled.is_cancelled().then_some(Outcome::Cancelled);
        record(change, gave_up.unwrap_or(Outcome::Refused));
    }
}

const CANCELLED: &str = "the call was cancelled";

/// Records how a change ended. It waits for the disk on a thread of its own, if there is a runtime to give one.
pub fn record(mut change: Change, outcome: Outcome) {
    // A runtime that stops drops the work below without running it.
    change.if_dropped(outcome);
    if Handle::try_current().is_ok() {
        spawn_blocking(move || drop(change));
    }
}

/// Starts a task for work that a tool left.
async fn hand_over(job: Job, context: &CallContext) -> (Outcome, Result<Reply, ToolError>) {
    match context.background.start(job).await {
        Ok(Some(task)) => {
            let task = CreateTaskResult::new(task).into();
            (Outcome::Task, Ok(Reply::Give(task)))
        },
        Ok(None) => {
            let busy = "the server has too many tasks; try again later";
            (Outcome::Refused, Err(ToolError::new(busy)))
        },
        Err(error) => (Outcome::Refused, Ok(Reply::Refuse(error))),
    }
}

/// What the client gets.
enum Reply {
    Give(CallToolResponse),
    Refuse(ErrorData),
}

/// What to do after work that was stopped.
pub const fn what_next(entry: &Entry, outcome: Outcome) -> &'static str {
    if entry.writes {
        "; the change may have been made, so check before you try again"
    } else if matches!(outcome, Outcome::TimedOut) {
        "; ask for less"
    } else {
        ""
    }
}

/// An error counts towards the limit too: it can hold the client's own text, or the answer of
/// another system.
pub fn shorten(limits: Limits, error: ToolError) -> ToolError {
    let length = error.to_string().chars().count();
    let limit = limits.characters;
    let instead = format!(
        "the call failed, and the message has {length} characters where the limit is {limit}"
    );
    // With a very low limit, the server's own short advice is worth more than this.
    if length <= limit || length <= instead.len() {
        return error;
    }
    ToolError::new(instead)
}

/// Refuses a result that is too long. A tool that writes has already made its change, so its
/// result is never refused: the client would try again. Nor is one that the user gave answers for.
pub fn measure(
    entry: &Entry,
    limits: Limits,
    result: CallToolResult,
    was_answered: bool,
) -> Result<CallToolResult, ToolError> {
    let limit = limits.characters;
    let shown: usize = result.content.iter().map(length).sum();
    // The text is often a copy of the structured part, so the longer one counts.
    let data = result.structured_content.as_ref();
    let length = shown.max(data.map_or(0, |data| data.to_string().chars().count()));
    if entry.writes || was_answered || length <= limit {
        return Ok(result);
    }
    let takes = names(&entry.shown.input_schema);
    let how = if takes.is_empty() {
        "this tool has no arguments that ask for less".to_owned()
    } else {
        format!("ask for less with its arguments: {takes}")
    };
    let message = format!("the result has {length} characters and the limit is {limit}; {how}");
    Err(ToolError::new(message))
}

/// How a call ended that gave this error. A tool may go on without an answer, so a question that waits does
/// not make every error a question.
fn outcome(error: &ToolError, input: &UserInput) -> Outcome {
    if !error.is_waiting() || !input.is_waiting() {
        return Outcome::Error;
    }
    // A client that cannot show the question is refused, so nobody was asked.
    let question = input.respond::<CallToolResponse>();
    question.map_or(Outcome::Refused, |_| Outcome::InputRequired)
}

fn length(block: &ContentBlock) -> usize {
    block.as_text().map_or_else(
        || serde_json::to_string(block).map_or(usize::MAX, |json| json.len()),
        |text| text.text.chars().count(),
    )
}

impl ToolProvider for Tools {
    fn tools(&self) -> Vec<Tool> {
        self.entries
            .values()
            .map(|entry| entry.shown.clone())
            .collect()
    }

    fn call(
        &self,
        request: CallToolRequestParams,
        context: CallContext,
    ) -> Answer<'_, CallToolResponse> {
        Box::pin(async move {
            let Some(entry) = self.entries.get(request.name.as_ref()) else {
                let error = ToolError::new(format!("unknown tool: {}", request.name));
                return Err(ErrorData::invalid_params(
                    shorten(self.limits, error).to_string(),
                    None,
                ));
            };
            if entry.is_task {
                // Before the tool runs, so that it does not ask the user for nothing.
                context.background.check()?;
            }
            let started = Instant::now();
            let number = context.number;
            let input = context.input.clone();
            let arguments = request.arguments.unwrap_or_default();
            let (outcome, result) = self.run(entry, arguments, context).await;
            Event::new("tool_finished")
                .request(number)
                .subject(entry.name)
                .outcome(outcome)
                .took(started.elapsed())
                .info();
            if matches!(&result, Err(error) if error.is_waiting() && input.is_waiting()) {
                return input.respond();
            }
            match result {
                Ok(Reply::Give(response)) => Ok(response),
                Ok(Reply::Refuse(error)) => Err(error),
                Err(error) => Ok(failure(&error).into()),
            }
        })
    }
}

/// A call that was let in and has not started.
struct Running {
    work: Box<dyn FnOnce(CallContext) -> Work + Send>,
    guard: Guard,
    stopped: Arc<OnceLock<Outcome>>,
}

impl Running {
    fn start(self, context: CallContext) -> Thread<(Ended, Option<Guard>)> {
        let input = context.input.clone();
        let work = self.work;
        start(
            // The change goes on with work that is left for a task.
            move || {
                let work = work(context);
                Box::pin(async { work.await.map(|ended| (ended, None)) })
            },
            self.guard,
            self.stopped,
            move |result, guard| {
                if let Ok((Ended::Later(_), record)) = result {
                    // If nobody waits for the call any more, its task never starts, and this records why.
                    let change = guard.change.take();
                    let stopped = Arc::clone(&guard.stopped);
                    record.replace(Guard::new(change, stopped, Box::new(())));
                }
                guard.ended = Some(match result {
                    Ok(_) => Outcome::Ok,
                    Err(error) => outcome(error, &input),
                });
            },
        )
    }
}

type Working<T> = Pin<Box<dyn Future<Output = Result<T, ToolError>> + Send>>;

/// Starts work on a thread of its own, so that work that blocks holds up only itself. The time limits, the
/// other calls, and the signal to stop need the threads of the runtime. `judge` says in the guard how the
/// work ended, unless it was stopped.
pub fn start<T: Send + 'static>(
    work: impl FnOnce() -> Working<T> + Send + 'static,
    mut guard: Guard,
    stopped: Arc<OnceLock<Outcome>>,
    judge: impl FnOnce(&mut Result<T, ToolError>, &mut Guard) + Send + 'static,
) -> Thread<T> {
    let (wanted, unwanted) = oneshot::channel::<()>();
    let runtime = Handle::current();
    let handle = spawn_blocking(move || {
        let result = runtime.block_on(async move {
            tokio::select! {
                biased;
                _ = unwanted => None,
                result = work() => Some(result),
            }
        });
        let result = result.map(|mut result| {
            judge(&mut result, &mut guard);
            result
        });
        drop(guard);
        result.unwrap_or_else(|| Err(ToolError::new("the call was stopped")))
    });
    Thread {
        handle,
        stopped,
        _wanted: wanted,
    }
}

/// Work that runs on a thread of its own.
pub struct Thread<T> {
    pub handle: JoinHandle<Result<T, ToolError>>,
    stopped: Arc<OnceLock<Outcome>>,
    /// The work stops when this is dropped, so it does not outlive the request or the task that asked for it.
    _wanted: oneshot::Sender<()>,
}

impl<T> Thread<T> {
    pub fn stop(self, why: Outcome) {
        let _ = self.stopped.set(why);
    }
}

/// Lives as long as the work itself. Work that blocks cannot be stopped, so it keeps its place in
/// the limit until it ends, and only then is its outcome recorded.
pub struct Guard {
    change: Option<Change>,
    pub ended: Option<Outcome>,
    stopped: Arc<OnceLock<Outcome>>,
    _place: Box<dyn Send>,
}

impl Guard {
    pub const fn new(
        change: Option<Change>,
        stopped: Arc<OnceLock<Outcome>>,
        place: Box<dyn Send>,
    ) -> Self {
        Self {
            change,
            ended: None,
            stopped,
            _place: place,
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let panicked = std::thread::panicking().then_some(Outcome::Panicked);
        let outcome = self
            .ended
            .or(panicked)
            .or_else(|| self.stopped.get().copied());
        if let Some(change) = self.change.take() {
            change.finish(outcome.unwrap_or(Outcome::Aborted));
        }
    }
}
