//! The certificates for requests to other systems, which several features make.

use std::path::{Path, PathBuf};

use clap::{ArgMatches, Args, Command, FromArgMatches};
use mcpref_core::ServerBuilder;
use mcpref_https::{CertificateError, Https};

use crate::{App, Feature, StartError};

/// The option for the certificates. Each feature that makes requests gets its client from [`client`].
pub struct Certificates;

#[derive(Args)]
struct HttpsOptions {
    /// Also trust the certificate authorities in this PEM file, for systems inside a company.
    #[arg(long, value_name = "PATH")]
    ca_file: Option<PathBuf>,
}

impl Feature for Certificates {
    fn options(&self, _: &App, command: Command) -> Command {
        HttpsOptions::augment_args(command)
    }

    /// Refuses a bad file even if nothing uses it yet.
    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        client(options).map(|_| builder)
    }
}

/// A client that trusts what the operator trusts.
pub fn client(options: &ArgMatches) -> Result<Https, StartError> {
    with_certificates(options, Https::new)
}

/// Gives the operator's certificates to a client.
pub fn with_certificates<T>(
    options: &ArgMatches,
    make: impl FnOnce(Option<&[u8]>) -> Result<T, CertificateError>,
) -> Result<T, StartError> {
    let options = HttpsOptions::from_arg_matches(options).map_err(StartError::parts)?;
    let path = options.ca_file.as_deref();
    let more = path
        .map(|path| std::fs::read(path).map_err(|error| StartError::certificates(path, &error)));
    let more = more.transpose()?;
    make(more.as_deref())
        .map_err(|error| StartError::certificates(path.unwrap_or_else(|| Path::new("")), &error))
}
