//! Reads OCI artifacts that an operator names, such as a layout folder with prompts and resources.
//!
//! An artifact is named by its digest. Every byte is hashed and compared with that digest before it
//! is used, and nothing is ever written to a layout. The crate reads in user space and never mounts.

mod digest;
mod domains;
mod error;
#[cfg(feature = "fetch")]
mod fetch;
mod layout;
mod limits;
mod map;
mod mount;
mod runtime;
mod signature;
mod tree;

pub use digest::Digest;
pub use domains::{Domain, Domains, Make, Served};
pub use error::OciError;
#[cfg(feature = "fetch")]
pub use fetch::{Fetch, Fetched};
pub use layout::{Artifact, Layer, read};
pub use limits::Limits;
pub use map::{Mapped, Part, map};
pub use mount::{Kind, Mount, Mounts, Written};
pub use runtime::{MountRequest, Mounted, Runtime, Sources, UnmountRequest};
pub use signature::Key;
pub use tree::{Tree, tree};
