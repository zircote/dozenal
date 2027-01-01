//! Joins the pages of the tools to the program.

use std::sync::Arc;

use clap::ArgMatches;
use mcpref_apps::Pages;
use mcpref_core::ServerBuilder;

use super::tools::registry;
use crate::{App, Feature, StartError};

/// The pages that show the results of tools.
pub struct Apps;

impl Feature for Apps {
    fn add(
        &self,
        app: &App,
        _: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let pages = Arc::new(Pages::new(&registry(app)).map_err(StartError::parts)?);
        Ok(builder.resources(Arc::clone(&pages) as _).extension(pages))
    }
}
