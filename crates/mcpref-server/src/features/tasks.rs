//! Joins the tasks to the program.

use std::sync::Arc;
use std::time::Duration;

use clap::builder::RangedU64ValueParser;
use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_core::ServerBuilder;
use mcpref_tasks::{Limits, MemoryTasks};

use crate::{App, Feature, StartError};

/// Lets the tools answer with a task.
pub struct Tasks;

#[derive(Args)]
struct TaskOptions {
    /// How many tasks may run at once, from 1 to 128. One caller with a token may have half of them.
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = Limits::default().tasks,
        value_parser = RangedU64ValueParser::<usize>::new().range(1..=u64::from(Limits::MOST_TASKS)),
    )]
    max_tasks: usize,
    /// The longest that a task may take, in seconds, whatever its tool allows. At least 1, and at most 604800,
    /// which is a week.
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = Limits::default().lifetime.as_secs(),
        value_parser = RangedU64ValueParser::<u64>::new().range(1..=604_800),
    )]
    max_task_seconds: u64,
}

impl TaskOptions {
    fn limits(&self) -> Limits {
        Limits {
            tasks: self.max_tasks,
            lifetime: Duration::from_secs(self.max_task_seconds),
            ..Limits::default()
        }
    }
}

impl Feature for Tasks {
    fn options(&self, _: &App, command: Command) -> Command {
        TaskOptions::augment_args(command)
    }

    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let options = TaskOptions::from_arg_matches(options).map_err(StartError::parts)?;
        Ok(builder.tasks(Arc::new(MemoryTasks::new(options.limits()))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_are_the_limits() {
        let line = ["test", "--max-tasks", "3", "--max-task-seconds", "7"];
        let app = App::new("com.example", "mcpref", "A sample", "1.0.0");
        let options = Tasks.options(&app, Command::new("test"));
        let options = options.get_matches_from(line);
        let limits = TaskOptions::from_arg_matches(&options).unwrap().limits();
        let want = Limits {
            tasks: 3,
            lifetime: Duration::from_secs(7),
            ..Limits::default()
        };
        assert_eq!(limits, want);
    }
}
