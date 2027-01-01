//! Joins the HTTP transport to the program.

use std::net::SocketAddr;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_core::Server;
use mcpref_http::{Host, Http, HttpError, Origin, PublicUrl, Settings};
use tokio_util::sync::CancellationToken;

use crate::{NetworkFault, Serving, StartError, Transport};

/// The transport.
pub struct OverHttp;

#[derive(Args)]
struct HttpOptions {
    /// Where to listen: an IP address of this computer and a port.
    #[arg(long, value_name = "ADDRESS", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// The address that clients use, such as `https://mcp.example.com/mcp`. An https address says that a
    /// proxy in front of the server uses HTTPS.
    #[arg(long, value_name = "URL")]
    public_url: Option<PublicUrl>,
    /// Another host that clients may ask for, such as mcp.internal:8080. Repeat it for more.
    #[arg(long, value_name = "HOST")]
    allow_host: Vec<Host>,
    /// A web page that may use the server, such as `https://app.example.com`. Repeat it for more.
    #[arg(long, value_name = "ORIGIN")]
    allow_origin: Vec<Origin>,
    /// Accept that anyone who reaches the server can use it.
    #[arg(long)]
    allow_no_authorization: bool,
    /// Accept that requests cross the network without encryption.
    #[arg(long)]
    allow_plain_http: bool,
}

impl From<HttpOptions> for Settings {
    fn from(options: HttpOptions) -> Self {
        let mut settings = Self::new(options.listen);
        settings.public_url = options.public_url;
        settings.hosts = options.allow_host;
        settings.origins = options.allow_origin;
        settings.allow_no_authorization = options.allow_no_authorization;
        settings.allow_plain_http = options.allow_plain_http;
        settings
    }
}

fn problem(error: HttpError) -> StartError {
    let kind = match error {
        HttpError::NoAuthorization => NetworkFault::NoAuthorization,
        HttpError::NoHttps => NetworkFault::NoHttps,
        _ => NetworkFault::Address,
    };
    StartError::Network {
        kind,
        source: Box::new(error),
    }
}

impl Transport for OverHttp {
    fn name(&self) -> &'static str {
        "http"
    }

    fn about(&self) -> &'static str {
        "Serve many clients over Streamable HTTP"
    }

    fn options(&self, command: Command) -> Command {
        // only: auth
        #[cfg(feature = "auth")]
        let command = super::auth::options(command);
        // end: auth
        HttpOptions::augment_args(command)
    }

    fn is_shared(&self) -> bool {
        true
    }

    fn serve<'a>(
        &'a self,
        options: &'a ArgMatches,
        server: Server,
        stop: CancellationToken,
    ) -> Serving<'a> {
        Box::pin(async {
            let chosen = HttpOptions::from_arg_matches(options).map_err(StartError::parts)?;
            let settings = Settings::from(chosen);
            // only: auth
            #[cfg(feature = "auth")]
            let settings = super::auth::guarded(settings, options)?;
            // end: auth
            // only: server-card
            #[cfg(feature = "server-card")]
            let settings = super::server_card::shown(settings, &server)?;
            // end: server-card
            let http = Http::listen(settings).await.map_err(problem)?;
            http.serve(server, stop).await;
            Ok(())
        })
    }
}
