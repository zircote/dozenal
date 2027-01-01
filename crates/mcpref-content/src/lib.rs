//! Reads the content that an operator mounts, such as prompts and resources.
//!
//! The content folder holds one folder for each kind. Everything is read once, when the server
//! starts, and nothing is ever written. A symbolic link, a special file, or a hidden file is refused
//! and never read. The caller gets every refusal, with its reason, and decides whether to stop.

mod describe;
mod read;

pub use describe::{encode, mime_type};
pub use read::{File, Reading, Refused, check, read};
