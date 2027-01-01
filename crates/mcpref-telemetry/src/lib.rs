//! Traces for OpenTelemetry, and an endpoint for metrics.
//!
//! Both are made from the events of the log, which hold only numbers and texts that are fixed in the program.
//! So neither can hold a request's private text. Each is off until it is given to [`Telemetry`].

mod metrics;
mod traces;

use mcpref_core::log::{Event, Signals};

pub use metrics::{Metrics, MetricsError};
pub use traces::{Collector, TraceError, Traces};

/// The signals that the operator turned on.
#[derive(Default)]
pub struct Telemetry {
    /// Sends traces.
    pub traces: Option<Traces>,
    /// Counts, for whoever asks.
    pub metrics: Option<Metrics>,
}

impl Signals for Telemetry {
    fn event(&self, event: &Event) {
        if let Some(traces) = &self.traces {
            traces.event(event);
        }
        if let Some(metrics) = &self.metrics {
            metrics.event(event);
        }
    }

    fn finish(&self) {
        if let Some(traces) = &self.traces {
            traces.finish();
        }
    }
}
