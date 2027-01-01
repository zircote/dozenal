//! The Streamable HTTP transport, with health checks.
//!
//! `rmcp` answers the protocol. This crate decides who can reach it: it refuses to open the server to other
//! computers by accident, checks the `Origin` and `Host` of each request, and drops clients that are too
//! slow.

mod address;
mod document;
mod guard;
mod routes;
mod serve;
mod settings;

pub use address::{AddressError, Host, Origin, PublicUrl};
pub use document::Document;
pub use guard::{Checked, Guard, Refusal};
pub use serve::Http;
pub use settings::{HttpError, Settings};
