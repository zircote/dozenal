//! Joins the resources to the program.

use std::sync::Arc;

use clap::ArgMatches;
use mcpref_core::ServerBuilder;

use super::content::load;
use crate::{App, Feature, StartError};

/// The files in the folder `resources`.
pub struct Resources;

impl Feature for Resources {
    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let files = load(options, "resources", mcpref_resources::Resources::new)?;
        Ok(builder.resources(Arc::new(files)))
    }
}
