//! The Events extension: a client hears of what happens in another system.
//!
//! An author describes a type of event, and publishes what happens to its [`Feed`]. The client asks for the
//! news now and then, or keeps a stream open. Both read the same feed. Another crate can add a third way, with a
//! [`Delivery`].

mod author;
mod delivery;
mod event;
pub mod fault;
mod feed;
mod places;
mod provider;
mod registry;
mod stream;

pub use delivery::{Delivery, Subscribing};
pub use event::{Access, Event};
pub use feed::{Batch, Checking, Feed, Place, PublishError, Reader};
pub use provider::{Events, read};
pub use registry::{Registry, RegistryError};

/// A moment, for [`Feed::publish`].
pub use jiff::Timestamp;

/// Lists the modules that hold a project's events, one on each line.
///
/// Each module has a function `register(registry: &mut Registry)`. The macro declares the modules, which
/// are public so that a tool can publish to their feeds, and a function of the same name that calls them all.
#[macro_export]
macro_rules! events {
    ($($module:ident,)*) => {
        $(pub mod $module;)*

        /// Adds every event of this crate.
        #[allow(unused_variables, clippy::missing_const_for_fn, clippy::needless_pass_by_ref_mut)]
        pub fn register(registry: &mut $crate::Registry) {
            $($module::register(registry);)*
        }
    };
}
