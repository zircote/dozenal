//! Keeps the answers of earlier rounds in signed state.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mcpref_core::{AskError, InputProvider, Questions, Round};
use rmcp::ErrorData;
use rmcp::model::{
    ClientCapabilities, ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationCapability,
    FormElicitationCapability, InputRequest, InputRequiredResult, InputResponses,
    RequestStateCodec, SealOptions, UrlElicitationCapability,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How long a user may take for one round.
const LIFETIME: Duration = Duration::from_secs(600);

/// Why a key cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyError {
    /// It is too short to be safe.
    #[error(
        "the key has {length} bytes and needs at least {}",
        SignedInput::SHORTEST_KEY
    )]
    TooShort {
        /// Its length.
        length: usize,
    },
    /// The system gave no random numbers.
    #[error("the system gave no random numbers for a key")]
    NoRandom,
}

/// Lets providers ask the user, and signs what has to come back.
pub struct SignedInput {
    codec: Arc<RequestStateCodec>,
    lifetime: Duration,
}

impl SignedInput {
    /// The fewest bytes that a key may have.
    pub const SHORTEST_KEY: usize = RequestStateCodec::MIN_KEY_LENGTH;

    /// Signs with this key. Copies of a server that share their clients need the same one.
    pub fn new(key: Vec<u8>) -> Result<Self, KeyError> {
        let length = key.len();
        let codec = RequestStateCodec::try_new(key).map_err(|_| KeyError::TooShort { length })?;
        Ok(Self {
            codec: Arc::new(codec),
            lifetime: LIFETIME,
        })
    }

    /// Signs with a new key that nobody else has.
    pub fn with_random_key() -> Result<Self, KeyError> {
        let mut key = vec![0; Self::SHORTEST_KEY];
        getrandom::fill(&mut key).map_err(|_| KeyError::NoRandom)?;
        Self::new(key)
    }

    /// Changes how long a user may take for one round, which is ten minutes otherwise.
    #[must_use]
    pub const fn lifetime(mut self, lifetime: Duration) -> Self {
        self.lifetime = lifetime;
        self
    }
}

/// What travels through the client. It holds only what the client sent or was asked.
#[derive(Serialize, Deserialize)]
struct State {
    asked: BTreeMap<String, String>,
    answers: BTreeMap<String, Answered>,
}

/// An answer, and the question as the user saw it. A tool can ask something else under the same key the
/// next time, and a yes to the one is no yes to the other.
#[derive(Clone, Serialize, Deserialize)]
struct Answered {
    /// Its JSON text. A number that is read from JSON can differ from the one that was written.
    question: String,
    reply: ElicitResult,
}

impl State {
    /// Adds the new answers. One to a question that was not asked is ignored.
    fn with(self, new: InputResponses) -> Result<BTreeMap<String, Answered>, ErrorData> {
        let Self {
            mut asked,
            mut answers,
        } = self;
        for (key, answer) in new {
            let Some(question) = asked.remove(&key) else {
                continue;
            };
            let reply = serde_json::from_value(answer).map_err(|_| {
                ErrorData::invalid_params("an answer in inputResponses is not valid", None)
            })?;
            answers.insert(key, Answered { question, reply });
        }
        Ok(answers)
    }
}

impl InputProvider for SignedInput {
    fn begin(&self, round: Round) -> Result<Arc<dyn Questions>, ErrorData> {
        let mut subject = round.subject;
        // A client may write the same arguments in another order the second time.
        subject.sort_all_objects();
        let subject = subject.to_string().into_bytes();
        let answers = if let Some(state) = &round.state {
            let state: State = self.codec.open_json_with(state, &subject).map_err(|_| {
                let message = "requestState was changed, has expired, or is for another request; \
                               send the request again without it";
                ErrorData::invalid_params(message, None)
            })?;
            state.with(round.responses.unwrap_or_default())?
        } else {
            BTreeMap::new()
        };
        Ok(Arc::new(Asked {
            codec: Arc::clone(&self.codec),
            lifetime: self.lifetime,
            subject,
            capabilities: round.capabilities,
            talk: Mutex::new(Talk {
                answers,
                waiting: BTreeMap::new(),
                seen: BTreeMap::new(),
                used: false,
            }),
        }))
    }
}

