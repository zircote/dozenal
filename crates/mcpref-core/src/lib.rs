//! Shared types, provider traits, and safety rules for the server.
//!
//! A feature implements a provider trait. [`ServerBuilder`] joins the providers into one
//! [`Server`], which answers `-32601` for everything that no provider covers.

pub mod audit;
mod change;
mod context;
mod error;
mod identity;
mod input;
pub mod log;
mod page;
mod panic;
mod provider;
mod server;
mod task;
mod trace;

pub use change::{Change, Changes, Listener, SubscriptionProvider};
pub use context::{CallContext, Caller, NameHeader, Notices, Progress};
pub use error::{AuditError, BuildError, IdentityError, LogError};
pub use identity::Identity;
pub use input::{AskError, InputProvider, Questions, Round, UserInput};
pub use page::{Page, page};
pub use panic::caught;
pub use provider::{
    Answer, CompletionProvider, ExtensionProvider, PromptProvider, ResourceProvider, SkillProvider,
    ToolProvider,
};
pub use server::{Server, ServerBuilder};
pub use task::{Background, Job, JobContext, JobEnd, StartJob, TaskControl, TaskProvider, Waiting};
pub use trace::TraceParent;

/// The one protocol revision that the server supports.
pub const PROTOCOL_VERSION: rmcp::model::ProtocolVersion =
    rmcp::model::ProtocolVersion::V_2026_07_28;
