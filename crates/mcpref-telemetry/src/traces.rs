//! Traces: one span for each request.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use axum::http::{Request, Response, Uri};
use bytes::Bytes;
use mcpref_core::TraceParent;
use mcpref_core::log::{Event, Outcome};
use mcpref_https::{Https, is_safe};
use opentelemetry::trace::{
    Span, SpanContext, SpanId, SpanKind, Status, TraceContextExt, TraceFlags, TraceId, TraceState,
    Tracer, TracerProvider,
};
use opentelemetry::{Context, KeyValue};
use opentelemetry_http::{HttpClient, HttpError};
use opentelemetry_otlp::{Protocol, SpanExporter, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::trace::{Sampler, SdkTracer, SdkTracerProvider};

/// How long the last spans may take when the program ends. Kubernetes waits 30 seconds, and the last requests
/// and calls can take 21 of them.
const LAST_SPANS: Duration = Duration::from_secs(3);

/// Where the exporter finds headers, which can hold a credential.
const HEADERS: [&str; 2] = [
    "OTEL_EXPORTER_OTLP_HEADERS",
    "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
];

/// How many tools to remember. A request that is dropped never asks for its own.
const MOST_TOOLS: usize = 1024;

/// Why traces cannot be sent.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TraceError {
    /// The address is not one of a collector.
    #[error("give the whole address of the collector, such as http://127.0.0.1:4318/v1/traces")]
    Address,
    /// A credential would cross the network in the open.
    #[error("the headers for the collector would cross the network without encryption")]
    Exposed,
    /// The exporter does not start.
    #[error("cannot send traces: {source}")]
    Exporter {
        /// The cause.
        source: opentelemetry_otlp::ExporterBuildError,
    },
}

/// The address that traces go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collector(String);

impl FromStr for Collector {
    type Err = TraceError;

    fn from_str(text: &str) -> Result<Self, TraceError> {
        let uri = text.parse::<Uri>().map_err(|_| TraceError::Address)?;
        let has_host = uri.host().is_some_and(|host| !host.is_empty());
        let is_web = matches!(uri.scheme_str(), Some("http" | "https"));
        // Without the path, the collector would answer 404 to every trace.
        if has_host && is_web && uri.path() != "/" && !text.contains('@') {
            Ok(Self(text.to_owned()))
        } else {
            Err(TraceError::Address)
        }
    }
}

/// A tool, and how its work ended. A tool that fails still answers its request.
struct Called {
    tool: &'static str,
    outcome: Option<&'static str>,
}

/// Sends the spans in the background, in batches.
pub struct Traces {
    provider: SdkTracerProvider,
    tracer: SdkTracer,
    /// What each request called. It is known before the request is finished.
    tools: Mutex<BTreeMap<u64, Called>>,
}

impl Traces {
    /// Starts to send to the collector, in the name of this server.
    pub fn new(
        collector: &Collector,
        https: Https,
        name: &'static str,
        version: &'static str,
    ) -> Result<Self, TraceError> {
        let has_headers = HEADERS
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
        if has_headers && !is_safe(&collector.0) {
            return Err(TraceError::Exposed);
        }
        let exporter = SpanExporter::builder()
            .with_http()
            .with_http_client(Client(https))
            .with_endpoint(&collector.0)
            .with_protocol(Protocol::HttpBinary)
            .build()
            .map_err(|source| TraceError::Exporter { source })?;
        // Only these two, because the usual ones come from the environment.
        let about = [
            KeyValue::new("service.name", name),
            KeyValue::new("service.version", version),
        ];
        let provider = SdkTracerProvider::builder()
            .with_batch_exporter(exporter)
            .with_sampler(Sampler::AlwaysOn)
            .with_resource(Resource::builder_empty().with_attributes(about).build())
            .build();
        Ok(Self {
            tracer: provider.tracer("mcpref"),
            provider,
            tools: Mutex::default(),
        })
    }

    pub(crate) fn event(&self, event: &Event) {
        let Some(request) = event.request else {
            return;
        };
        let mut tools = self.tools.lock().unwrap_or_else(PoisonError::into_inner);
        match (event.name, event.subject) {
            ("tool_finished", Some(tool)) => {
                let outcome = event.outcome;
                tools.insert(request, Called { tool, outcome });
                if tools.len() > MOST_TOOLS {
                    tools.pop_first();
                }
            },
            ("request_finished", _) => {
                let called = tools.remove(&request);
                drop(tools);
                self.span(event, called.as_ref());
            },
            _ => {},
        }
    }

    /// Adds the span of a request that just ended.
    fn span(&self, event: &Event, called: Option<&Called>) {
        let tool = called.map(|called| called.tool);
        let method = event.method.unwrap_or("unknown");
        let name = tool.map_or_else(|| method.to_owned(), |tool| format!("{method} {tool}"));
        let mut about = vec![KeyValue::new("mcp.method.name", method)];
        about.extend(tool.map(|tool| KeyValue::new("gen_ai.tool.name", tool)));
        let end = SystemTime::now();
        let start = end - event.duration.unwrap_or_default();
        let parent = event.trace.map(context).unwrap_or_default();
        let mut span = self
            .tracer
            .span_builder(name)
            .with_kind(SpanKind::Server)
            .with_start_time(start)
            .with_attributes(about)
            .start_with_context(&self.tracer, &parent);
        let outcomes = [event.outcome, called.and_then(|called| called.outcome)];
        if let Some(outcome) = failure(outcomes) {
            span.set_attribute(KeyValue::new("error.type", outcome));
            span.set_status(Status::error(outcome));
        }
        span.end_with_timestamp(end);
    }

    pub(crate) fn finish(&self) {
        // Spans that cannot be sent are lost. The client has already written that to the log.
        let _ = self.provider.shutdown_with_timeout(LAST_SPANS);
    }
}

/// The step of the client that a span belongs to.
fn context(from: TraceParent) -> Context {
    let span = SpanContext::new(
        TraceId::from(from.trace),
        SpanId::from(from.span),
        TraceFlags::SAMPLED,
        true,
        TraceState::NONE,
    );
    Context::new().with_remote_span_context(span)
}

/// Sends the batches with the certificates of this program. The exporter calls it from its own thread, so it
/// may block.
#[derive(Debug)]
struct Client(Https);

#[async_trait]
impl HttpClient for Client {
    async fn send_bytes(&self, request: Request<Bytes>) -> Result<Response<Bytes>, HttpError> {
        let answer = self.0.send(request.map(Vec::from));
        let is_taken = answer
            .as_ref()
            .is_some_and(|answer| answer.status().is_success());
        if !is_taken {
            Event::new("traces_lost").warn();
        }
        let answer = answer.ok_or("the collector does not answer")?;
        Ok(answer.map(Bytes::from))
    }
}

/// The first of these that is a failure. A question to the user is none, and nor is work that goes on.
fn failure(outcomes: [Option<&'static str>; 2]) -> Option<&'static str> {
    let fine = [Outcome::Ok, Outcome::InputRequired, Outcome::Task].map(Outcome::as_str);
    let mut given = outcomes.into_iter().flatten();
    given.find(|one| !fine.contains(one))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_that_goes_on_as_a_task_is_no_failure() {
        for (called, want) in [
            ("ok", None),
            ("task", None),
            ("timed_out", Some("timed_out")),
        ] {
            assert_eq!(failure([Some("ok"), Some(called)]), want);
        }
    }
}
