//! Joins the questions to the user to the program.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_core::ServerBuilder;
use mcpref_input::SignedInput;

use crate::{App, Feature, StartError, Transport};

/// Lets the tools ask the user.
pub struct Input;

#[derive(Args)]
struct InputOptions {
    /// The file with the key that signs what a client keeps while the user answers a question. It
    /// needs at least 32 bytes. Over standard input and output, the server makes a new key
    /// each time it starts if you give none.
    #[arg(long, value_name = "PATH")]
    state_key_file: Option<PathBuf>,
}

impl Feature for Input {
    fn options(&self, _: &App, command: Command) -> Command {
        InputOptions::augment_args(command)
    }

    fn check(&self, options: &ArgMatches, transport: &dyn Transport) -> Result<(), StartError> {
        let options = InputOptions::from_arg_matches(options).map_err(StartError::parts)?;
        if transport.is_shared() && options.state_key_file.is_none() {
            return Err(StartError::NoStateKey);
        }
        Ok(())
    }

    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let options = InputOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let input = match options.state_key_file {
            Some(path) => read(&path)?,
            None => SignedInput::with_random_key().map_err(StartError::parts)?,
        };
        Ok(builder.input(Arc::new(input)))
    }
}

/// Reads the key. An editor may have added the end of the line to a text, so that does not count. Random
/// bytes are no text, and each of them counts.
fn read(path: &Path) -> Result<SignedInput, StartError> {
    let unusable = |reason: String| StartError::Key {
        path: path.to_owned(),
        reason,
    };
    let key = fs::read(path).map_err(|error| unusable(error.to_string()))?;
    let key = std::str::from_utf8(&key).map_or(key.as_slice(), |text| text.trim_end().as_bytes());
    SignedInput::new(key.to_vec()).map_err(|error| unusable(error.to_string()))
}
