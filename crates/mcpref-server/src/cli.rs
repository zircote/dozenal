//! The command line.

use std::path::PathBuf;

use clap::{Args, Command};
use tracing::level_filters::LevelFilter;

use crate::App;
use crate::features::TRANSPORTS;

/// What every transport accepts, whichever features are built in.
#[derive(Args)]
pub struct LogOptions {
    /// The least serious events to log: off, error, warn, info, or debug.
    #[arg(long, value_name = "LEVEL", default_value = "info", value_parser = level)]
    pub log_level: LevelFilter,
    /// Add the log to this file instead of writing it to standard error.
    #[arg(long, value_name = "PATH")]
    pub log_file: Option<PathBuf>,
}

/// The command line, with one command for each transport that is built in.
pub(crate) fn command(app: &App) -> Command {
    let start = Command::new(app.name())
        .version(app.version())
        .about(app.description())
        .disable_help_subcommand(true)
        .subcommand_required(!TRANSPORTS.is_empty());
    TRANSPORTS.iter().fold(start, |command, transport| {
        let own = LogOptions::augment_args(Command::new(transport.name()));
        let own = app
            .features()
            .fold(transport.options(own), |own, part| part.options(app, own));
        // Last, because clap also takes a description from the comment of each set of options.
        command.subcommand(own.about(transport.about()).long_about(None))
    })
}

fn level(text: &str) -> Result<LevelFilter, String> {
    match text {
        "off" => Ok(LevelFilter::OFF),
        "error" => Ok(LevelFilter::ERROR),
        "warn" => Ok(LevelFilter::WARN),
        "info" => Ok(LevelFilter::INFO),
        "debug" => Ok(LevelFilter::DEBUG),
        _ => Err("use off, error, warn, info, or debug".to_owned()),
    }
}
