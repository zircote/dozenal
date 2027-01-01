//! Joins the subscriptions to the program.

use std::sync::Arc;

use clap::ArgMatches;
use mcpref_core::ServerBuilder;

use crate::{App, Feature, StartError};

/// Tells clients what changed.
pub struct Subscriptions;

impl Feature for Subscriptions {
    fn add(
        &self,
        _: &App,
        _: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let subscriptions = mcpref_subscriptions::Subscriptions::default();
        Ok(builder.subscriptions(Arc::new(subscriptions)))
    }
}
