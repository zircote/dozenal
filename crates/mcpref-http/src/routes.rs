//! What the server answers at each path.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_TYPE, HOST, ORIGIN, WWW_AUTHENTICATE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use mcpref_core::log::Event;
use mcpref_core::{Caller, NameHeader, Server, caught};
use rmcp::ServerHandler;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio_util::sync::CancellationToken;
use tower_http::cors::{AllowHeaders, AllowOrigin, CorsLayer};
use tower_http::timeout::RequestBodyTimeoutLayer;

use crate::{Guard, Host, Origin, Refusal, Settings};

/// The path of the protocol.
const ENDPOINT: &str = "/mcp";

/// The path of the Protected Resource Metadata. A client may add the path of the public address to it.
pub const METADATA: &str = "/.well-known/oauth-protected-resource";

/// How long a client may take to send the next part of a request.
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// All paths. `stopping` is cancelled when the server is about to stop, and `ended` when nothing may go on.
pub fn routes(
    server: Server,
    settings: &Settings,
    stopping: CancellationToken,
    ended: CancellationToken,
) -> Router {
    let origins: Arc<[Origin]> = settings.origins.clone().into();
    let hosts = settings.allowed_hosts();
    let hosts: Arc<[Host]> = hosts.iter().filter_map(|host| host.parse().ok()).collect();
    let check_host = from_fn_with_state(hosts, check_host);
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_stateless_protocol_metadata_required(true)
        .with_json_response(true)
        .with_allowed_hosts(settings.allowed_hosts())
        .with_cancellation_token(ended);
    let door = Door {
        guard: settings.guard.clone(),
        server: server.clone(),
    };
    let server = server
        .with_callers(|request| {
            let parts = request.get::<Parts>()?;
            parts.extensions.get::<Caller>().cloned()
        })
        .with_names(|request| Some(name(&request.get::<Parts>()?.headers)));
    let service = StreamableHttpService::new(
        move || Ok(server.connection()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    let ready = move || std::future::ready(readiness(&stopping));
    let protocol = Router::new()
        .route_service(ENDPOINT, service)
        .layer(from_fn(refuse_old_clients))
        .layer(from_fn_with_state(door, check_caller));
    let metadata = settings.guard.as_deref().map(Guard::metadata);
    let metadata = metadata.map_or_else(Router::new, public);
    let documents = settings.documents.iter().cloned();
    let documents = documents.fold(Router::new(), |all, one| {
        all.route(one.path, one.route().layer(check_host.clone()))
    });
    protocol
        .merge(metadata)
        // Named, because a router that is merged later would replace the usual answer, and its checks.
        .fallback(|| std::future::ready(StatusCode::NOT_FOUND))
        .layer(RequestBodyTimeoutLayer::new(LONGEST_PAUSE))
        .layer(web_pages(Arc::clone(&origins)))
        .layer(check_host)
        // Whoever runs the server calls these by its address, so they do not check the host.
        .route("/livez", get(|| std::future::ready(StatusCode::OK)))
        .route("/readyz", get(ready))
        .layer(from_fn_with_state(origins, check_origin))
        // Any web page may read these.
        .merge(documents)
        .layer(from_fn(log_refusals))
}

/// The name in a header, which can also be in Base64.
fn name(headers: &HeaderMap) -> NameHeader {
    let mut sent = headers.get_all("mcp-name").iter();
    let Some(header) = sent.next() else {
        return NameHeader::Missing;
    };
    let text = header.to_str().ok().filter(|_| sent.next().is_none());
    let name = text.and_then(|text| {
        let coded = text.strip_prefix("=?base64?");
        match coded.and_then(|text| text.strip_suffix("?=")) {
            Some(coded) => String::from_utf8(BASE64_STANDARD.decode(coded).ok()?).ok(),
            None => Some(text.to_owned()),
        }
    });
    name.map_or(NameHeader::Unreadable, NameHeader::Is)
}

fn readiness(stopping: &CancellationToken) -> StatusCode {
    if stopping.is_cancelled() {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    }
}

/// The paths of a document that anyone may read.
fn public(document: String) -> Router {
    let document: Arc<str> = document.into();
    let answer = get(move || {
        let text = document.to_string();
        std::future::ready(([(CONTENT_TYPE, "application/json")], text))
    });
    Router::new()
        .route(METADATA, answer.clone())
        .route(&format!("{METADATA}/{{*path}}"), answer)
}

/// Where a request for the protocol comes in.
#[derive(Clone)]
struct Door {
    guard: Option<Arc<dyn Guard>>,
    server: Server,
}

impl Door {
    /// Whether a request may change something. The headers say what it asks for, and `rmcp` refuses a request
    /// whose body says something else. A tool that is not known to only read counts as one that writes.
    fn writes(&self, headers: &HeaderMap) -> bool {
        let tool = if let NameHeader::Is(name) = name(headers) {
            self.server.get_tool(&name)
        } else {
            // `rmcp` refuses such a request. Until then, its first name counts.
            let first = headers.get("mcp-name").and_then(|name| name.to_str().ok());
            first.and_then(|name| self.server.get_tool(name))
        };
        let hints = tool.and_then(|tool| tool.annotations);
        let only_reads = hints.and_then(|hints| hints.read_only_hint) == Some(true);
        let is_call = headers
            .get("mcp-method")
            .is_some_and(|method| method == "tools/call");
        is_call && !only_reads
    }

    /// Whether a request answers a question of a task that may change something. The task keeps this to its
    /// owner, so the caller has to be known first.
    async fn replies(&self, headers: &HeaderMap, caller: &Caller) -> bool {
        let is_reply = headers
            .get("mcp-method")
            .is_some_and(|name| name == "tasks/update");
        let id = headers.get("mcp-name").and_then(|id| id.to_str().ok());
        match id {
            // `rmcp` also takes an ID in Base64, which no ID needs. Such a reply counts as one that writes.
            Some(id) if is_reply => {
                id.starts_with("=?") || self.server.task_writes(id, caller).await
            },
            _ => is_reply,
        }
    }

    async fn check(&self, guard: &dyn Guard, headers: &HeaderMap) -> Result<Caller, Refusal> {
        let caller = guard.check(headers, self.writes(headers)).await?;
        if self.replies(headers, &caller).await {
            return guard.check(headers, true).await;
        }
        Ok(caller)
    }
}

/// Lets a request in once the guard knows who sent it. No feature gets the token, because
/// [`mcpref_core::CallContext`] holds no headers.
async fn check_caller(State(door): State<Door>, mut request: Request, next: Next) -> Response {
    if let Some(guard) = &door.guard {
        // This runs code of the features, which can panic.
        match caught(door.check(guard.as_ref(), request.headers())).await {
            None => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            Some(Ok(caller)) => request.extensions_mut().insert(caller),
            Some(Err(refusal)) => {
                let challenge = refusal.challenge.map(|value| (WWW_AUTHENTICATE, value));
                let headers = HeaderMap::from_iter(challenge);
                return (refusal.status, headers).into_response();
            },
        };
    }
    next.run(request).await
}

fn is_allowed(origins: &[Origin], header: &HeaderValue) -> bool {
    let origin = header.to_str().ok().and_then(|text| text.parse().ok());
    origin.is_some_and(|origin| origins.contains(&origin))
}

/// Tells a browser which pages may read the answers. `check_origin` has refused every other page already.
fn web_pages(origins: Arc<[Origin]>) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |header, _| {
            is_allowed(&origins, header)
        }))
        .allow_methods([Method::GET, Method::POST])
        // The protocol lets a tool name headers of its own.
        .allow_headers(AllowHeaders::mirror_request())
        .expose_headers([WWW_AUTHENTICATE])
}

