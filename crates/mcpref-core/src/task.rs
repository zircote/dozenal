//! Work that goes on after its call has an answer.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use rmcp::ErrorData;
use rmcp::model::{
    CallToolResult, ClientCapabilities, DetailedTask, ElicitRequestParams, InputResponses, Task,
};
use serde_json::Value;

use crate::{Answer, Caller};

/// Something that takes time and cannot fail.
pub type Waiting<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What running work can do with its task.
pub trait TaskControl: Send + Sync {
    /// Asks the user and waits for the reply. There is none if the task was cancelled. Each question of a
    /// task needs a `key` that was not used before.
    fn ask(&self, key: String, question: ElicitRequestParams) -> Waiting<'_, Option<Value>>;

    /// Whether the user has given a reply.
    fn was_answered(&self) -> bool;

    /// Tells the client how far the work is. A model may read it.
    fn say(&self, message: String);

    /// Waits until the client cancels the task.
    fn cancelled(&self) -> Waiting<'_, ()>;
}

/// What work gets when it starts.
#[non_exhaustive]
pub struct JobContext {
    /// How long the work may take. It has to end by then.
    pub lifetime: Duration,
    /// The task that shows the work to the client.
    pub control: Arc<dyn TaskControl>,
    /// The place in the limit of running tasks. Keep it until the work has really ended.
    pub place: Box<dyn Send>,
}

impl JobContext {
    /// What a provider gives to the work.
    pub fn new(
        lifetime: Duration,
        control: Arc<dyn TaskControl>,
        place: impl Send + 'static,
    ) -> Self {
        Self {
            lifetime,
            control,
            place: Box::new(place),
        }
    }
}

/// How work ended.
#[derive(Debug)]
pub enum JobEnd {
    /// It gave this result, which can also be an error of the tool.
    Done(CallToolResult),
    /// It broke, or took too long.
    Failed(ErrorData),
    /// It stopped because the client cancelled the task.
    Cancelled,
}

/// Starts the work. If it is dropped, the work never ran.
pub type StartJob = Box<dyn FnOnce(JobContext) -> Waiting<'static, JobEnd> + Send>;

/// Work that is ready to run as a task.
pub struct Job {
    /// Who asked for it.
    pub owner: Caller,
    /// How long it may take, as its author says. The operator can allow less.
    pub lifetime: Duration,
    /// Whether it may change something.
    pub writes: bool,
    /// Starts it.
    pub run: StartJob,
}

/// Runs work as tasks, and answers for them. For an ID that is unknown, or that belongs to another caller,
/// every method gives the same error, with the code for invalid parameters.
pub trait TaskProvider: Send + Sync {
    /// Starts the work. There is no task if too many are running. When this gives a task, [`Self::get`]
    /// finds it.
    fn start(&self, job: Job) -> Answer<'_, Option<Task>>;

    /// Gives the state of a task.
    fn get<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, DetailedTask>;

    /// Whether the work of a task may change something, as its [`Job`] says. Over HTTP, a reply to such a task
    /// needs the same right as the call that started it.
    fn writes<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, bool>;

    /// Passes on the user's replies. Those that nobody waits for are ignored.
    fn reply<'a>(
        &'a self,
        id: &'a str,
        caller: &'a Caller,
        replies: InputResponses,
    ) -> Answer<'a, ()>;

    /// Asks a task to stop.
    fn cancel<'a>(&'a self, id: &'a str, caller: &'a Caller) -> Answer<'a, ()>;
}

/// Runs work after the call, if the server and the client can.
#[derive(Clone, Default)]
pub struct Background(State);

#[derive(Clone, Default)]
enum State {
    #[default]
    Off,
    NotDeclared,
    On(Arc<dyn TaskProvider>),
}

impl fmt::Debug for Background {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Background")
            .field("is_offered", &self.is_offered())
            .finish_non_exhaustive()
    }
}

impl Background {
    /// Runs work with this provider.
    pub fn new(provider: Arc<dyn TaskProvider>) -> Self {
        Self(State::On(provider))
    }

    pub(crate) fn of(
        provider: Option<&Arc<dyn TaskProvider>>,
        client: &ClientCapabilities,
    ) -> Self {
        Self(match provider {
            None => State::Off,
            Some(provider) if client.supports_tasks() => State::On(Arc::clone(provider)),
            Some(_) => State::NotDeclared,
        })
    }

    /// Whether this call can be answered with a task.
    pub const fn is_offered(&self) -> bool {
        matches!(self.0, State::On(_))
    }

    /// Gives the reason if this call cannot be answered with a task.
    pub fn check(&self) -> Result<(), ErrorData> {
        self.provider().map(drop)
    }

    /// Starts the work. There is no task if too many are running.
    pub async fn start(&self, job: Job) -> Result<Option<Task>, ErrorData> {
        self.provider()?.start(job).await
    }

    fn provider(&self) -> Result<&Arc<dyn TaskProvider>, ErrorData> {
        match &self.0 {
            State::On(provider) => Ok(provider),
            State::NotDeclared => Err(ErrorData::missing_required_client_capability(
                ClientCapabilities::builder().enable_tasks().build(),
            )),
            State::Off => Err(ErrorData::internal_error(
                "this server cannot run tasks; build it with the feature 'tasks'",
                None,
            )),
        }
    }
}
