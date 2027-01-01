//! What can go wrong in this crate.

use mcpref_core::AskError;

/// Why a tool could not do its work. The client and its model read the message, and the log does
/// not hold it.
///
/// Say what was wrong and what to do next, as in `no note 7; list the notes first`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ToolError {
    message: String,
    /// Whether the tool stopped at a question to the user.
    is_waiting: bool,
    /// Whether the client cancelled the task that the tool asked in.
    is_cancelled: bool,
}

impl ToolError {
    /// An error with this message.
    ///
    /// Pass an [`AskError`] on with `?` and do not make a message of it: the question would not reach the
    /// user.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            is_waiting: false,
            is_cancelled: false,
        }
    }

    /// The work of a task stops, because the client cancelled the task instead of giving an answer.
    pub fn cancelled() -> Self {
        Self {
            is_cancelled: true,
            ..Self::new("the task was cancelled")
        }
    }

    pub(crate) const fn is_cancelled(&self) -> bool {
        self.is_cancelled
    }

    /// Whether the tool stopped at a question to the user, and goes on when there is an answer.
    pub const fn is_waiting(&self) -> bool {
        self.is_waiting
    }
}

impl From<AskError> for ToolError {
    fn from(error: AskError) -> Self {
        Self {
            is_waiting: error == AskError::Waiting,
            ..Self::new(error.to_string())
        }
    }
}

/// Why the tools could not be offered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RegistryError {
    /// Two tools have the same name.
    #[error("two tools are named '{name}'; rename one")]
    NameTwice {
        /// The name.
        name: &'static str,
    },
    /// The input type is not a struct with named fields, or it flattens an enum.
    #[error("the input of the tool '{name}' cannot be used: {reason}")]
    Input {
        /// The tool.
        name: &'static str,
        /// What is wrong with it.
        reason: String,
    },
}
