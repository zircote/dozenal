//! How a provider asks the user for something while it answers a request.
//!
//! The server cannot wait for the user. It answers with its questions, and the client sends the request
//! again with the answers. So a provider starts again from the top each time, and gets further.

use std::fmt;
use std::sync::Arc;

use rmcp::ErrorData;
use rmcp::model::{
    ClientCapabilities, ElicitRequestParams, ElicitResult, InputRequiredResult, InputResponses,
};
use serde_json::Value;

/// Why there is no answer yet. A tool passes this on with `?`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AskError {
    /// The question goes to the user, and the request comes again with the answer.
    #[error("the user has to answer a question first")]
    Waiting,
    /// Nothing in this server can ask.
    #[error("this server cannot ask the user; build it with the feature 'input'")]
    Off,
    /// The call has its answer already, and its work goes on as a task.
    #[error("a task cannot ask through its call; ask through the task")]
    InTask,
    /// The client did not say that it can show such a question.
    #[error("the client cannot show the question '{key}'")]
    NotShown {
        /// The question.
        key: String,
    },
    /// Two different questions in one call have the same name.
    #[error("two questions are named '{key}'; give each its own name")]
    KeyTwice {
        /// The name.
        key: String,
    },
    /// The page cannot be opened.
    #[error("the question '{key}' cannot send the user to a page: {reason}")]
    Page {
        /// The question.
        key: String,
        /// What is wrong with the address.
        reason: &'static str,
    },
    /// The type of the answer cannot be shown as a form.
    #[error("the question '{key}' cannot be shown as a form: {reason}")]
    Form {
        /// The question.
        key: String,
        /// What is wrong with it.
        reason: String,
    },
}

/// A request that may need answers from the user, and what the client sent with it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Round {
    /// The method, what it asks for, and who asks. State that was made for another subject is refused.
    pub subject: Value,
    /// What the client can show to the user.
    pub capabilities: ClientCapabilities,
    /// The answers to the questions of the round before.
    pub responses: Option<InputResponses>,
    /// The state that the server gave to the client with those questions. Anyone can have changed it.
    pub state: Option<String>,
}

/// Lets providers ask the user.
pub trait InputProvider: Send + Sync {
    /// Reads what came with a request. It refuses state that this server did not make for the request.
    fn begin(&self, round: Round) -> Result<Arc<dyn Questions>, ErrorData>;
}

/// The questions and answers of one request.
pub trait Questions: Send + Sync {
    /// The user's answer. If there is none, or it was given to a question that is not the same in every
    /// part, or `is_valid` refuses it, the question is kept to be asked, and this gives
    /// [`AskError::Waiting`].
    fn ask(
        &self,
        key: &str,
        question: ElicitRequestParams,
        is_valid: &dyn Fn(&ElicitResult) -> bool,
    ) -> Result<ElicitResult, AskError>;

    /// Whether a question has to go to the user.
    fn is_waiting(&self) -> bool;

    /// Whether the provider has used an answer.
    fn was_answered(&self) -> bool;

    /// What to send to the client, or a refusal if the client cannot show a question.
    fn result(&self) -> Result<InputRequiredResult, ErrorData>;
}

/// Asks the user, if the server can.
#[derive(Clone, Default)]
pub struct UserInput(Option<Arc<dyn Questions>>);

impl fmt::Debug for UserInput {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("UserInput").finish_non_exhaustive()
    }
}

impl UserInput {
    /// Asks through these questions.
    pub fn new(questions: Arc<dyn Questions>) -> Self {
        Self(Some(questions))
    }

    /// Gives the user's answer, or [`AskError::Waiting`] if the question has to be asked first.
    pub fn ask(
        &self,
        key: &str,
        question: ElicitRequestParams,
        is_valid: &dyn Fn(&ElicitResult) -> bool,
    ) -> Result<ElicitResult, AskError> {
        let questions = self.0.as_ref().ok_or(AskError::Off)?;
        questions.ask(key, question, is_valid)
    }

    /// Whether a question has to go to the user.
    pub fn is_waiting(&self) -> bool {
        self.0.as_ref().is_some_and(|one| one.is_waiting())
    }

    /// Whether the provider has used an answer.
    pub fn was_answered(&self) -> bool {
        self.0.as_ref().is_some_and(|one| one.was_answered())
    }

    /// The response that carries the questions to the client.
    pub fn respond<T: From<InputRequiredResult>>(&self) -> Result<T, ErrorData> {
        let nothing = || ErrorData::internal_error("nothing to ask", None);
        let questions = self.0.as_ref().ok_or_else(nothing)?;
        questions.result().map(T::from)
    }
}
