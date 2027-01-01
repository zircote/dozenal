//! The folder with the content, which several features read.

use std::path::PathBuf;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_content::{File, Reading, Refused};
use mcpref_core::ServerBuilder;
use mcpref_core::log::Event;

use super::KINDS;
use crate::{App, BadFile, Feature, StartError};

/// The options for the folder. Each feature that reads files loads its own part with [`load`].
pub struct Content;

#[derive(Args)]
struct ContentOptions {
    /// Serve the files in this folder. They are read once, when the server starts.
    #[arg(long, value_name = "FOLDER")]
    content: Option<PathBuf>,
    /// Start without the files that cannot be served, instead of stopping.
    #[arg(long, requires = "content")]
    skip_bad_content: bool,
}

impl Feature for Content {
    fn options(&self, _: &App, command: Command) -> Command {
        ContentOptions::augment_args(command)
    }

    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let options = ContentOptions::from_arg_matches(options).map_err(StartError::parts)?;
        if let Some(folder) = &options.content {
            let refused = mcpref_content::check(folder, KINDS);
            // The option is for bad files. Without its folder, the server would have no content at all.
            let no_folder = refused.iter().any(|file| file.path == ".");
            options.settle("content", refused, no_folder)?;
        }
        Ok(builder)
    }
}

impl ContentOptions {
    /// Stops for what was refused, or goes on without it.
    fn settle(
        &self,
        kind: &'static str,
        refused: Vec<Refused>,
        always_stop: bool,
    ) -> Result<(), StartError> {
        if refused.is_empty() {
            return Ok(());
        }
        if self.skip_bad_content && !always_stop {
            let count = u64::try_from(refused.len()).unwrap_or(u64::MAX);
            Event::new("content_skipped")
                .subject(kind)
                .count(count)
                .warn();
            return Ok(());
        }
        let bad = |file: Refused| BadFile {
            path: file.path,
            reason: file.reason,
        };
        Err(StartError::Content {
            folder: self.content.clone().unwrap_or_default(),
            files: refused.into_iter().map(bad).collect(),
        })
    }
}

/// Reads one kind of content, and gives it to the feature that serves it. The feature can refuse
/// files too.
pub fn load<T>(
    options: &ArgMatches,
    kind: &'static str,
    serve: impl FnOnce(&str, Vec<File>) -> (T, Vec<Refused>),
) -> Result<T, StartError> {
    load_all(options, kind, |kind, reading| {
        serve(kind, reading.files.clone())
    })
}

/// Like [`load`], for a feature that also has to know what could not be read.
pub fn load_all<T>(
    options: &ArgMatches,
    kind: &'static str,
    serve: impl FnOnce(&str, &Reading) -> (T, Vec<Refused>),
) -> Result<T, StartError> {
    let options = ContentOptions::from_arg_matches(options).map_err(StartError::parts)?;
    let reading = options
        .content
        .as_deref()
        .map_or_else(Default::default, |folder| {
            mcpref_content::read(folder, kind)
        });
    let (served, more) = serve(kind, &reading);
    let mut refused = reading.refused;
    refused.extend(more);
    options.settle(kind, refused, false)?;
    Ok(served)
}
