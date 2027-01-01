//! The safety tests that every tool goes through.
//!
//! [`check`] reads the registry itself, so there is no list of tools to keep up to date. It calls a
//! tool that writes only through its harmless stand-in.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use mcpref_core::audit::{AuditLog, Sink};
use mcpref_core::{
    Answer, AskError, Background, CallContext, Caller, Job, JobContext, JobEnd, Questions,
    TaskControl, TaskProvider, ToolProvider, UserInput, Waiting,
};
use mcpref_tools::{Limits, Registry, Tools};
use rmcp::ErrorData;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, DetailedTask, ElicitRequestParams,
    ElicitResult, ElicitationCapability, FormElicitationCapability, InputRequiredResult,
    InputResponses, Task, TaskStatus, Tool, UrlElicitationCapability,
};
use serde_json::Value;
use tokio::task::JoinHandle;

/// An argument that no tool has.
const UNKNOWN: &str = "an_argument_that_does_not_exist";

/// How long the work of a sample task may take.
const LONGEST: Duration = Duration::from_secs(30);

/// What [`check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Report {
    /// How many tools were tested.
    pub tested: usize,
    /// What is wrong, one sentence each, starting with the tool's name.
    pub faults: Vec<String>,
}

/// Tests every tool in the registry, also those that are off by default.
pub async fn check(registry: &Registry) -> Report {
    let records = Records::default();
    let audit = || AuditLog::new(records.clone(), Timestamp::now);
    let safe = registry.stand_ins();
    let tiny = Limits {
        characters: 0,
        ..Limits::default()
    };
    let (normal, tiny, off) = match (
        safe.clone().offer(Limits::default(), Some(audit())),
        safe.clone().offer(tiny, Some(audit())),
        safe.clone().offer(Limits::default(), None),
    ) {
        (Ok(normal), Ok(tiny), Ok(off)) => (normal, tiny, off),
        (Err(error), ..) | (_, Err(error), _) | (.., Err(error)) => {
            return Report {
                tested: 0,
                faults: vec![error.to_string()],
            };
        },
    };
    let mut report = Report::default();
    for (tool, writes, sample) in safe.samples() {
        let mut faults = shown(tool);
        faults.extend(unknown_argument(&normal, tool, &sample).await);
        records.clear();
        let first = call(&normal, tool, &sample).await;
        let asks = matches!(first, Ok(None));
        match first {
            Ok(Some(result)) if result.is_error == Some(true) => {
                faults.push(format!("its sample arguments fail: {}", text(&result)));
            },
            Ok(Some(result)) if is_empty(&result) => {
                faults.push("its sample arguments give an empty result".to_owned());
            },
            // If the user has to answer first, there is no result to look at.
            Ok(_) => {},
            Err(message) => faults.push(message),
        }
        let recorded = records.count();
        if writes {
            if recorded != 2 {
                faults.push(format!("a change made {recorded} audit records and not 2"));
            }
            if call(&off, tool, &sample).await.is_ok() {
                faults.push("it can be called while tools that write are off".to_owned());
            }
        } else if !asks && !call(&tiny, tool, &sample).await.is_ok_and(is_refused) {
            faults.push("a result over the size limit is not refused".to_owned());
        }
        report.tested += 1;
        report.faults.extend(
            faults
                .into_iter()
                .map(|fault| format!("{}: {fault}", tool.name)),
        );
    }
    report
}

/// What a client sees before it calls the tool.
fn shown(tool: &Tool) -> Vec<String> {
    let mut faults = Vec::new();
    let hints = tool.annotations.as_ref();
    let complete = hints.is_some_and(|hints| {
        hints.read_only_hint.is_some()
            && hints.destructive_hint.is_some()
            && hints.idempotent_hint.is_some()
            && hints.open_world_hint.is_some()
    });
    if !complete {
        faults.push("it does not have all four annotations".to_owned());
    }
    let schema = Value::Object(tool.input_schema.as_ref().clone());
    for name in undescribed(&schema) {
        faults.push(format!("its argument '{name}' has no description"));
    }
    let types = schema.get("$defs").and_then(Value::as_object);
    for (of, shape) in types.into_iter().flatten() {
        for name in undescribed(shape) {
            faults.push(format!("'{name}' in its type '{of}' has no description"));
        }
    }
    faults
}

/// The fields without a description, also those of an object inside a field, a list, or a variant of an enum. A
/// field that holds the name of the variant has one value, which says enough.
fn undescribed(schema: &Value) -> Vec<&str> {
    let mut found = Vec::new();
    for (name, about) in fields(schema) {
        if about.get("description").is_none() && about.get("const").is_none() {
            found.push(name.as_str());
        }
        found.extend(undescribed(about));
    }
    for key in ["items", "additionalProperties"] {
        found.extend(schema.get(key).into_iter().flat_map(undescribed));
    }
    let variants = ["oneOf", "anyOf"].into_iter();
    let variants = variants.filter_map(|key| schema.get(key)?.as_array());
    for variant in variants.flatten() {
        // A variant can be written as a field with its name, and then its comment is beside that field.
        let name = fields(variant).map(|(name, _)| name).next();
        let has_comment = variant.get("description").is_some() && fields(variant).count() == 1;
        let missing = undescribed(variant).into_iter();
        found.extend(missing.filter(|field| !has_comment || name.is_none_or(|name| name != field)));
    }
    found
}

fn fields(schema: &Value) -> impl Iterator<Item = (&String, &Value)> {
    let fields = schema.get("properties").and_then(Value::as_object);
    fields.into_iter().flatten()
}

