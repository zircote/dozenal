//! Metrics, in the format of Prometheus.

use std::io;
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::header::{CONTENT_TYPE, HOST};
use axum::http::uri::Authority;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hyper::server::conn::http1;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use mcpref_core::log::Event;
use mcpref_https::is_local;
use prometheus_client::encoding::EncodeLabelSet;
use prometheus_client::encoding::text::encode;
use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::histogram::Histogram;
use prometheus_client::registry::Registry;
use tokio::sync::Semaphore;

/// What the answer is.
const FORMAT: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";

/// How long one connection may take. A client that is slow cannot keep others out for longer.
const LONGEST: Duration = Duration::from_secs(10);

/// How many clients may ask at once.
const MOST_CLIENTS: usize = 16;

/// The upper ends of the groups that times are counted in, in seconds.
const TIMES: [f64; 12] = [
    0.001, 0.005, 0.025, 0.1, 0.25, 0.5, 1.0, 2.5, 10.0, 30.0, 120.0, 600.0,
];

/// Why the metrics cannot be served.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MetricsError {
    /// Others could read them.
    #[error("other computers could read the metrics at '{address}'")]
    Open {
        /// Where the operator told it to listen.
        address: SocketAddr,
    },
    /// The address cannot be used.
    #[error("cannot serve the metrics at '{address}': {source}")]
    Address {
        /// The address.
        address: SocketAddr,
        /// The cause.
        source: io::Error,
    },
}

