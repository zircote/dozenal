//! Joins the events to the program.

use std::sync::Arc;

use clap::builder::RangedU64ValueParser;
use clap::{ArgMatches, Args, Command, FromArgMatches};
use jiff::Timestamp;
use mcpref_core::ServerBuilder;
use mcpref_events::Registry;

use crate::{App, Feature, StartError};

/// Tells clients what happens in other systems.
pub struct Events;

#[derive(Args)]
struct EventOptions {
    /// How many streams of events may be open at once, from 1 to 1024.
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = 64,
        value_parser = RangedU64ValueParser::<usize>::new().range(1..=1024),
    )]
    max_event_streams: usize,
}

impl Feature for Events {
    fn options(&self, _: &App, command: Command) -> Command {
        EventOptions::augment_args(command)
    }

    fn add(
        &self,
        app: &App,
        matches: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let options = EventOptions::from_arg_matches(matches).map_err(StartError::parts)?;
        let mut registry = Registry::new();
        for register in &app.events {
            register(&mut registry);
        }
        let events = registry.offer(options.max_event_streams, Timestamp::now);
        let events = events.map_err(StartError::parts)?;
        // only: events-webhook
        #[cfg(feature = "events-webhook")]
        let events = super::events_webhook::joined(events, matches)?;
        // end: events-webhook
        Ok(builder.extension(Arc::new(events)))
    }
}
