//! Joins the completion to the program.

use std::sync::Arc;

use clap::ArgMatches;
use mcpref_core::ServerBuilder;

use crate::{App, Feature, StartError};

/// Suggestions for the arguments of prompts and templates.
pub struct Completion;

impl Feature for Completion {
    fn add(
        &self,
        _: &App,
        _: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let completion = mcpref_completion::Completion::default();
        Ok(builder.completion(Arc::new(completion)))
    }
}
