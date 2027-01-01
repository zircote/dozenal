//! The standard input and output transport.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io;
use std::pin::Pin;
use std::time::Duration;

use mcpref_core::log::Event;
use mcpref_core::{PROTOCOL_VERSION, Server};
use rmcp::ErrorData;
use rmcp::model::{
    ClientJsonRpcMessage, ClientNotification, ClientRequest, ConstString, ErrorCode,
    PingRequestMethod, RequestId, ServerJsonRpcMessage,
};
use rmcp::service::{QuitReason, RoleServer, ServerInitializeError, serve_server_with_ct};
use rmcp::transport::Transport;
use rmcp::transport::async_rw::AsyncRwTransport;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// How long calls may still run after the input ended. Without a limit, a call that hangs would keep
/// the program running after its client has gone.
const LONGEST_WAIT: Duration = Duration::from_secs(600);

/// Why the connection failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StdioError {
    /// The client sent something that is not MCP, or the connection broke.
    #[error("the connection failed before the first request")]
    Connection,
    /// The server stopped because of a fault.
    #[error("the server stopped because of a fault")]
    Stopped,
}

/// Serves one client over standard input and output, until the input ends or `stop` is cancelled.
/// Calls that are running when the input ends are finished first, if that takes at most ten minutes.
pub async fn serve(server: Server, stop: CancellationToken) -> Result<(), StdioError> {
    serve_on(server, tokio::io::stdin(), tokio::io::stdout(), stop).await
}

/// The same over any two streams.
pub async fn serve_on<R, W>(
    server: Server,
    read: R,
    write: W,
    stop: CancellationToken,
) -> Result<(), StdioError>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let server = server.connection();
    let (closing, ended) = (server.closing().clone(), CancellationToken::new());
    let serving = serve_until(server, read, write, ended.clone());
    // The subscriptions hear of the end before `rmcp` does, so that they can say goodbye.
    let stopping = async {
        stop.cancelled().await;
        closing.cancel();
        ended.cancel();
        std::future::pending().await
    };
    tokio::select! {
        done = serving => done,
        never = stopping => never,
    }
}

async fn serve_until<R, W>(
    server: Server,
    read: R,
    write: W,
    ended: CancellationToken,
) -> Result<(), StdioError>
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let transport = Current {
        closing: server.closing().clone(),
        inner: AsyncRwTransport::new(read, write),
        refusal: None,
        open: watch::Sender::default(),
        latest: None,
    };
    let running = match serve_server_with_ct(server, transport, ended).await {
        Ok(running) => running,
        Err(ServerInitializeError::ConnectionClosed(_) | ServerInitializeError::Cancelled) => {
            return Ok(());
        },
        Err(_) => return Err(StdioError::Connection),
    };
    match running.waiting().await {
        Ok(QuitReason::Closed | QuitReason::Cancelled) => Ok(()),
        _ => Err(StdioError::Stopped),
    }
}

type Sending = Pin<Box<dyn Future<Output = Result<(), io::Error>> + Send>>;

/// Refuses the requests of older protocol versions itself. `rmcp` would answer an early `ping`, and
/// would close the connection after an `initialize`, so that the client could not try again.
///
/// It also holds back the end of the input until every request has its answer or ten minutes have passed, because `rmcp` stops the
/// calls that still run five seconds after it.
struct Current<T> {
    inner: T,
    /// A refusal that is being sent. It is kept here because `receive` can be dropped at any time.
    refusal: Option<Sending>,
    /// The requests that have no answer yet.
    open: watch::Sender<HashSet<RequestId>>,
    /// Once the input has ended, when to stop waiting for answers. It is kept here because `receive` can
    /// be dropped and called again, which must not start the time again.
    latest: Option<Instant>,
    /// Tells the subscriptions to end.
    closing: CancellationToken,
}

fn close(open: &watch::Sender<HashSet<RequestId>>, id: Option<&RequestId>) {
    if let Some(id) = id {
        open.send_modify(|open| drop(open.take(id)));
    }
}

async fn all_answered(mut open: watch::Receiver<HashSet<RequestId>>, latest: Instant) {
    let answered = open.wait_for(HashSet::is_empty);
    if tokio::time::timeout_at(latest, answered).await.is_err() {
        Event::new("calls_unfinished").warn();
    }
}

impl<T> Current<T> {
    /// Follows which requests are open. A client expects no answer to a request that it cancelled. A
    /// subscription has no end of its own, so it does not hold back the end of the input.
    fn note(&self, message: &ClientJsonRpcMessage) {
        match message {
            ClientJsonRpcMessage::Request(request)
                if !matches!(
                    request.request,
                    ClientRequest::SubscriptionsListenRequest(_)
                ) =>
            {
                self.open.send_modify(|open| {
                    open.insert(request.id.clone());
                });
            },
            ClientJsonRpcMessage::Notification(sent) => {
                if let ClientNotification::CancelledNotification(cancelled) = &sent.notification {
                    close(&self.open, cancelled.params.request_id.as_ref());
                }
            },
            _ => {},
        }
    }
}

impl<T> Transport<RoleServer> for Current<T>
where
    T: Transport<RoleServer, Error = io::Error>,
{
    type Error = io::Error;

    fn name() -> Cow<'static, str> {
        "stdio".into()
    }

    fn send(
        &mut self,
        message: ServerJsonRpcMessage,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let answered = match &message {
            ServerJsonRpcMessage::Response(response) => Some(response.id.clone()),
            ServerJsonRpcMessage::Error(error) => error.id.clone(),
            _ => None,
        };
        let open = self.open.clone();
        let sending = self.inner.send(message);
        async move {
            let sent = sending.await;
            close(&open, answered.as_ref());
            sent
        }
    }

    async fn receive(&mut self) -> Option<ClientJsonRpcMessage> {
        loop {
            if let Some(sending) = &mut self.refusal {
                let sent = sending.await;
                self.refusal = None;
                sent.ok()?;
            }
            if let Some(latest) = self.latest {
                all_answered(self.open.subscribe(), latest).await;
                return None;
            }
            let Some(message) = self.inner.receive().await else {
                self.closing.cancel();
                self.latest = Some(Instant::now() + LONGEST_WAIT);
                continue;
            };
            let Some(refusal) = refuse(&message) else {
                self.note(&message);
                return Some(message);
            };
            self.refusal = Some(Box::pin(self.inner.send(refusal)));
        }
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.inner.close().await
    }
}

fn refuse(message: &ClientJsonRpcMessage) -> Option<ServerJsonRpcMessage> {
    let ClientJsonRpcMessage::Request(request) = message else {
        return None;
    };
    let (method, error) = match &request.request {
        ClientRequest::InitializeRequest(old) => (
            "initialize",
            ErrorData::unsupported_protocol_version(
                old.params.protocol_version.clone(),
                &[PROTOCOL_VERSION],
            ),
        ),
        ClientRequest::PingRequest(_) => (
            PingRequestMethod::VALUE,
            ErrorData::new(ErrorCode::METHOD_NOT_FOUND, PingRequestMethod::VALUE, None),
        ),
        _ => return None,
    };
    Event::new("request_refused").method(method).info();
    Some(ServerJsonRpcMessage::error(error, Some(request.id.clone())))
}
