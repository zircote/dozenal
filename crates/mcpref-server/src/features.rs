//! What is built in.
//!
//! A feature is two lines for its module and two lines in one of the lists below. Its own file, in
//! `features/`, joins its crate to the server.

use crate::{Feature, Transport};

#[cfg(feature = "http")]
mod http;
#[cfg(feature = "stdio")]
mod stdio;
#[cfg(feature = "tools")]
pub mod tools;

/// The ways that clients can connect.
pub(crate) const TRANSPORTS: &[&dyn Transport] = &[
    #[cfg(feature = "stdio")]
    &stdio::Stdio,
    #[cfg(feature = "http")]
    &http::OverHttp,
];

/// What the server offers.
pub(crate) const FEATURES: &[&dyn Feature] = &[
    #[cfg(feature = "tools")]
    &tools::Tools,
];
