//! Suggests values for the arguments of prompts and the names in templates.
//!
//! The values come from the features that own the prompts and templates. This crate chooses which ones
//! fit what a person has typed, puts the best first, and limits how often a client can ask.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mcpref_core::{CallContext, Caller, CompletionProvider};
use rmcp::ErrorData;
use rmcp::model::{CompletionInfo, ErrorCode};

/// How many times one verified caller can ask in each second, and all others together. A person types more
/// slowly than this.
const MOST_PER_SECOND: u32 = 50;

/// The code for a request that came too soon, from the range that JSON-RPC leaves to servers.
const TOO_MANY: ErrorCode = ErrorCode(-32000);

/// Finds the values that fit.
#[derive(Debug, Default)]
pub struct Completion {
    second: Mutex<Second>,
}

/// How often each caller asked in the present second. Those that are not verified count as one, because a client
/// can claim another name each time.
#[derive(Debug, Default)]
struct Second {
    began: Option<Instant>,
    asked: HashMap<Option<String>, u32>,
}

impl Second {
    /// Counts a request, and says whether it is within the limit.
    fn allows(&mut self, caller: &Caller, now: Instant) -> bool {
        let over = |began| now.duration_since(began) >= Duration::from_secs(1);
        if self.began.is_none_or(over) {
            self.began = Some(now);
            // The counts live for one second, so they cannot grow without end.
            self.asked.clear();
        }
        let name = caller.is_verified().then(|| caller.name().to_owned());
        let count = self.asked.entry(name).or_default();
        *count = count.saturating_add(1);
        *count <= MOST_PER_SECOND
    }
}

impl CompletionProvider for Completion {
    fn check(&self, context: &CallContext) -> Result<(), ErrorData> {
        let mut second = self.second.lock().unwrap_or_else(PoisonError::into_inner);
        let allowed = second.allows(&context.caller, Instant::now());
        drop(second);
        if allowed {
            return Ok(());
        }
        let message = "too many completion requests; wait a second";
        Err(ErrorData::new(TOO_MANY, message, None))
    }

    fn complete(
        &self,
        typed: &str,
        values: Vec<String>,
        _: &CallContext,
    ) -> Result<CompletionInfo, ErrorData> {
        let mut found = fitting(typed, values);
        let total = u32::try_from(found.len()).ok();
        let more = found.len() > CompletionInfo::MAX_VALUES;
        found.truncate(CompletionInfo::MAX_VALUES);
        CompletionInfo::with_pagination(found, total, more)
            .map_err(|reason| ErrorData::internal_error(reason, None))
    }
}

/// The values that contain the text, in any case. Those that start with it come first, then those
/// where a word starts with it, and then the rest. Within each group, the order stays.
fn fitting(typed: &str, values: Vec<String>) -> Vec<String> {
    let typed = typed.to_lowercase();
    let mut ranked: Vec<(u8, String)> = values
        .into_iter()
        .filter_map(|value| rank(&typed, &value.to_lowercase()).map(|rank| (rank, value)))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, value)| value).collect()
}

fn rank(typed: &str, value: &str) -> Option<u8> {
    if value.starts_with(typed) {
        return Some(0);
    }
    let mut words = value.split(|c: char| !c.is_alphanumeric());
    if words.any(|word| word.starts_with(typed)) {
        return Some(1);
    }
    value.contains(typed).then_some(2)
}
