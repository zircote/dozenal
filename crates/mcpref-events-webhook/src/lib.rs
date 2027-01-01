//! Webhooks: the server sends events to an address that the client names.
//!
//! The address is a stranger's word. So the server sends only to the public internet, only after the address
//! has said that it wants the events, and never tells the client what the address answered.
//!
//! Subscriptions are in memory and end after an hour at most, unless the client renews them. A restart loses
//! them, and another copy of the server does not know them.

mod address;
mod identity;
mod line;
mod message;
mod pace;
mod post;
mod secret;
mod store;
mod webhooks;

pub use address::{Trusted, TrustedError};
pub use post::Post;
pub use webhooks::{Limits, NoRandom, Webhooks};
