//! How a feature joins the program.

use std::pin::Pin;

use clap::{ArgMatches, Command};
use mcpref_core::{Server, ServerBuilder};
use tokio_util::sync::CancellationToken;

use crate::{App, StartError};

/// Something that the server offers, such as tools or an extension.
pub trait Feature: Sync {
    /// Adds the feature's own options to the command line. `app` gives the name of the project, and
    /// [`App::variable`] the name of an environment variable for an option.
    fn options(&self, _: &App, command: Command) -> Command {
        command
    }

    /// Refuses to start where the transport needs something that the options lack.
    fn check(&self, _: &ArgMatches, _: &dyn Transport) -> Result<(), StartError> {
        Ok(())
    }

    /// Adds the feature to the server. `app` gives the name and the version of the program.
    fn add(
        &self,
        app: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError>;
}

/// A transport at work.
pub type Serving<'a> = Pin<Box<dyn Future<Output = Result<(), StartError>> + 'a>>;

/// A way for clients to connect.
pub trait Transport: Sync {
    /// Its command, such as `stdio`.
    fn name(&self) -> &'static str;

    /// What the help says about it.
    fn about(&self) -> &'static str;

    /// Adds the transport's own options to its command.
    fn options(&self, command: Command) -> Command {
        command
    }

    /// Whether several copies of the program can serve one client in turn, so that they need the same
    /// keys.
    fn is_shared(&self) -> bool {
        false
    }

    /// Whether standard output carries the messages to the client, so that nothing else may go there.
    fn owns_output(&self) -> bool {
        false
    }

    /// Serves until the client leaves or `stop` is cancelled.
    fn serve<'a>(
        &'a self,
        options: &'a ArgMatches,
        server: Server,
        stop: CancellationToken,
    ) -> Serving<'a>;
}
