//! How another crate decides who may use the server.

use std::fmt::Debug;
use std::pin::Pin;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use mcpref_core::Caller;

/// Why a request is refused, as HTTP says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The status, such as 401.
    pub status: StatusCode,
    /// What the client has to do to be let in: the header `WWW-Authenticate`.
    pub challenge: Option<HeaderValue>,
}

/// An answer that is ready later.
pub type Checked<'a> = Pin<Box<dyn Future<Output = Result<Caller, Refusal>> + Send + 'a>>;

/// Decides who may use the server. It sees each request for the protocol before anything else does.
pub trait Guard: Debug + Send + Sync {
    /// Says who the caller is, or why it may not go on. `writes` is false only for a request that is known
    /// to change nothing.
    ///
    /// A request can come here twice: a reply to a task first without `writes`, to find the caller, and then
    /// with it, if the task may change something. So do not refuse the same credentials the second time.
    fn check<'a>(&'a self, headers: &'a HeaderMap, writes: bool) -> Checked<'a>;

    /// The Protected Resource Metadata, in JSON. Anyone may read it.
    fn metadata(&self) -> String;
}
