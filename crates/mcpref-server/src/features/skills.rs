//! Joins the skills to the program.

use std::sync::Arc;

use clap::ArgMatches;
use mcpref_core::ServerBuilder;

use super::content::load_all;
use crate::{App, Feature, StartError};

/// The folders in the folder `skills`.
pub struct Skills;

impl Feature for Skills {
    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let skills = load_all(options, "skills", |kind, reading| {
            mcpref_skills::Skills::new(kind, &reading.files, &reading.refused)
        })?;
        let skills = Arc::new(skills);
        Ok(builder.resources(Arc::clone(&skills) as _).skills(skills))
    }
}