struct Asked {
    codec: Arc<RequestStateCodec>,
    lifetime: Duration,
    subject: Vec<u8>,
    capabilities: ClientCapabilities,
    talk: Mutex<Talk>,
}

struct Talk {
    answers: BTreeMap<String, Answered>,
    waiting: BTreeMap<String, ElicitRequestParams>,
    /// Every question of this round, with its JSON text.
    seen: BTreeMap<String, String>,
    used: bool,
}

impl Asked {
    fn talk(&self) -> MutexGuard<'_, Talk> {
        self.talk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The abilities that the questions need and the client did not declare.
    fn lacks<'a>(
        &self,
        questions: impl Iterator<Item = &'a ElicitRequestParams>,
    ) -> Option<ClientCapabilities> {
        let declared = self.capabilities.elicitation.as_ref();
        let mut missing = ElicitationCapability::new();
        for question in questions {
            let is_page = matches!(question, ElicitRequestParams::UrlElicitationParams { .. });
            let shows = |one: &ElicitationCapability| {
                (is_page && one.supports_url()) || (!is_page && one.supports_form())
            };
            match (declared.is_some_and(shows), is_page) {
                (true, _) => {},
                (false, true) => missing.url = Some(UrlElicitationCapability::default()),
                (false, false) => missing.form = Some(FormElicitationCapability::default()),
            }
        }
        let is_missing = missing.form.is_some() || missing.url.is_some();
        is_missing.then(|| {
            let mut all = ClientCapabilities::default();
            all.elicitation = Some(missing);
            all
        })
    }
}

impl Questions for Asked {
    fn ask(
        &self,
        key: &str,
        question: ElicitRequestParams,
        is_valid: &dyn Fn(&ElicitResult) -> bool,
    ) -> Result<ElicitResult, AskError> {
        let mut talk = self.talk();
        let shown = json!(question).to_string();
        let before = talk.seen.insert(key.to_owned(), shown.clone());
        if before.is_some_and(|before| before != shown) {
            let key = key.to_owned();
            return Err(AskError::KeyTwice { key });
        }
        let answer = talk.answers.get(key);
        let answer = answer.filter(|one| one.question == shown && is_valid(&one.reply));
        if let Some(reply) = answer.map(|one| one.reply.clone()) {
            talk.used = true;
            return Ok(reply);
        }
        talk.answers.remove(key);
        talk.waiting.insert(key.to_owned(), question);
        drop(talk);
        Err(AskError::Waiting)
    }

    fn is_waiting(&self) -> bool {
        !self.talk().waiting.is_empty()
    }

    fn was_answered(&self) -> bool {
        self.talk().used
    }

    fn result(&self) -> Result<InputRequiredResult, ErrorData> {
        let talk = self.talk();
        if let Some(missing) = self.lacks(talk.waiting.values()) {
            return Err(ErrorData::missing_required_client_capability(missing));
        }
        let state = State {
            asked: talk
                .waiting
                .iter()
                .map(|(k, v)| (k.clone(), json!(v).to_string()))
                .collect(),
            answers: talk.answers.clone(),
        };
        let options = SealOptions::new()
            .associated_data(&self.subject)
            .ttl(self.lifetime);
        let state = self.codec.seal_json_with(&state, &options);
        let state = state.map_err(|_| ErrorData::internal_error("cannot keep the state", None))?;
        let questions = talk.waiting.iter().map(|(key, question)| {
            let request = ElicitRequest::new(question.clone());
            (key.clone(), InputRequest::Elicitation(request))
        });
        let questions = Some(questions.collect());
        drop(talk);
        Ok(InputRequiredResult::new(questions, Some(state)))
    }
}