/// The labels. Each value is fixed in the program, so there are only so many, and none is private.
#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct Method {
    method: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct MethodEnd {
    method: &'static str,
    outcome: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct Tool {
    tool: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct ToolEnd {
    tool: &'static str,
    outcome: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct Other {
    event: &'static str,
    subject: &'static str,
    status: u32,
}

type Times<L> = Family<L, Histogram, fn() -> Histogram>;

/// Counts what happens, and answers whoever asks at `/metrics`.
pub struct Metrics {
    port: u16,
    requests: Family<MethodEnd, Counter>,
    request_times: Times<Method>,
    calls: Family<ToolEnd, Counter>,
    call_times: Times<Tool>,
    tasks: Family<ToolEnd, Counter>,
    others: Family<Other, Counter>,
}

fn times() -> Histogram {
    Histogram::new(TIMES)
}

impl Metrics {
    /// Starts to serve the metrics, on a thread of its own. It listens only on this computer, unless
    /// `allow_open` accepts that others can read them. The name of each metric starts with `prefix` and `_`.
    /// A character of `prefix` that a metric's name cannot hold becomes `_`.
    pub fn listen(
        address: SocketAddr,
        allow_open: bool,
        prefix: &str,
    ) -> Result<Self, MetricsError> {
        if !address.ip().to_canonical().is_loopback() && !allow_open {
            return Err(MetricsError::Open { address });
        }
        let unusable = |source| MetricsError::Address { address, source };
        let listener = TcpListener::bind(address).map_err(unusable)?;
        listener.set_nonblocking(true).map_err(unusable)?;
        let port = listener.local_addr().map_err(unusable)?.port();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(unusable)?;

        let mut registry = Registry::with_prefix(safe(prefix));
        let metrics = Self::register(&mut registry, port);
        let state = Shown {
            registry: Arc::new(registry),
            is_local: address.ip().to_canonical().is_loopback(),
        };
        let routes = Router::new().route("/metrics", get(show)).with_state(state);
        std::thread::Builder::new()
            .name("metrics".to_owned())
            .spawn(move || runtime.block_on(serve(listener, routes)))
            .map_err(unusable)?;
        Ok(metrics)
    }

    /// The port, which the system chooses when the address says 0.
    pub const fn port(&self) -> u16 {
        self.port
    }

    fn register(registry: &mut Registry, port: u16) -> Self {
        let metrics = Self {
            port,
            requests: Family::default(),
            request_times: Family::new_with_constructor(times),
            calls: Family::default(),
            call_times: Family::new_with_constructor(times),
            tasks: Family::default(),
            others: Family::default(),
        };
        registry.register(
            "requests",
            "Requests that were answered",
            metrics.requests.clone(),
        );
        registry.register(
            "request_duration_seconds",
            "How long requests took",
            metrics.request_times.clone(),
        );
        registry.register(
            "tool_calls",
            "Tool calls that were answered",
            metrics.calls.clone(),
        );
        registry.register(
            "tool_call_duration_seconds",
            "How long tool calls took",
            metrics.call_times.clone(),
        );
        registry.register("tasks", "Tasks that ended", metrics.tasks.clone());
        registry.register(
            "events",
            "Every other event of the log",
            metrics.others.clone(),
        );
        metrics
    }

    pub(crate) fn event(&self, event: &Event) {
        let outcome = event.outcome.unwrap_or_default();
        let seconds = event.duration.unwrap_or_default().as_secs_f64();
        match (event.name, event.method, event.subject) {
            ("request_finished", Some(method), _) => {
                let labels = MethodEnd { method, outcome };
                self.requests.get_or_create(&labels).inc();
                let times = self.request_times.get_or_create(&Method { method });
                times.observe(seconds);
            },
            ("tool_finished", _, Some(tool)) => {
                self.calls.get_or_create(&ToolEnd { tool, outcome }).inc();
                let times = self.call_times.get_or_create(&Tool { tool });
                times.observe(seconds);
            },
            ("task_finished", _, Some(tool)) => {
                self.tasks.get_or_create(&ToolEnd { tool, outcome }).inc();
            },
            (name, _, subject) => {
                let labels = Other {
                    event: name,
                    subject: subject.unwrap_or_default(),
                    status: event.status.unwrap_or_default().into(),
                };
                self.others.get_or_create(&labels).inc();
            },
        }
    }
}

/// The prefix, as the start of a metric's name: letters, digits, and `_`, and no digit first.
fn safe(prefix: &str) -> String {
    let keep = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    let name: String = prefix.chars().map(keep).collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{name}")
    } else {
        name
    }
}

#[derive(Clone)]
struct Shown {
    registry: Arc<Registry>,
    is_local: bool,
}

async fn show(State(shown): State<Shown>, headers: HeaderMap) -> Response {
    // A web page could reach a local address under a name of its own.
    if shown.is_local
        && !headers
            .get(HOST)
            .is_some_and(|host| is_here(host.as_bytes()))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut text = String::new();
    match encode(&mut text, &shown.registry) {
        Ok(()) => ([(CONTENT_TYPE, FORMAT)], text).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn is_here(host: &[u8]) -> bool {
    let host = Authority::try_from(host);
    host.is_ok_and(|host| is_local(host.host()))
}

async fn serve(listener: TcpListener, routes: Router) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let free = Arc::new(Semaphore::new(MOST_CLIENTS));
    while let Ok(place) = Arc::clone(&free).acquire_owned().await {
        let Ok((connection, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let service = TowerToHyperService::new(routes.clone());
        let connection = http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(connection), service);
        tokio::spawn(async move {
            // A client that leaves, or is too slow, is no fault of the server.
            let _ = tokio::time::timeout(LONGEST, connection).await;
            drop(place);
        });
    }
}

#[cfg(test)]
mod tests {
    use mcpref_core::log::Outcome;

    use super::*;

    /// What the metrics show after one task ended, with this prefix.
    fn shown(prefix: &str) -> String {
        let mut registry = Registry::with_prefix(safe(prefix));
        let metrics = Metrics::register(&mut registry, 0);
        let event = Event::new("task_finished").subject("test_work");
        metrics.event(&event.outcome(Outcome::TimedOut));
        let mut text = String::new();
        encode(&mut text, &registry).unwrap();
        text
    }

    #[test]
    fn a_task_that_ended_is_counted_with_its_outcome() {
        let text = shown("mcpref");
        let line = r#"mcpref_tasks_total{tool="test_work",outcome="timed_out"} 1"#;
        assert!(text.contains(line), "{text}");
        assert!(text.contains("# TYPE mcpref_tasks counter\n"), "{text}");
    }

    #[test]
    fn each_name_starts_with_the_prefix() {
        let text = shown("trail-notes");
        let line = r#"trail_notes_tasks_total{tool="test_work",outcome="timed_out"} 1"#;
        assert!(text.contains(line), "{text}");
        assert!(!text.contains("mcpref"), "{text}");
    }

    #[test]
    fn a_prefix_that_no_metric_could_have_is_made_safe() {
        assert_eq!(safe("trail-notes"), "trail_notes");
        assert_eq!(safe("9 lives!"), "_9_lives_");
        assert_eq!(safe(""), "_");
        assert_eq!(safe("é"), "_");
    }
}