/// Refuses a request from a web page that is not allowed, whatever it asks for. The check in `rmcp` stays off,
/// because it covers only the path of the protocol.
async fn check_origin(
    State(origins): State<Arc<[Origin]>>,
    request: Request,
    next: Next,
) -> Response {
    let mut sent = request.headers().get_all(ORIGIN).iter();
    if sent.all(|header| is_allowed(&origins, header)) {
        next.run(request).await
    } else {
        (StatusCode::FORBIDDEN, "this origin is not allowed").into_response()
    }
}

/// Refuses a request for a host that this server does not have. Otherwise a web page could give its own name
/// the address of this computer, and read the answers. `rmcp` checks only the path of the protocol.
async fn check_host(State(hosts): State<Arc<[Host]>>, request: Request, next: Next) -> Response {
    let mut sent = request.headers().get_all(HOST).iter().map(|header| {
        let text = header.to_str().ok()?;
        text.parse::<Host>().ok()
    });
    let known = |host: &Host| hosts.iter().any(|allowed| host.is_covered_by(allowed));
    match (sent.next(), sent.next()) {
        (Some(Some(host)), None) if known(&host) => next.run(request).await,
        (None, _) => (StatusCode::BAD_REQUEST, "the request names no host").into_response(),
        _ => (StatusCode::FORBIDDEN, "this host is not allowed").into_response(),
    }
}

/// Gives the refusal of `initialize` the status that the specification asks for. `rmcp` sends it with 200.
/// Every other request that gets this far names its method in a header, or was refused for that.
async fn refuse_old_clients(request: Request, next: Next) -> Response {
    let method = request.headers().get("mcp-method");
    let is_old = method.is_none_or(|method| method == "initialize");
    let mut response = next.run(request).await;
    if is_old && response.status() == StatusCode::OK {
        *response.status_mut() = StatusCode::BAD_REQUEST;
    }
    response
}

/// Logs each refusal. Most never reach the server behind it, so nothing else would show them.
async fn log_refusals(request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    let status = response.status();
    if status.is_client_error() || status.is_server_error() {
        Event::new("http_refused").status(status.as_u16()).info();
    }
    response
}
