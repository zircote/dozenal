//! What the author of a tool writes.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use mcpref_core::{CallContext, TaskControl, UserInput};
use mcpref_tools::{Ended, Later, Linked, Output, ToolError};
use rmcp::model::{CallToolResult, JsonObject};

use crate::ask::Asked;

/// A result that comes later. The client gets a task at once.
///
/// ```
/// # use std::time::Duration;
/// # use mcpref_core::CallContext;
/// # use mcpref_tasks::Task;
/// # use mcpref_tools::{ReadTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// # struct Report;
/// # impl ReadTool for Report {
/// #     const NAME: &'static str = "demo_make_report";
/// #     const DESCRIPTION: &'static str = "Makes a report.";
/// #     type Input = Nothing;
///     type Output = Task<Text>;
/// #     fn sample() -> Nothing { Nothing {} }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Task<Text>, ToolError> {
///         Ok(Task::new(Duration::from_secs(600), |task| async move {
///             task.say("reading the numbers");
///             Ok(Text("the report".to_owned()))
///         }))
///     }
/// # }
/// # mcpref_tools::Registry::new().read(Report);
/// ```
///
/// It does not compile without the longest time that the work may take:
///
/// ```compile_fail,E0061
/// # use mcpref_tasks::Task;
/// # use mcpref_tools::Text;
/// let task = Task::new(|_| async move { Ok(Text("the report".to_owned())) });
/// ```
pub struct Task<O>(Later, std::marker::PhantomData<fn() -> O>);

impl<O: Output> Task<O> {
    /// Work that may take as long as `lifetime`, or less if the operator says so. It runs on a thread of its
    /// own, so it may block, but only work that waits with `await` can be stopped before it ends.
    pub fn new<W, F>(lifetime: Duration, work: W) -> Self
    where
        W: FnOnce(TaskContext) -> F + Send + 'static,
        F: Future<Output = Result<O, ToolError>> + Send + 'static,
    {
        let later = Later::new(lifetime, |call, control| {
            work(TaskContext {
                call,
                control,
                questions: AtomicU64::new(0),
            })
        });
        Self(later, std::marker::PhantomData)
    }
}

impl<O: Output> Output for Task<O> {
    const IS_TASK: bool = true;

    fn schema() -> Option<Arc<JsonObject>> {
        O::schema()
    }

    fn linked() -> Option<Linked> {
        O::linked()
    }

    fn into_result(self) -> Result<CallToolResult, ToolError> {
        Err(ToolError::new("a task cannot be the result of a task"))
    }

    fn into_end(self) -> Result<Ended, ToolError> {
        Ok(Ended::Later(self.0))
    }
}

/// A result, or a task that gives it later. Give a task only when the call's `background` offers it:
/// otherwise the client is refused.
pub enum MaybeTask<O> {
    /// The result.
    Now(O),
    /// The result comes later.
    Later(Task<O>),
}

impl<O: Output> Output for MaybeTask<O> {
    fn schema() -> Option<Arc<JsonObject>> {
        O::schema()
    }

    fn linked() -> Option<Linked> {
        O::linked()
    }

    fn into_result(self) -> Result<CallToolResult, ToolError> {
        match self {
            Self::Now(output) => output.into_result(),
            Self::Later(task) => task.into_result(),
        }
    }

    fn into_end(self) -> Result<Ended, ToolError> {
        match self {
            Self::Now(output) => output.into_end(),
            Self::Later(task) => task.into_end(),
        }
    }
}

/// What the work of a task gets.
pub struct TaskContext {
    call: CallContext,
    control: Arc<dyn TaskControl>,
    questions: AtomicU64,
}

impl TaskContext {
    /// The call that started the task: who made it, and what the client can do. Its `cancelled` is cancelled
    /// when the task is to stop. Its `input` cannot ask; use [`Self::ask`].
    pub const fn call(&self) -> &CallContext {
        &self.call
    }

    /// Tells the client how far the work is. A model may read it, so it holds nothing private.
    pub fn say(&self, message: impl Into<String>) {
        self.control.say(message.into());
    }

    /// Asks the user, and waits for the answers. `questions` asks as a tool does, with `form` or `page`, and
    /// runs again when the answers are there. So it does nothing else. If it asks several questions before
    /// it gives an error on, they go to the user together. A client that looks just then may see one a moment
    /// before the others.
    pub async fn ask<T: Send>(
        &self,
        mut questions: impl FnMut(&CallContext) -> Result<T, ToolError> + Send,
    ) -> Result<T, ToolError> {
        let asked = Arc::new(Asked::new(self.call.capabilities.clone()));
        let mut call = self.call.clone();
        call.input = UserInput::new(Arc::clone(&asked) as _);
        loop {
            let result = questions(&call);
            if let Some(fault) = asked.fault() {
                return Err(fault.into());
            }
            let hidden = asked.hidden();
            let waiting = asked.waiting();
            // An error of another kind is certain already, so no answer is needed.
            let is_waiting = matches!(&result, Err(error) if error.is_waiting());
            if !is_waiting || waiting.is_empty() {
                return result;
            }
            // The answers to the others would be of no use.
            if let Some(hidden) = hidden {
                return Err(hidden.into());
            }
            // All at once, and not one after the other, so that the user sees them together.
            let mut replies = Vec::new();
            for (key, question) in waiting {
                let number = self.questions.fetch_add(1, Ordering::Relaxed);
                let shown = format!("{key}-{number}");
                replies.push((key, self.control.ask(shown, question)));
            }
            for (key, reply) in crate::ask::all(replies).await {
                asked.answer(key, reply.ok_or_else(ToolError::cancelled)?);
            }
        }
    }
}
