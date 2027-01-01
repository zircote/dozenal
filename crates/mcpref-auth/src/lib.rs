//! Checks the access token of each request over HTTP.
//!
//! The server only accepts tokens; it never gives any out. A token has to be a signed JSON Web Token that a
//! configured issuer made for this server, and that has not expired. This crate never passes a token on and
//! never logs one.

mod extension;
mod keys;
mod settings;
mod token;

pub use extension::GrantExtension;
pub use settings::{AuthError, Issuer, Scope, Settings};
pub use token::Tokens;
