//! What is built in. A few files in `features/` also ask which Cargo features are on, where one joins another.
//!
//! A feature is two lines for its module and two lines in one of the lists below. Its own file, in
//! `features/`, joins its crate to the server.

use crate::{Feature, Transport};

#[cfg(feature = "apps")]
mod apps;
#[cfg(feature = "auth")]
pub mod auth;
#[cfg(feature = "completion")]
mod completion;
#[cfg(feature = "content")]
pub mod content;
#[cfg(feature = "content-oci")]
mod content_oci;
#[cfg(feature = "events")]
mod events;
#[cfg(feature = "events-webhook")]
pub mod events_webhook;
#[cfg(feature = "http")]
mod http;
#[cfg(feature = "https")]
mod https;
#[cfg(feature = "input")]
mod input;
#[cfg(feature = "prompts")]
mod prompts;
#[cfg(feature = "resources")]
mod resources;
#[cfg(feature = "server-card")]
mod server_card;
#[cfg(feature = "skills")]
mod skills;
#[cfg(feature = "stdio")]
mod stdio;
#[cfg(feature = "subscriptions")]
mod subscriptions;
#[cfg(feature = "tasks")]
mod tasks;
#[cfg(feature = "telemetry")]
mod telemetry;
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
    // only: telemetry
    // Before the others, so that it counts what they report.
    // end: telemetry
    #[cfg(feature = "telemetry")]
    &telemetry::Telemetry,
    #[cfg(feature = "https")]
    &https::Certificates,
    #[cfg(feature = "content")]
    &content::Content,
    #[cfg(feature = "tools")]
    &tools::Tools,
    #[cfg(feature = "resources")]
    &resources::Resources,
    #[cfg(feature = "prompts")]
    &prompts::Prompts,
    #[cfg(feature = "skills")]
    &skills::Skills,
    #[cfg(feature = "completion")]
    &completion::Completion,
    #[cfg(feature = "input")]
    &input::Input,
    #[cfg(feature = "tasks")]
    &tasks::Tasks,
    #[cfg(feature = "apps")]
    &apps::Apps,
    #[cfg(feature = "subscriptions")]
    &subscriptions::Subscriptions,
    #[cfg(feature = "events")]
    &events::Events,
    #[cfg(feature = "events-webhook")]
    &events_webhook::Webhooks,
    #[cfg(feature = "auth")]
    &auth::Extensions,
    #[cfg(feature = "content-oci")]
    &content_oci::Artifacts,
];

/// The folders that the content folder may have, one for each kind of content.
#[cfg(feature = "content")]
const KINDS: &[&str] = &[
    #[cfg(feature = "prompts")]
    "prompts",
    #[cfg(feature = "resources")]
    "resources",
    #[cfg(feature = "skills")]
    "skills",
];

/// The crates of the template that hold tools. The project's own come from [`App::tools`](crate::App::tools).
#[cfg(feature = "tools")]
const TOOLS: &[fn(&mut mcpref_tools::Registry)] = &[
    #[cfg(feature = "example")]
    mcpref_example::register,
];
