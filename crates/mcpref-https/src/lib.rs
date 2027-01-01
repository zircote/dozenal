//! Requests to other systems, over HTTPS.
//!
//! The program holds the root certificates itself, because an empty container has none. The operator can add
//! more from a file.

mod outside;

use std::net::IpAddr;
use std::time::Duration;

use http::{Request, Response, Uri};
use rustls::RootCertStore;
use rustls::pki_types::CertificateDer;
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::tls::{Certificate, PemItem, RootCerts, TlsConfig, parse_pem};
use webpki_root_certs::TLS_SERVER_ROOT_CERTS;

pub use outside::{Fault, Outside, Reply, is_public};

/// How long one answer may take, from the first look at the address to the last byte.
const LONGEST_ANSWER: Duration = Duration::from_secs(10);

/// The longest answer, in bytes.
const MOST_BYTES: u64 = 1024 * 1024;

/// Why a file adds no certificates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CertificateError {
    /// Something in it is not a certificate, or cannot be read as one.
    #[error("it holds something that is not a valid certificate")]
    Invalid,
    /// It has no certificate.
    #[error("it holds no certificate")]
    Missing,
}

/// A client that trusts the certificate authorities that Mozilla trusts, and those that the operator adds.
/// It follows no redirect.
#[derive(Debug, Clone)]
pub struct Https {
    /// For other computers. It uses the proxy that the environment names, if there is one.
    far: Agent,
    /// For this computer. A proxy would take the request elsewhere.
    near: Agent,
}

impl Https {
    /// A client that also trusts the certificates in `more`, which are in PEM form.
    pub fn new(more: Option<&[u8]>) -> Result<Self, CertificateError> {
        let tls = trusted(more)?;
        let config = || {
            Agent::config_builder()
                .tls_config(tls.clone())
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(LONGEST_ANSWER))
        };
        Ok(Self {
            far: config().build().into(),
            near: config().proxy(None).build().into(),
        })
    }

    /// Reads a JSON document from a safe address, or gives `None` if there is none to be had. It blocks.
    pub fn json<T: DeserializeOwned>(&self, url: &str) -> Option<T> {
        if !is_safe(url) {
            return None;
        }
        let answer = self.send(Request::get(url).body(Vec::new()).ok()?)?;
        let is_found = answer.status() == 200;
        is_found.then(|| serde_json::from_slice(answer.body()).ok())?
    }

    /// Sends a request, encrypted or not, as its address says. Gives `None` if there is no answer. It blocks.
    pub fn send(&self, request: Request<Vec<u8>>) -> Option<Response<Vec<u8>>> {
        let is_near = request.uri().host().is_some_and(is_local);
        let agent = if is_near { &self.near } else { &self.far };
        let (head, body) = agent.run(request).ok()?.into_parts();
        let body = body.into_with_config().limit(MOST_BYTES).read_to_vec();
        Some(Response::from_parts(head, body.ok()?))
    }
}

/// Trusts the authorities that Mozilla trusts, and those in `more`.
fn trusted(more: Option<&[u8]>) -> Result<TlsConfig, CertificateError> {
    let known = TLS_SERVER_ROOT_CERTS.iter();
    let mut roots: Vec<_> = known.map(|one| Certificate::from_der(one)).collect();
    if let Some(pem) = more {
        roots.extend(read(pem)?);
    }
    let roots = RootCerts::new_with_certs(&roots);
    Ok(TlsConfig::builder().root_certs(roots).build())
}

fn read(pem: &[u8]) -> Result<Vec<Certificate<'static>>, CertificateError> {
    let mut found = Vec::new();
    for item in parse_pem(pem) {
        match item.map_err(|_| CertificateError::Invalid)? {
            PemItem::Certificate(one) => {
                // The client would leave out one that it cannot read, without a word.
                let form = CertificateDer::from(one.der());
                let mut roots = RootCertStore::empty();
                roots.add(form).map_err(|_| CertificateError::Invalid)?;
                found.push(one);
            },
            _ => return Err(CertificateError::Invalid),
        }
    }
    if found.is_empty() {
        return Err(CertificateError::Missing);
    }
    Ok(found)
}

/// Whether a host always means this computer.
pub fn is_local(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    host.parse::<IpAddr>().map_or_else(
        |_| host.eq_ignore_ascii_case("localhost"),
        |ip| ip.to_canonical().is_loopback(),
    )
}

/// Whether nobody on the way can read or change the answer: it is encrypted, or stays on this computer.
pub fn is_safe(url: &str) -> bool {
    let Ok(uri) = url.parse::<Uri>() else {
        return false;
    };
    match uri.scheme_str() {
        Some("https") => uri.host().is_some_and(|host| !host.is_empty()),
        Some("http") => uri.host().is_some_and(is_local),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_holds_the_authorities_that_mozilla_trusts() {
        let trusts = trusted(None).unwrap();
        let RootCerts::Specific(roots) = trusts.root_certs() else {
            unreachable!("the certificates come from somewhere else");
        };
        assert_eq!(roots.len(), TLS_SERVER_ROOT_CERTS.len());
        assert!(roots.len() > 50, "{}", roots.len());
    }
}
