//! Takes connections, and lets the last ones finish.

use std::io;
use std::time::Duration;

use axum::Router;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use mcpref_core::Server;
use mcpref_core::log::Event;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use crate::routes::routes;
use crate::{HttpError, Origin, Settings};

/// How long a client may take to send the headers of a request.
const LONGEST_HEADERS: Duration = Duration::from_secs(30);

/// How long requests may still run once the server is told to stop. Kubernetes ends the program after 30
/// seconds, and the last traces and lines of the log need some of them.
const LAST_REQUESTS: Duration = Duration::from_secs(20);

/// How long to wait when the system has no room for another connection.
const BREATH: Duration = Duration::from_secs(1);

/// A server that listens already.
#[derive(Debug)]
pub struct Http {
    listener: TcpListener,
    settings: Settings,
}

impl Http {
    /// Starts to listen, unless the settings would open the server by accident.
    pub async fn listen(mut settings: Settings) -> Result<Self, HttpError> {
        settings.check()?;
        let address = settings.listen;
        let unusable = |source| HttpError::Address { address, source };
        let listener = TcpListener::bind(address).await.map_err(unusable)?;
        let own = listener.local_addr().map_err(unusable)?;
        if own.ip().to_canonical().is_loopback() {
            settings.origins.push(Origin::of(own));
        }
        Ok(Self { listener, settings })
    }

    /// The port, which the system chooses when the settings say 0.
    pub fn port(&self) -> u16 {
        let address = self.listener.local_addr();
        address.map_or_else(|_| self.settings.listen.port(), |address| address.port())
    }

    /// Serves until `stop` is cancelled. Then it takes no more connections, ends the subscriptions, and
    /// gives the other requests 20 seconds to finish.
    pub async fn serve(self, server: Server, stop: CancellationToken) {
        Event::new("http_listening").port(self.port()).info();
        let ended = CancellationToken::new();
        let closing = server.closing().clone();
        let routes = routes(server, &self.settings, stop.clone(), ended.clone());
        let open = GracefulShutdown::new();
        while let Some(connection) = stop.run_until_cancelled(accept(&self.listener)).await {
            answer(connection, routes.clone(), &open);
        }
        drop(self.listener);
        closing.cancel();
        if tokio::time::timeout(LAST_REQUESTS, open.shutdown())
            .await
            .is_err()
        {
            Event::new("calls_unfinished").warn();
        }
        ended.cancel();
    }
}

/// The next connection. One that fails is not the end of the others.
async fn accept(listener: &TcpListener) -> TcpStream {
    loop {
        match listener.accept().await {
            Ok((connection, _)) => return connection,
            Err(error) if is_of_one_client(&error) => {},
            Err(_) => tokio::time::sleep(BREATH).await,
        }
    }
}

/// Whether a client left before it was taken, which says nothing about the next one.
fn is_of_one_client(error: &io::Error) -> bool {
    use io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset};
    matches!(
        error.kind(),
        ConnectionAborted | ConnectionRefused | ConnectionReset
    )
}

fn answer(connection: TcpStream, routes: Router, open: &GracefulShutdown) {
    // Small messages of a stream are to arrive at once. Without this they are only later.
    let _ = connection.set_nodelay(true);
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(LONGEST_HEADERS)
        .serve_connection(TokioIo::new(connection), TowerToHyperService::new(routes));
    let connection = open.watch(connection);
    tokio::spawn(async move {
        // A client that leaves in the middle is no fault of the server.
        let _ = connection.await;
    });
}
