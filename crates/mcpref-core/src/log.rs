//! Logs, as one JSON object on each line.
//!
//! An [`Event`] holds only numbers and texts that are fixed in the program, so a request's private
//! text cannot get into the log. Events from libraries are dropped, because some of them log whole
//! requests.

use std::fmt::Debug;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde_json::{Map, Value};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;

use crate::{LogError, TraceParent};

/// Marks this program's own events.
const TARGET: &str = "mcpref::event";

/// Gives the current time.
pub type Clock = fn() -> Timestamp;

/// How a piece of work ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// It worked.
    Ok,
    /// It returned an error.
    Error,
    /// It was not started.
    Refused,
    /// It panicked.
    Panicked,
    /// It passed its time limit.
    TimedOut,
    /// The client gave up.
    Cancelled,
    /// It has to ask the user something first.
    InputRequired,
    /// It goes on as a task.
    Task,
    /// It was dropped before it ended.
    Aborted,
}

impl Outcome {
    /// The word that logs and audit records use.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::Refused => "refused",
            Self::Panicked => "panicked",
            Self::TimedOut => "timed_out",
            Self::Cancelled => "cancelled",
            Self::InputRequired => "input_required",
            Self::Task => "task",
            Self::Aborted => "aborted",
        }
    }
}

/// Something that happened. The log and the other signals show nothing else.
#[derive(Debug, Clone, Copy)]
#[must_use = "an event is written only by `error`, `warn`, `info`, or `debug`"]
#[non_exhaustive]
pub struct Event {
    /// What happened, in `snake_case`.
    pub name: &'static str,
    /// The server's own number for the request.
    pub request: Option<u64>,
    /// The protocol method.
    pub method: Option<&'static str>,
    /// What it is about, such as the name of a tool.
    pub subject: Option<&'static str>,
    /// How the work ended.
    pub outcome: Option<&'static str>,
    /// How long the work took.
    pub duration: Option<Duration>,
    /// A number of things.
    pub count: Option<u64>,
    /// An HTTP status.
    pub status: Option<u16>,
    /// The port of this server.
    pub port: Option<u16>,
    /// The client's own trace. It is not in the log.
    pub trace: Option<TraceParent>,
}

/// Gets every event, whatever the level of the log.
pub trait Signals: Send + Sync {
    /// Something happened. This must not block.
    fn event(&self, event: &Event);

    /// Sends what is left, because the program is about to end.
    fn finish(&self) {}
}

static SIGNALS: OnceLock<Box<dyn Signals>> = OnceLock::new();

/// Sends each event of the whole program to `signals` too. Only one can be given.
pub fn also_to(signals: Box<dyn Signals>) -> Result<(), LogError> {
    SIGNALS.set(signals).map_err(|_| LogError::AlreadyStarted)
}

/// Sends what is left. Call it when the program is about to end.
pub fn finish() {
    if let Some(signals) = SIGNALS.get() {
        signals.finish();
    }
    written(LAST_LINES);
}

/// How many lines wait for a slow reader. The ones after that are lost.
const WAITING: usize = 1000;

/// How long the end of the program waits for the last lines.
const LAST_LINES: Duration = Duration::from_secs(1);

/// The way to the thread that writes the log.
static WRITER: OnceLock<SyncSender<Message>> = OnceLock::new();

enum Message {
    Line(String),
    /// Answers when all lines before it are written.
    Written(SyncSender<()>),
}

/// Waits until every line so far is written, but no longer than this.
fn written(most: Duration) {
    let Some(writer) = WRITER.get() else {
        return;
    };
    let until = Instant::now() + most;
    let (done, wait) = mpsc::sync_channel(1);
    let mut message = Message::Written(done);
    while let Err(TrySendError::Full(back)) = writer.try_send(message) {
        if Instant::now() >= until {
            return;
        }
        message = back;
        thread::sleep(Duration::from_millis(5));
    }
    let _ = wait.recv_timeout(until.saturating_duration_since(Instant::now()));
}

fn write_all<W: Write>(messages: &Receiver<Message>, mut lines: Lines<W>) {
    while let Ok(message) = messages.recv() {
        match message {
            Message::Line(line) => lines.write(&line),
            Message::Written(done) => {
                let _ = done.try_send(());
            },
        }
    }
}

macro_rules! write_event {
    ($event:expr, $level:expr) => {{
        tracing::event!(
            target: TARGET,
            $level,
            event = $event.name,
            request = $event.request,
            method = $event.method,
            subject = $event.subject,
            outcome = $event.outcome,
            duration_ms = $event.duration.map(milliseconds),
            count = $event.count,
            status = $event.status,
            port = $event.port,
        );
        $event.signal();
    }};
}

