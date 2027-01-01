//! Joins the traces and the metrics to the program.

use std::net::SocketAddr;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_core::ServerBuilder;
use mcpref_core::log::{self, Event};
use mcpref_telemetry::{Collector, Metrics, MetricsError, Telemetry as Signals, Traces};

use crate::{App, Feature, NetworkFault, StartError};

/// Sends signals to whoever runs the platform. Nothing leaves the program until an option says so.
pub struct Telemetry;

#[derive(Args)]
struct TelemetryOptions {
    /// Send a trace of each request to this OpenTelemetry collector, such as `http://127.0.0.1:4318/v1/traces`.
    #[arg(long, value_name = "URL")]
    trace_export: Option<Collector>,
    /// Serve metrics at `/metrics` on this address of this computer, such as 127.0.0.1:9464.
    #[arg(long, value_name = "ADDRESS")]
    metrics: Option<SocketAddr>,
    /// Accept that other computers can read the metrics.
    #[arg(long, requires = "metrics")]
    allow_open_metrics: bool,
}

fn problem(error: MetricsError) -> StartError {
    let kind = match error {
        MetricsError::Open { .. } => NetworkFault::OpenMetrics,
        _ => NetworkFault::Address,
    };
    StartError::Network {
        kind,
        source: Box::new(error),
    }
}

impl Feature for Telemetry {
    fn options(&self, _: &App, command: Command) -> Command {
        TelemetryOptions::augment_args(command)
    }

    fn add(
        &self,
        app: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let chosen = TelemetryOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let metrics = chosen.metrics;
        let open = chosen.allow_open_metrics;
        let metrics = metrics.map(|address| Metrics::listen(address, open, app.name()));
        let metrics = metrics.transpose().map_err(problem)?;
        let traces = chosen.trace_export.map(|collector| {
            let https = super::https::client(options)?;
            Traces::new(&collector, https, app.name(), app.version()).map_err(|error| {
                StartError::Network {
                    kind: NetworkFault::Traces,
                    source: Box::new(error),
                }
            })
        });
        let traces = traces.transpose()?;
        if traces.is_some() || metrics.is_some() {
            let port = metrics.as_ref().map(Metrics::port);
            log::also_to(Box::new(Signals { traces, metrics }))?;
            if let Some(port) = port {
                Event::new("metrics_listening").port(port).info();
            }
        }
        Ok(builder)
    }
}
