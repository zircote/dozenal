//! Joins the webhooks to the events.

use std::sync::Arc;

use clap::builder::RangedU64ValueParser;
use clap::{ArgMatches, Args, Command, FromArgMatches};
use jiff::Timestamp;
use mcpref_core::ServerBuilder;
use mcpref_events::{Delivery, Events};
use mcpref_events_webhook::{Limits, Trusted};
use mcpref_https::{Outside, is_public};

use crate::{App, Feature, StartError};

/// The options for webhooks. The events themselves call [`joined`].
pub struct Webhooks;

#[derive(Args)]
struct WebhookOptions {
    /// How many webhook subscriptions there may be, from 1 to 10000. One caller can have a tenth of them,
    /// and at least one.
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = 1000,
        value_parser = RangedU64ValueParser::<usize>::new().range(1..=10_000),
    )]
    max_webhooks: usize,
    /// Send events to every address on this host without asking it first, such as
    /// `https://hooks.example.com`. Repeat it for more.
    #[arg(long, value_name = "URL")]
    trust_webhook_host: Vec<Trusted>,
}

impl Feature for Webhooks {
    fn options(&self, _: &App, command: Command) -> Command {
        WebhookOptions::augment_args(command)
    }

    fn add(
        &self,
        _: &App,
        _: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        Ok(builder)
    }
}

/// Adds webhooks to the events, if the settings allow it.
pub fn joined(events: Events, matches: &ArgMatches) -> Result<Events, StartError> {
    Ok(match delivery(matches)? {
        Some(delivery) => events.with_delivery(delivery),
        None => events,
    })
}

/// Webhooks need to know who asks, so there are none without authorization.
pub fn delivery(matches: &ArgMatches) -> Result<Option<Arc<dyn Delivery>>, StartError> {
    if !super::auth::is_on(matches) {
        return Ok(None);
    }
    let options = WebhookOptions::from_arg_matches(matches).map_err(StartError::parts)?;
    let outside = super::https::with_certificates(matches, |more| Outside::new(more, is_public))?;
    let limits = Limits {
        all: options.max_webhooks,
        each: options.max_webhooks.div_ceil(10),
    };
    let trusted = options.trust_webhook_host;
    let webhooks =
        mcpref_events_webhook::Webhooks::new(Arc::new(outside), trusted, limits, Timestamp::now);
    Ok(Some(Arc::new(webhooks.map_err(StartError::parts)?)))
}
