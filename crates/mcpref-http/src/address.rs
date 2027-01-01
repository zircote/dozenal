//! Names and addresses that clients use for this server, checked when they are read.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use axum::http::Uri;
use axum::http::uri::Authority;

use crate::routes::METADATA;

/// Why a name or an address cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AddressError {
    /// It is not a host.
    #[error("use a host such as mcp.example.com, with or without a port")]
    Host,
    /// It is not an origin.
    #[error("use an origin such as https://app.example.com, with no path")]
    Origin,
    /// It is not an address on the web.
    #[error(
        "use an address such as https://mcp.example.com/mcp, with 'https' in small letters and no user, query, \
         fragment, or braces"
    )]
    Url,
    /// It has no HTTPS.
    #[error("use https, because the address is not on this computer")]
    PlainHttp,
}

/// Whether a host always means this computer.
fn is_local(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);
    host.parse::<IpAddr>().map_or_else(
        |_| host.eq_ignore_ascii_case("localhost"),
        |ip| ip.to_canonical().is_loopback(),
    )
}

/// The host and port, without a user name.
fn authority(text: &str) -> Option<Authority> {
    let authority: Authority = text.parse().ok()?;
    // A `*` and other marks are allowed in an address, but no host has such a name.
    let known = |c: char| c.is_ascii_alphanumeric() || "-_.:[]".contains(c);
    let whole = !authority.host().is_empty() && text.chars().all(known);
    // A port that is empty or too large is read as no port, which would allow every port.
    let port = authority.as_str().len() == authority.host().len() || authority.port().is_some();
    (whole && port).then_some(authority)
}

/// A host that clients may ask for. Without a port, every port is allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host(Authority);

impl Host {
    pub(crate) fn is_local(&self) -> bool {
        is_local(self.0.host())
    }
}

impl FromStr for Host {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        authority(text).map(Self).ok_or(AddressError::Host)
    }
}

impl Host {
    /// Whether a request for this host is allowed by the other one.
    pub(crate) fn is_covered_by(&self, allowed: &Self) -> bool {
        let same = self.0.host().eq_ignore_ascii_case(allowed.0.host());
        same && (allowed.0.port().is_none() || self.0.port_u16() == allowed.0.port_u16())
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The origin of a web page that may use this server. It always has a port, so that two ways to write
/// the same origin are equal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin(String);

impl Origin {
    /// The origin of pages that come from this address itself. A page of another program cannot have it,
    /// because only one program can listen there.
    pub(crate) fn of(address: SocketAddr) -> Self {
        Self(format!("http://{address}"))
    }
}

impl FromStr for Origin {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        let read = || {
            let (scheme, rest) = text.split_once("://")?;
            let scheme = scheme.to_ascii_lowercase();
            let usual = match scheme.as_str() {
                "http" => 80,
                "https" => 443,
                _ => return None,
            };
            let authority = authority(rest)?;
            let port = authority.port_u16().unwrap_or(usual);
            let host = authority.host().to_ascii_lowercase();
            Some(Self(format!("{scheme}://{host}:{port}")))
        };
        read().ok_or(AddressError::Origin)
    }
}

/// The address at which clients reach the server, such as `https://mcp.example.com/mcp`. It is `https`,
/// except on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl {
    /// As the operator wrote it, because clients and tokens repeat it to the letter.
    text: String,
    uri: Uri,
}

impl PublicUrl {
    /// The address, as the operator wrote it.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The address of a path below this one, such as `/server-card`.
    pub fn below(&self, path: &str) -> String {
        format!("{}{path}", self.text.trim_end_matches('/'))
    }

    /// The address of a path at the root of the same host.
    pub fn at_root(&self, path: &str) -> String {
        let scheme = self.uri.scheme_str().unwrap_or("https");
        let host = self.uri.authority().map_or("", Authority::as_str);
        format!("{scheme}://{host}{path}")
    }

    /// Where a client finds the Protected Resource Metadata of a server at this address.
    pub fn metadata(&self) -> String {
        let path = self.uri.path().trim_end_matches('/');
        self.at_root(&format!("{METADATA}{path}"))
    }

    /// The host that clients ask for. Without the usual port, because clients leave that out.
    pub(crate) fn host(&self) -> Option<Host> {
        let whole = self.uri.authority()?;
        let usual = if self.is_https() { 443 } else { 80 };
        if whole.port_u16() == Some(usual) {
            return whole.host().parse().ok();
        }
        Some(Host(whole.clone()))
    }

    pub(crate) fn is_https(&self) -> bool {
        self.uri.scheme_str() == Some("https")
    }
}

impl FromStr for PublicUrl {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        let uri: Uri = text.parse().map_err(|_| AddressError::Url)?;
        let host = uri.authority().and_then(|whole| authority(whole.as_str()));
        // A fragment is dropped without a word when an address is read, and a server card would take a part
        // in braces for something to fill in.
        let host = host.filter(|_| !text.contains(['?', '#', '"', '\\', '{', '}']));
        // Clients compare this text, and the schema of a server card knows only the usual way to write it.
        let usual = text.starts_with("http://") || text.starts_with("https://");
        let host = host.filter(|_| usual);
        let host = host.ok_or(AddressError::Url)?;
        let text = text.to_owned();
        match uri.scheme_str() {
            Some("https") => Ok(Self { text, uri }),
            Some("http") if is_local(host.host()) => Ok(Self { text, uri }),
            Some("http") => Err(AddressError::PlainHttp),
            _ => Err(AddressError::Url),
        }
    }
}

impl fmt::Display for PublicUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.text.fmt(f)
    }
}
