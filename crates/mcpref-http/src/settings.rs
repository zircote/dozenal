//! What the operator decides, and which decisions are refused.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use crate::{Document, Guard, Host, Origin, PublicUrl};

/// Why the server cannot be reached over HTTP.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HttpError {
    /// Anyone who reaches the server could use it.
    #[error("other computers could use this server without authorization")]
    NoAuthorization,
    /// Requests would cross a network in clear text.
    #[error("nothing says that a proxy in front of this server uses HTTPS")]
    NoHttps,
    /// The address cannot be used.
    #[error("cannot listen on {address}: {source}")]
    Address {
        /// The address.
        address: SocketAddr,
        /// The cause.
        source: io::Error,
    },
}

/// What the operator decides.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Where to listen.
    pub listen: SocketAddr,
    /// The address that clients use, if it is another one. Its host is allowed.
    pub public_url: Option<PublicUrl>,
    /// More hosts that a client may ask for. This computer's own names are always allowed.
    pub hosts: Vec<Host>,
    /// The web pages that may use the server. Every other one is refused, except a page that comes from the
    /// local address of the server itself.
    pub origins: Vec<Origin>,
    /// Decides who may use the server. Without one, everyone who reaches it may.
    pub guard: Option<Arc<dyn Guard>>,
    /// What anyone may read without a token, from any web page.
    pub documents: Vec<Document>,
    /// Accepts that anyone who reaches the server may use it.
    pub allow_no_authorization: bool,
    /// Accepts that nothing encrypts the requests.
    pub allow_plain_http: bool,
}

impl Settings {
    /// Settings for clients on this computer only.
    pub const fn new(listen: SocketAddr) -> Self {
        Self {
            listen,
            public_url: None,
            hosts: Vec::new(),
            origins: Vec::new(),
            guard: None,
            documents: Vec::new(),
            allow_no_authorization: false,
            allow_plain_http: false,
        }
    }

    /// Whether other computers can reach the server. A proxy on this computer can pass requests on to a
    /// local address, so a name that is not this computer's counts too.
    fn is_open(&self) -> bool {
        let public = self.public_url.as_ref().and_then(PublicUrl::host);
        let mut names = self.hosts.iter().chain(&public);
        !self.listen.ip().to_canonical().is_loopback() || names.any(|host| !host.is_local())
    }

    pub(crate) fn check(&self) -> Result<(), HttpError> {
        if !self.is_open() {
            return Ok(());
        }
        if self.guard.is_none() && !self.allow_no_authorization {
            return Err(HttpError::NoAuthorization);
        }
        // The server has no HTTPS of its own, so such an address can only be that of a proxy.
        let https = self.public_url.as_ref().is_some_and(PublicUrl::is_https);
        if !https && !self.allow_plain_http {
            return Err(HttpError::NoHttps);
        }
        Ok(())
    }

    /// Every host that a client may ask for.
    pub(crate) fn allowed_hosts(&self) -> Vec<String> {
        let public = self.public_url.as_ref().and_then(PublicUrl::host);
        let own = ["localhost", "127.0.0.1", "[::1]"].map(str::to_owned);
        let more = self.hosts.iter().chain(&public).map(ToString::to_string);
        // Such as 127.0.0.2.
        let ip = self.listen.ip();
        let here = ip.to_canonical().is_loopback().then(|| match ip {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("[{ip}]"),
        });
        own.into_iter().chain(here).chain(more).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn the_server_answers_at_the_local_address_it_was_given() {
        for (listen, host, is_local) in [
            ("127.0.0.2:80", "127.0.0.2", true),
            ("[::ffff:127.0.0.1]:80", "[::ffff:127.0.0.1]", true),
            ("192.0.2.1:80", "192.0.2.1", false),
        ] {
            let settings = Settings::new(listen.parse().unwrap());
            assert_eq!(settings.check().is_ok(), is_local, "{listen}");
            let mut allowed = settings.allowed_hosts().into_iter();
            assert_eq!(allowed.any(|one| one == host), is_local, "{listen}");
        }
    }
}
