//! The list of every tool, whether it is on or off.

use std::sync::Arc;
use std::time::Duration;

use mcpref_core::CallContext;
use mcpref_core::audit::AuditLog;
use rmcp::handler::server::common::schema_for_input;
use rmcp::model::{CallToolResult, ContentBlock, JsonObject, Tool, ToolAnnotations};
use serde_json::Value;

use crate::input::{close, parse};
use crate::run::{Limits, Tools, Work};
use crate::tool::check;
use crate::{Ended, Input, Linked, Output, ReadTool, RegistryError, ToolError, WriteTool};

/// A call whose arguments were accepted.
pub struct Ready {
    /// What it will change. `None` for a tool that only reads.
    pub target: Option<String>,
    pub work: Box<dyn FnOnce(CallContext) -> Work + Send>,
}

type Start = dyn Fn(JsonObject) -> Result<Ready, ToolError> + Send + Sync;

/// One tool, with its types hidden.
#[derive(Clone)]
pub struct Entry {
    pub name: &'static str,
    pub shown: Tool,
    pub writes: bool,
    pub time_limit: Duration,
    pub is_task: bool,
    pub start: Arc<Start>,
    linked: fn() -> Option<Linked>,
    sample: fn() -> Value,
    stand_in: Option<fn(&mut Registry)>,
}

/// Collects the tools.
#[derive(Clone, Default)]
pub struct Registry {
    entries: Vec<Entry>,
    error: Option<RegistryError>,
}

impl Registry {
    /// A registry with no tools.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tool that changes nothing.
    pub fn read<T: ReadTool>(&mut self, tool: T) -> &mut Self {
        const { check(T::NAME, T::DESCRIPTION) };
        let hints = ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(T::OPEN_WORLD);
        let tool = Arc::new(tool);
        self.add::<T::Input, T::Output>(T::NAME, T::DESCRIPTION, hints, |schema| Entry {
            name: T::NAME,
            shown: Tool::default(),
            writes: false,
            time_limit: T::TIME_LIMIT,
            is_task: T::Output::IS_TASK,
            linked: T::Output::linked,
            start: Arc::new(move |arguments| {
                let input: T::Input = parse(arguments, &schema)?;
                let tool = Arc::clone(&tool);
                let work = move |context| read_work(tool, input, context);
                Ok(Ready {
                    target: None,
                    work: Box::new(work),
                })
            }),
            sample: || to_value(&T::sample()),
            stand_in: None,
        })
    }

    /// Adds a tool that changes something.
    pub fn write<T: WriteTool>(&mut self, tool: T) -> &mut Self {
        const { check(T::NAME, T::DESCRIPTION) };
        let hints = ToolAnnotations::new()
            .read_only(false)
            .destructive(T::DESTRUCTIVE)
            .idempotent(T::IDEMPOTENT)
            .open_world(T::OPEN_WORLD);
        let tool = Arc::new(tool);
        self.add::<T::Input, T::Output>(T::NAME, T::DESCRIPTION, hints, |schema| Entry {
            name: T::NAME,
            shown: Tool::default(),
            writes: true,
            time_limit: T::TIME_LIMIT,
            is_task: T::Output::IS_TASK,
            linked: T::Output::linked,
            start: Arc::new(move |arguments| {
                let input: T::Input = parse(arguments, &schema)?;
                let target = Some(T::target(&input));
                let tool = Arc::clone(&tool);
                let work = move |context| write_work(tool, input, context);
                Ok(Ready {
                    target,
                    work: Box::new(work),
                })
            }),
            sample: || to_value(&T::stand_in().1),
            stand_in: Some(|registry| {
                registry.write(T::stand_in().0);
            }),
        })
    }

    fn add<I: Input, O: Output>(
        &mut self,
        name: &'static str,
        description: &'static str,
        hints: ToolAnnotations,
        entry: impl FnOnce(Arc<JsonObject>) -> Entry,
    ) -> &mut Self {
        if self.entries.iter().any(|entry| entry.name == name) {
            self.error.get_or_insert(RegistryError::NameTwice { name });
        }
        match schema_for_input::<I>() {
            Ok(schema) => {
                let mut schema = JsonObject::clone(&schema);
                if let Err(reason) = close(&mut schema) {
                    self.error
                        .get_or_insert(RegistryError::Input { name, reason });
                    return self;
                }
                let schema = Arc::new(schema);
                let mut shown =
                    Tool::new(name, description, Arc::clone(&schema)).with_annotations(hints);
                shown.output_schema = O::schema();
                shown.meta = O::linked().map(|linked| linked.meta);
                self.entries.push(Entry {
                    shown,
                    ..entry(schema)
                });
            },
            Err(reason) => {
                self.error
                    .get_or_insert(RegistryError::Input { name, reason });
            },
        }
        self
    }

    /// How many tools there are, on or off.
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no tools.
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Each tool as clients see it, whether it writes, and its sample arguments.
    pub fn samples(&self) -> impl Iterator<Item = (&Tool, bool, Value)> {
        self.entries
            .iter()
            .map(|entry| (&entry.shown, entry.writes, (entry.sample)()))
    }

    /// The resources that go with the tools, on or off.
    pub fn linked(&self) -> impl Iterator<Item = Linked> {
        self.entries.iter().filter_map(|entry| (entry.linked)())
    }

    /// The same tools, where each one that writes has its harmless stand-in.
    #[must_use]
    pub fn stand_ins(&self) -> Self {
        let mut safe = Self {
            entries: Vec::new(),
            error: self.error.clone(),
        };
        for entry in &self.entries {
            match entry.stand_in {
                Some(add) => add(&mut safe),
                None => safe.entries.push(entry.clone()),
            }
        }
        safe
    }

    /// Makes the tools ready for calls. Without an audit log, the tools that write are off: they
    /// are not listed, and a call to one gets the same answer as an unknown name.
    pub fn offer(self, limits: Limits, writes: Option<AuditLog>) -> Result<Tools, RegistryError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(Tools::new(self.entries, limits, writes)),
        }
    }
}

fn to_value(input: &impl Input) -> Value {
    serde_json::to_value(input).unwrap_or_default()
}

fn read_work<T: ReadTool>(tool: Arc<T>, input: T::Input, context: CallContext) -> Work {
    Box::pin(async move { tool.run(input, context).await?.into_end() })
}

/// The change is made once `run` succeeds, so a result that cannot be shown must not look like a
/// change that failed.
fn write_work<T: WriteTool>(tool: Arc<T>, input: T::Input, context: CallContext) -> Work {
    Box::pin(async move {
        let output = tool.run(input, context).await?;
        output
            .into_end()
            .or_else(|error| shown(true, error).map(Ended::Done))
    })
}

/// What to show when work was done and its result cannot be shown.
pub fn shown(writes: bool, error: ToolError) -> Result<CallToolResult, ToolError> {
    if !writes {
        return Err(error);
    }
    Ok(CallToolResult::error(vec![ContentBlock::text(
        "the change was made, but its result cannot be shown; do not try again",
    )]))
}
