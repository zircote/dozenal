//! Requests to addresses that a stranger chose, such as a webhook.
//!
//! Such an address may point into the operator's own network. So the server looks at where the name leads,
//! each time, and connects to exactly the place that it looked at.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use http::{Request, Uri};
use ureq::config::Config;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Error, Timeout};

use crate::{CertificateError, trusted};

/// How long one answer may take, from the first look at the address to the last byte.
const LONGEST: Duration = Duration::from_secs(5);

/// How much of an answer is read, in bytes.
const MOST_BYTES: u64 = 16 * 1024;

/// Why there is no answer. It says no more, because the stranger may hear of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Nothing answers there, or the server may not go there. The two look the same, so that nobody can
    /// find out what is inside the operator's network.
    Unreachable,
    /// It took too long.
    TimedOut,
    /// There is no safe connection, for example because of the certificate.
    Tls,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// The body. It is empty if it was too long or did not arrive in time.
    pub body: Vec<u8>,
}

/// A client for addresses that a stranger chose. It uses HTTPS only, follows no redirect, uses no proxy,
/// and makes a new connection each time.
#[derive(Debug, Clone)]
pub struct Outside {
    agent: Agent,
    allowed: fn(IpAddr) -> bool,
}

impl Outside {
    /// A client that goes only where `allowed` says yes, which is usually [`is_public`]. It also trusts the
    /// certificates in `more`, which are in PEM form.
    pub fn new(more: Option<&[u8]>, allowed: fn(IpAddr) -> bool) -> Result<Self, CertificateError> {
        let config = Agent::config_builder()
            .tls_config(trusted(more)?)
            .https_only(true)
            // A proxy would look up the name itself, and could end up elsewhere.
            .proxy(None)
            .max_redirects(0)
            .max_idle_connections(0)
            .http_status_as_error(false)
            .timeout_global(Some(LONGEST))
            .build();
        let agent = Agent::with_parts(config, DefaultConnector::default(), Checked::new(allowed));
        Ok(Self { agent, allowed })
    }

    /// Whether the address leads to a place where the server may go now. It blocks.
    pub fn check(&self, address: &Uri) -> Result<(), Fault> {
        let time = NextTimeout {
            after: LONGEST.into(),
            reason: Timeout::Resolve,
            ..NextTimeout::default()
        };
        let found = Checked::new(self.allowed).resolve(address, self.agent.config(), time);
        found.map(|_| ()).map_err(|error| fault(&error))
    }

    /// Sends a request. It blocks.
    pub fn send(&self, request: Request<Vec<u8>>) -> Result<Reply, Fault> {
        let answer = self.agent.run(request).map_err(|error| fault(&error))?;
        let status = answer.status().as_u16();
        let body = answer.into_body().into_with_config().limit(MOST_BYTES);
        let body = body.read_to_vec().unwrap_or_default();
        Ok(Reply { status, body })
    }
}

/// Looks up names, and gives only places where the server may go. The client connects to nothing else.
#[derive(Debug)]
struct Checked {
    names: DefaultResolver,
    allowed: fn(IpAddr) -> bool,
}

impl Checked {
    fn new(allowed: fn(IpAddr) -> bool) -> Self {
        Self {
            names: DefaultResolver::default(),
            allowed,
        }
    }
}

impl Resolver for Checked {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let found = self.names.resolve(uri, config, timeout)?;
        // One bad place among good ones is no accident.
        if found.iter().all(|place| (self.allowed)(place.ip())) {
            Ok(found)
        } else {
            Err(Error::Io(io::ErrorKind::PermissionDenied.into()))
        }
    }
}

fn fault(error: &Error) -> Fault {
    let is_tls = |error: &io::Error| {
        let inner = error.get_ref();
        inner.is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some())
    };
    match error {
        Error::Timeout(_) => Fault::TimedOut,
        Error::Tls(_) | Error::Rustls(_) => Fault::Tls,
        Error::Io(error) if is_tls(error) => Fault::Tls,
        _ => Fault::Unreachable,
    }
}

/// Whether an IP address belongs to the public internet, by the special-purpose registries of IANA. In doubt
/// the answer is no.
pub const fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

const fn is_public_v4(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        // This network, private networks, this computer, and neighbors on the same line.
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 168, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

const fn is_public_v6(ip: Ipv6Addr) -> bool {
    match ip.segments() {
        // An IPv4 address, as a network with only IPv6 writes it.
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
            is_public_v4(Ipv4Addr::new(a, b, c, d))
        },
        // For protocols, examples, and an old way to hold an IPv4 address.
        [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..] => false,
        // Only this part is in use for the public internet.
        [first, ..] => first >= 0x2000 && first <= 0x3fff,
    }
}
