//! Tasks: work that goes on after its call has an answer.
//!
//! A tool whose [`mcpref_tools::Output`] is [`Task`] is always answered with a task, and one with
//! [`MaybeTask`] chooses in each call. The client asks how the task is with `tasks/get`, and finds the result
//! there. [`MemoryTasks`] runs the tasks and keeps them in memory, so a restart loses them.

mod ask;
mod store;
mod task;

pub use store::{Limits, MemoryTasks};
pub use task::{MaybeTask, Task, TaskContext};