impl Event {
    /// An event with only a name, in `snake_case`.
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            request: None,
            method: None,
            subject: None,
            outcome: None,
            duration: None,
            count: None,
            status: None,
            port: None,
            trace: None,
        }
    }

    /// Adds the server's own number for the request.
    pub const fn request(mut self, number: u64) -> Self {
        self.request = Some(number);
        self
    }

    /// Adds the protocol method.
    pub const fn method(mut self, method: &'static str) -> Self {
        self.method = Some(method);
        self
    }

    /// Adds what the event is about, such as the name of a tool.
    pub const fn subject(mut self, subject: &'static str) -> Self {
        self.subject = Some(subject);
        self
    }

    /// Adds how the work ended.
    pub const fn outcome(mut self, outcome: Outcome) -> Self {
        self.outcome = Some(outcome.as_str());
        self
    }

    /// Adds how long the work took.
    pub const fn took(mut self, time: Duration) -> Self {
        self.duration = Some(time);
        self
    }

    /// Adds a number of things.
    pub const fn count(mut self, count: u64) -> Self {
        self.count = Some(count);
        self
    }

    /// Adds an HTTP status.
    pub const fn status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    /// Adds the port of this server.
    pub const fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Adds the client's own trace.
    pub const fn trace(mut self, trace: Option<TraceParent>) -> Self {
        self.trace = trace;
        self
    }

    fn signal(&self) {
        if let Some(signals) = SIGNALS.get() {
            signals.event(self);
        }
    }

    /// Writes it as an error.
    pub fn error(self) {
        write_event!(self, Level::ERROR);
    }

    /// Writes it as a warning.
    pub fn warn(self) {
        write_event!(self, Level::WARN);
    }

    /// Writes it as information.
    pub fn info(self) {
        write_event!(self, Level::INFO);
    }

    /// Writes it for someone who is looking for a fault.
    pub fn debug(self) {
        write_event!(self, Level::DEBUG);
    }
}

fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// Makes a receiver of the events that writes each one before the program goes on, such as for a test.
pub fn subscriber<W: Write + Send + 'static>(
    level: LevelFilter,
    out: W,
    clock: Clock,
) -> impl Subscriber + Send + Sync {
    let lines = Mutex::new(Lines { out, torn: false });
    let write = move |line: String| {
        let mut lines = lines.lock().unwrap_or_else(PoisonError::into_inner);
        lines.write(&line);
    };
    tracing_subscriber::registry().with(JsonLines {
        level,
        write,
        clock,
    })
}

/// Starts logging for the whole program, and logs where a panic happened, but never its message.
///
/// A thread of its own writes the lines, so that a reader that is slow or gone cannot hold up the server. Call
/// [`finish`] at the end, or the last lines can be lost.
pub fn start<W: Write + Send + 'static>(
    level: LevelFilter,
    out: W,
    clock: Clock,
) -> Result<(), LogError> {
    let (writer, messages) = mpsc::sync_channel(WAITING);
    let to = writer.clone();
    let write = move |line| {
        // If there is no room, the line is lost.
        let _ = to.try_send(Message::Line(line));
    };
    let receiver = tracing_subscriber::registry().with(JsonLines {
        level,
        write,
        clock,
    });
    tracing::subscriber::set_global_default(receiver).map_err(|_| LogError::AlreadyStarted)?;
    let _ = WRITER.set(writer);
    thread::spawn(move || write_all(&messages, Lines { out, torn: false }));
    std::panic::set_hook(Box::new(log_panic));
    Ok(())
}

fn log_panic(info: &PanicHookInfo<'_>) {
    let place = info.location();
    // Only the file's name: its full path can hold the name of whoever built the program.
    let file = place
        .and_then(|place| Path::new(place.file()).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("unknown");
    let line = place.map(|place| u64::from(place.line()));
    tracing::event!(target: TARGET, Level::ERROR, event = "panic", file, line);
    Event::new("panic").signal();
}

struct JsonLines<F> {
    level: LevelFilter,
    write: F,
    clock: Clock,
}

struct Lines<W> {
    out: W,
    /// Whether the last write failed, and may have left half a line.
    torn: bool,
}

impl<W: Write> Lines<W> {
    /// A log that fails must not stop the server, so a line that cannot be written is lost.
    fn write(&mut self, line: &str) {
        let start = if self.torn { "\n" } else { "" };
        let text = format!("{start}{line}\n");
        let written = self.out.write_all(text.as_bytes());
        self.torn = written.and_then(|()| self.out.flush()).is_err();
    }
}

impl<S, F> Layer<S> for JsonLines<F>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    F: Fn(String) + Send + Sync + 'static,
{
    fn enabled(&self, metadata: &tracing::Metadata<'_>, _: Context<'_, S>) -> bool {
        metadata.target() == TARGET && *metadata.level() <= self.level
    }

    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut line = Fields(Map::new());
        line.0
            .insert("at".to_owned(), Value::from((self.clock)().to_string()));
        let level = event.metadata().level().as_str().to_ascii_lowercase();
        line.0.insert("level".to_owned(), Value::from(level));
        event.record(&mut line);
        (self.write)(Value::Object(line.0).to_string());
    }
}

struct Fields(Map<String, Value>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), Value::from(value));
    }

    /// Free text arrives here, so it is dropped.
    fn record_debug(&mut self, _: &Field, _: &dyn Debug) {}
}
