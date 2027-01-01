//! The questions that a task has for the user.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::mem;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::Poll;

use mcpref_core::{AskError, Questions, Waiting};
use rmcp::ErrorData;
use rmcp::model::{ClientCapabilities, ElicitRequestParams, ElicitResult, InputRequiredResult};
use serde_json::{Value, json};

/// The questions of one [`crate::TaskContext::ask`], and the answers so far.
pub struct Asked {
    capabilities: ClientCapabilities,
    talk: Mutex<Talk>,
}

#[derive(Default)]
struct Talk {
    waiting: BTreeMap<String, ElicitRequestParams>,
    /// Each question of this round, with its JSON text.
    seen: BTreeMap<String, String>,
    /// Each answer, with the question that it was given to.
    answers: BTreeMap<String, (String, ElicitResult)>,
    used: bool,
    /// Why no answer can help.
    fault: Option<AskError>,
    /// A question of this round that the client cannot show.
    hidden: Option<AskError>,
}

impl Asked {
    pub fn new(capabilities: ClientCapabilities) -> Self {
        Self {
            capabilities,
            talk: Mutex::default(),
        }
    }

    fn talk(&self) -> MutexGuard<'_, Talk> {
        self.talk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why it makes no sense to go on, if that is so.
    pub fn fault(&self) -> Option<AskError> {
        self.talk().fault.clone()
    }

    /// Forgets the question of this round that the client cannot show, and gives it.
    pub fn hidden(&self) -> Option<AskError> {
        self.talk().hidden.take()
    }

    /// Ends a round, and gives the questions that have no answer.
    pub fn waiting(&self) -> BTreeMap<String, ElicitRequestParams> {
        let mut talk = self.talk();
        let waiting = mem::take(&mut talk.waiting);
        talk.seen.retain(|key, _| waiting.contains_key(key));
        waiting
    }

    /// Keeps an answer for the next round. One that cannot be read is dropped, so its question is asked again.
    pub fn answer(&self, key: String, reply: Value) {
        let mut talk = self.talk();
        let question = talk.seen.remove(&key);
        if let (Some(question), Ok(reply)) = (question, serde_json::from_value(reply)) {
            talk.answers.insert(key, (question, reply));
        }
    }

    fn shows(&self, question: &ElicitRequestParams) -> bool {
        let can = self.capabilities.elicitation.as_ref();
        let is_page = matches!(question, ElicitRequestParams::UrlElicitationParams { .. });
        can.is_some_and(|can| (is_page && can.supports_url()) || (!is_page && can.supports_form()))
    }
}

impl Questions for Asked {
    fn ask(
        &self,
        key: &str,
        question: ElicitRequestParams,
        is_valid: &dyn Fn(&ElicitResult) -> bool,
    ) -> Result<ElicitResult, AskError> {
        let name = key.to_owned();
        if !self.shows(&question) {
            let error = AskError::NotShown { key: name };
            self.talk().hidden = Some(error.clone());
            return Err(error);
        }
        let shown = json!(question).to_string();
        let mut talk = self.talk();
        let before = talk.seen.insert(name.clone(), shown.clone());
        if before.is_some_and(|before| before != shown) {
            let error = AskError::KeyTwice { key: name };
            talk.fault = Some(error.clone());
            return Err(error);
        }
        let answer = talk.answers.get(key);
        let answer = answer.filter(|(asked, reply)| *asked == shown && is_valid(reply));
        if let Some(reply) = answer.map(|(_, reply)| reply.clone()) {
            talk.used = true;
            return Ok(reply);
        }
        talk.answers.remove(key);
        talk.waiting.insert(name, question);
        drop(talk);
        Err(AskError::Waiting)
    }

    fn is_waiting(&self) -> bool {
        !self.talk().waiting.is_empty()
    }

    fn was_answered(&self) -> bool {
        self.talk().used
    }

    /// Nobody calls this: the questions of a task go to the client with `tasks/get`.
    fn result(&self) -> Result<InputRequiredResult, ErrorData> {
        Err(ErrorData::internal_error(
            "a task asks in another way",
            None,
        ))
    }
}

/// Waits for all of them at once.
pub async fn all<T: Send + Unpin>(waits: Vec<(String, Waiting<'_, T>)>) -> Vec<(String, T)> {
    let mut open: Vec<_> = waits.into_iter().map(Some).collect();
    let mut done = Vec::new();
    poll_fn(|context| {
        for place in &mut open {
            let Some((_, wait)) = place else { continue };
            if let Poll::Ready(value) = wait.as_mut().poll(context) {
                done.extend(place.take().map(|(key, _)| (key, value)));
            }
        }
        if open.iter().any(Option::is_some) {
            return Poll::Pending;
        }
        Poll::Ready(mem::take(&mut done))
    })
    .await
}
