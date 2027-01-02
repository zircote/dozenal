//! Joins the tools to the program.

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::Arc;

use clap::builder::RangedU64ValueParser;
use clap::{ArgMatches, Args, Command, FromArgMatches};
use jiff::Timestamp;
use mcpref_core::ServerBuilder;
use mcpref_core::audit::AuditLog;
use mcpref_tools::{Limits, Registry};
use tracing::level_filters::LevelFilter;

use crate::cli::LogOptions;
use crate::place::{Place, is_between_messages, is_same};
use crate::start::append;
use crate::{App, Feature, StartError, Transport};

/// The tools.
pub struct Tools;

#[derive(Args)]
struct ReadToolOptions {
    /// The longest result or error of a tool that only reads, and the longest error when a call is
    /// refused, in characters. At least 1.
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = Limits::default().characters,
        value_parser = RangedU64ValueParser::<usize>::new().range(1..),
    )]
    max_result_characters: usize,
    /// How many tool calls may run at once, from 1 to 256.
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = Limits::default().calls,
        value_parser = RangedU64ValueParser::<usize>::new().range(1..=u64::from(Limits::MOST_CALLS)),
    )]
    max_calls: usize,
}

#[derive(Args)]
struct WriteToolOptions {
    /// Turn on the tools that change something. Needs `--audit-file`.
    #[arg(long)]
    allow_writes: bool,
    /// Add a record of every change to this file. It can hold names of clients.
    #[arg(long, value_name = "PATH", requires = "allow_writes")]
    audit_file: Option<PathBuf>,
}

fn has_write_tools(app: &App) -> bool {
    registry(app).samples().any(|(_, writes, _)| writes)
}

impl Feature for Tools {
    fn options(&self, app: &App, command: Command) -> Command {
        let command = ReadToolOptions::augment_args(command);
        if has_write_tools(app) {
            WriteToolOptions::augment_args(command)
        } else {
            command
        }
    }

    fn check(&self, options: &ArgMatches, transport: &dyn Transport) -> Result<(), StartError> {
        let audit_file = options
            .try_get_one::<PathBuf>("audit_file")
            .ok()
            .flatten()
            .cloned();
        let path = audit_file.filter(|_| transport.owns_output());
        let path = path.filter(|path| is_between_messages(Place::Path(path)));
        path.map_or(Ok(()), |path| Err(StartError::OnOutput { path }))
    }

    fn add(
        &self,
        app: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let logs = LogOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let mut offered = Registry::new();
        built_in(app, &mut offered);
        let read_options = ReadToolOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let audit = if offered.samples().any(|(_, writes, _)| writes) {
            open_audit(&logs, options)?
        } else {
            None
        };
        let limits = Limits {
            characters: read_options.max_result_characters,
            calls: read_options.max_calls,
        };
        let tools = offered.offer(limits, audit).map_err(StartError::parts)?;
        Ok(builder.tools(Arc::new(tools)))
    }
}

fn open_audit(logs: &LogOptions, options: &ArgMatches) -> Result<Option<AuditLog>, StartError> {
    let write_options = WriteToolOptions::from_arg_matches(options).map_err(StartError::parts)?;
    match (write_options.allow_writes, &write_options.audit_file) {
        (false, _) => Ok(None),
        (true, None) => Err(StartError::NoAuditFile),
        (true, Some(path)) => {
            let file = append(path, private())?;
            // The log may be read by more people, and may be deleted sooner.
            let log = logs.log_file.as_deref().map_or(Place::Error, Place::Path);
            if logs.log_level != LevelFilter::OFF && is_same(log, Place::Path(path)) {
                return Err(StartError::SameFile { path: path.clone() });
            }
            Ok(Some(AuditLog::new(file, Timestamp::now)))
        },
    }
}

/// Makes a file that only the user who runs the program can read.
#[cfg(unix)]
fn private() -> OpenOptions {
    let mut options = OpenOptions::new();
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// On Windows, the folder decides who can read a file.
#[cfg(not(unix))]
fn private() -> OpenOptions {
    OpenOptions::new()
}

/// Every tool that is built in, on or off.
pub(crate) fn registry(app: &App) -> Registry {
    let mut registry = Registry::new();
    built_in(app, &mut registry);
    registry
}

/// Adds the tools registered by the project.
fn built_in(app: &App, registry: &mut Registry) {
    for register in &app.tools {
        register(registry);
    }
}