async fn unknown_argument(tools: &Tools, tool: &Tool, sample: &Value) -> Option<String> {
    let mut arguments = sample.clone();
    arguments
        .as_object_mut()?
        .insert(UNKNOWN.to_owned(), Value::Null);
    let refused = call(tools, tool, &arguments).await.is_ok_and(|result| {
        let result = result.filter(|result| result.is_error == Some(true));
        result.is_some_and(|result| text(&result).contains(UNKNOWN))
    });
    (!refused).then(|| "an unknown argument is not refused by name".to_owned())
}

/// Calls the tool. There is no result if it asks the user first.
async fn call(
    tools: &Tools,
    tool: &Tool,
    arguments: &Value,
) -> Result<Option<CallToolResult>, String> {
    let mut request = CallToolRequestParams::new(tool.name.clone());
    request.arguments = arguments.as_object().cloned();
    let mut context = CallContext::detached(1, Caller::claimed("testkit"));
    context.input = UserInput::new(Arc::new(Unanswered::default()));
    let shows = ElicitationCapability::new()
        .with_form(FormElicitationCapability::default())
        .with_url(UrlElicitationCapability::default());
    context.capabilities.elicitation = Some(shows);
    let work = Arc::new(Work::default());
    context.background = Background::new(Arc::clone(&work) as _);
    match tools.call(request, context).await {
        Ok(CallToolResponse::Task(_)) => work.result().await,
        Ok(CallToolResponse::Complete(result)) => Ok(Some(result)),
        Ok(CallToolResponse::InputRequired(_)) => Ok(None),
        Ok(_) => Err("its sample arguments do not give a complete result".to_owned()),
        Err(error) => Err(format!("its sample call was refused: {}", error.message)),
    }
}

fn is_refused(result: Option<CallToolResult>) -> bool {
    result.is_some_and(|result| result.is_error == Some(true))
}

/// A user who never answers.
#[derive(Default)]
struct Unanswered(AtomicBool);

impl Questions for Unanswered {
    fn ask(
        &self,
        _: &str,
        _: ElicitRequestParams,
        _: &dyn Fn(&ElicitResult) -> bool,
    ) -> Result<ElicitResult, AskError> {
        self.0.store(true, Ordering::SeqCst);
        Err(AskError::Waiting)
    }

    fn is_waiting(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    fn was_answered(&self) -> bool {
        false
    }

    fn result(&self) -> Result<InputRequiredResult, ErrorData> {
        Ok(InputRequiredResult::from_request_state("testkit"))
    }
}

/// The work that a call left for a task. It runs at once, with a user who never answers.
#[derive(Default)]
struct Work {
    running: Mutex<Option<JoinHandle<JobEnd>>>,
    asks: Arc<AtomicBool>,
}

impl Work {
    async fn result(&self) -> Result<Option<CallToolResult>, String> {
        let running = self.running.lock().ok().and_then(|mut one| one.take());
        let ended = match running {
            Some(running) => running.await.ok(),
            None => None,
        };
        match ended {
            _ if self.asks.load(Ordering::SeqCst) => Ok(None),
            Some(JobEnd::Done(result)) => Ok(Some(result)),
            Some(JobEnd::Failed(error)) => {
                Err(format!("its sample task failed: {}", error.message))
            },
            _ => Err("its sample task did not end".to_owned()),
        }
    }
}

impl TaskProvider for Work {
    fn start(&self, job: Job) -> Answer<'_, Option<Task>> {
        let control = Arc::new(NoReply(Arc::clone(&self.asks)));
        let given = JobContext::new(job.lifetime.min(LONGEST), control, ());
        let running = tokio::spawn((job.run)(given));
        if let Ok(mut place) = self.running.lock() {
            place.replace(running);
        }
        let now = Timestamp::now().to_string();
        let task = Task::new("testkit", TaskStatus::Working, now.clone(), now);
        Box::pin(async { Ok(Some(task)) })
    }

    fn get<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, DetailedTask> {
        Box::pin(async { Err(ErrorData::invalid_params("unknown task", None)) })
    }

    fn writes<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, bool> {
        Box::pin(async { Ok(false) })
    }

    fn reply<'a>(&'a self, _: &'a str, _: &'a Caller, _: InputResponses) -> Answer<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn cancel<'a>(&'a self, _: &'a str, _: &'a Caller) -> Answer<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

struct NoReply(Arc<AtomicBool>);

impl TaskControl for NoReply {
    fn ask(&self, _: String, _: ElicitRequestParams) -> Waiting<'_, Option<Value>> {
        self.0.store(true, Ordering::SeqCst);
        Box::pin(async { None })
    }

    fn was_answered(&self) -> bool {
        false
    }

    fn say(&self, _: String) {}

    fn cancelled(&self) -> Waiting<'_, ()> {
        Box::pin(std::future::pending())
    }
}

/// Whether the result holds nothing. An image or another block that is not text is something.
fn is_empty(result: &CallToolResult) -> bool {
    let mut blocks = result.content.iter();
    result.structured_content.as_ref().map_or_else(
        || blocks.all(|block| block.as_text().is_some_and(|text| text.text.is_empty())),
        is_blank,
    )
}

/// Whether there is no value in this, at any depth.
fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.iter().all(is_blank),
        Value::Object(fields) => fields.values().all(is_blank),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

fn text(result: &CallToolResult) -> String {
    let texts = result.content.iter().filter_map(|block| block.as_text());
    texts.map(|text| text.text.as_str()).collect()
}

/// Counts the audit records.
#[derive(Clone, Default)]
struct Records(Arc<AtomicUsize>);

impl Records {
    fn clear(&self) {
        self.0.store(0, Ordering::SeqCst);
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Sink for Records {
    fn append(&mut self, _: &[u8]) -> io::Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
