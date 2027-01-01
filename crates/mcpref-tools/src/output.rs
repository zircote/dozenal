//! What a tool may return.

use std::sync::Arc;

use rmcp::handler::server::common::schema_for_output;
use rmcp::model::{
    CallToolResult, ContentBlock, JsonObject, MetaObject, Resource, ResourceContents,
};
use schemars::JsonSchema;
use serde::Serialize;

use crate::{Ended, ToolError};

/// A resource that belongs to a tool, such as the page that shows its result.
#[derive(Debug, Clone, PartialEq)]
pub struct Linked {
    /// What the list says about the tool, such as the link itself.
    pub meta: MetaObject,
    /// What the list says about the resource.
    pub resource: Resource,
    /// The resource.
    pub contents: ResourceContents,
}

/// A result that the server can send.
pub trait Output: Sized + Send + 'static {
    /// The schema of the structured part, if there is one.
    fn schema() -> Option<Arc<JsonObject>> {
        None
    }

    /// The resource that goes with the tool, if there is one. A type that holds another output passes it on.
    fn linked() -> Option<Linked> {
        None
    }

    /// Whether it is always a task. A client that takes no tasks is then refused before the tool runs.
    const IS_TASK: bool = false;

    /// Makes the protocol's result.
    fn into_result(self) -> Result<CallToolResult, ToolError>;

    /// Gives the result, or the work that is left for a task.
    fn into_end(self) -> Result<Ended, ToolError> {
        self.into_result().map(Ended::Done)
    }
}

/// Plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text(pub String);

impl Output for Text {
    fn into_result(self) -> Result<CallToolResult, ToolError> {
        Ok(CallToolResult::success(vec![ContentBlock::text(self.0)]))
    }
}

/// Data with a schema. The same JSON is also sent as text, for clients that read only text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structured<T>(pub T);

impl<T: Serialize + JsonSchema + Send + 'static> Output for Structured<T> {
    fn schema() -> Option<Arc<JsonObject>> {
        Some(schema_for_output::<T>())
    }

    fn into_result(self) -> Result<CallToolResult, ToolError> {
        serde_json::to_value(self.0)
            .map(CallToolResult::structured)
            .map_err(|_| ToolError::new("the result cannot be written as JSON"))
    }
}
