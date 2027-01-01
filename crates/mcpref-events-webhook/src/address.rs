//! Where a client wants the events.

use std::str::FromStr;

use http::Uri;

/// The longest address, in bytes.
const LONGEST: usize = 2048;

/// An address with `https`.
#[derive(Debug, Clone)]
pub struct Address {
    /// As the client wrote it.
    pub text: String,
    pub uri: Uri,
}

impl Address {
    /// `None` if it is not an address with `https`, or if it holds a password.
    pub fn read(text: String) -> Option<Self> {
        let uri: Uri = text.parse().ok()?;
        let authority = uri.authority()?.as_str();
        let good = text.len() <= LONGEST
            && uri.scheme_str() == Some("https")
            && !authority.contains('@')
            && uri.host().is_some_and(|host| !host.is_empty());
        good.then_some(Self { text, uri })
    }

    /// The host, always written in the same way. A dot at the end changes nothing about where it leads.
    pub fn host(&self) -> String {
        let host = self.uri.host().unwrap_or_default();
        host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase()
    }

    /// The host and the port, always written in the same way.
    pub fn place(&self) -> String {
        format!("{}:{}", self.host(), self.uri.port_u16().unwrap_or(443))
    }
}

/// Why an operator's address cannot be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("give only https, a host, and a port if there is one, such as `https://hooks.example.com`")]
pub struct TrustedError;

/// A host that the operator trusts, such as `https://hooks.example.com`. Every address there gets events
/// without being asked first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trusted(String);

impl FromStr for Trusted {
    type Err = TrustedError;

    fn from_str(text: &str) -> Result<Self, TrustedError> {
        let address = Address::read(text.to_owned()).ok_or(TrustedError)?;
        let path = address
            .uri
            .path_and_query()
            .map(http::uri::PathAndQuery::as_str);
        let whole = matches!(path, None | Some("" | "/"));
        whole.then(|| Self(address.place())).ok_or(TrustedError)
    }
}

impl Trusted {
    pub(crate) fn holds(&self, address: &Address) -> bool {
        self.0 == address.place()
    }
}
