//! Joins the token checks to the HTTP transport.

use std::sync::Arc;

use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_auth::{GrantExtension, Issuer, Scope, Tokens};
use mcpref_core::ServerBuilder;
use mcpref_http::Settings;

use crate::{App, Feature, StartError};

#[derive(Args)]
struct AuthOptions {
    /// Let in only callers with a token from this authorization server, such as `https://login.example.com`.
    /// Repeat it for more. Needs --public-url, because tokens are made for that address.
    #[arg(long, value_name = "URL", requires = "public_url")]
    issuer: Vec<Issuer>,
    /// The name of this server in tokens, if it is not the public address.
    #[arg(long, value_name = "TEXT", requires = "issuer")]
    audience: Option<String>,
    /// The scope that every request needs. Without this, any token for this server is enough.
    #[arg(long, value_name = "SCOPE", requires = "issuer")]
    scope: Option<Scope>,
    /// The scope that tools that change something need. It includes the other one.
    #[arg(
        long,
        value_name = "SCOPE",
        requires = "issuer",
        default_value = "mcp:write"
    )]
    write_scope: Scope,
    /// Tell clients that a program can get a token for itself from the issuer, with OAuth Client Credentials.
    #[arg(long, requires = "issuer")]
    client_credentials: bool,
    /// Tell clients that the issuer accepts grants from a company's identity provider, with
    /// Enterprise-Managed Authorization.
    #[arg(long, requires = "issuer")]
    enterprise_managed: bool,
}

/// Lists the extensions that the operator turned on.
pub struct Extensions;

impl Feature for Extensions {
    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        mut builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        for (option, extension) in [
            ("client_credentials", GrantExtension::ClientCredentials),
            ("enterprise_managed", GrantExtension::EnterpriseManaged),
        ] {
            // A transport without authorization does not have the option.
            let given = options.try_get_one::<bool>(option);
            if given.is_ok_and(|given| given == Some(&true)) {
                builder = builder.extension(Arc::new(extension));
            }
        }
        Ok(builder)
    }
}

/// Adds the options to those of the transport.
pub fn options(command: Command) -> Command {
    AuthOptions::augment_args(command)
}

// only: events-webhook
/// Whether every caller has to have a token. A transport without authorization does not have the option.
#[cfg(feature = "events-webhook")]
pub fn is_on(options: &ArgMatches) -> bool {
    let issuers = options.try_get_many::<Issuer>("issuer");
    issuers.is_ok_and(|issuers| issuers.is_some())
}
// end: events-webhook

/// Turns authorization on if there is an issuer.
pub fn guarded(mut settings: Settings, matches: &ArgMatches) -> Result<Settings, StartError> {
    let options = AuthOptions::from_arg_matches(matches).map_err(StartError::parts)?;
    let address = settings.public_url.clone();
    let Some(address) = address.filter(|_| !options.issuer.is_empty()) else {
        return Ok(settings);
    };
    let https = super::https::client(matches)?;
    let rules = mcpref_auth::Settings {
        issuers: options.issuer,
        address,
        audience: options.audience,
        scope: options.scope,
        write_scope: options.write_scope,
    };
    settings.guard = Some(Arc::new(Tokens::new(rules, &https)));
    Ok(settings)
}
