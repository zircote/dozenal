//! The program: its command line, its settings, and how it starts.

mod app;
mod cli;
mod feature;
pub mod features;
mod place;
mod problem;
mod start;

pub use app::App;
pub use clap::{ArgMatches, Command};
pub use feature::{Feature, Serving, Transport};
pub use mcpref_core::ServerBuilder;
pub use problem::{BadFile, Fix, NetworkFault, Problem, StartError};
