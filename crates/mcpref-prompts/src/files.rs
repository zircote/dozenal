//! The files as prompts.

use std::collections::{BTreeMap, BTreeSet};

use mcpref_content::{File, Refused};
use mcpref_core::{Answer, CallContext, PromptProvider};
use rmcp::ErrorData;
use rmcp::model::{
    GetPromptRequestParams, GetPromptResponse, GetPromptResult, JsonObject, Prompt, PromptArgument,
    PromptMessage, Role,
};
use serde_json::Value;

use crate::header::{Argument, Header, split};
use crate::text::{Text, is_name};

/// The prompts of one folder, by name.
#[derive(Debug, Default)]
pub struct Prompts(BTreeMap<String, Entry>);

#[derive(Debug)]
struct Entry {
    shown: Prompt,
    arguments: Vec<Argument>,
    text: Text,
}

impl Prompts {
    /// Makes a prompt from each file. `kind` is the name of the folder, for the reasons.
    pub fn new(kind: &str, files: Vec<File>) -> (Self, Vec<Refused>) {
        let mut found = Self::default();
        let mut refused = Vec::new();
        for file in files {
            match read(&file) {
                Ok((name, entry)) => {
                    found.0.insert(name, entry);
                },
                Err(reason) => {
                    refused.push(Refused::new(format!("{kind}/{}", file.path), reason));
                },
            }
        }
        (found, refused)
    }
}

fn read(file: &File) -> Result<(String, Entry), String> {
    let name = file
        .path
        .strip_suffix(".md")
        .filter(|name| !name.contains('/'))
        .ok_or("a prompt is a file such as 'summarize.md', and not in a folder of its own")?;
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    {
        return Err("its name may hold only letters, digits, '-', '_', and '.'".to_owned());
    }
    let text = std::str::from_utf8(&file.bytes).map_err(|_| "it is not UTF-8")?;
    let (header, text) = split(text)?;
    if text.is_empty() {
        return Err("it has no text below its header".to_owned());
    }
    let text = Text::parse(text);
    check(name, &header, &text)?;
    let shown = header.arguments.iter().map(show).collect::<Vec<_>>();
    let mut prompt = Prompt::new(
        name,
        header.description,
        (!shown.is_empty()).then_some(shown),
    );
    prompt.title = header.title;
    let entry = Entry {
        shown: prompt,
        arguments: header.arguments,
        text,
    };
    Ok((name.to_owned(), entry))
}

/// The header and the text have to name the same arguments.
fn check(name: &str, header: &Header, text: &Text) -> Result<(), String> {
    if let Some(other) = header.name.as_deref().filter(|other| *other != name) {
        return Err(format!(
            "its header names it '{other}'; use the name of the file"
        ));
    }
    let places = text.places();
    let mut names = BTreeSet::new();
    for argument in &header.arguments {
        let name = argument.name.as_str();
        if !is_name(name) {
            return Err(format!(
                "the argument '{name}' needs a name of letters, digits, '-', and '_'"
            ));
        }
        if !names.insert(name) {
            return Err(format!("the argument '{name}' is there twice"));
        }
        if !places.contains(name) {
            return Err(format!("the text has no place for the argument '{name}'"));
        }
    }
    places.difference(&names).next().map_or(Ok(()), |place| {
        Err(format!(
            "the header does not name the argument '{place}' of the text"
        ))
    })
}

fn show(argument: &Argument) -> PromptArgument {
    let mut shown = PromptArgument::new(&argument.name).with_required(argument.required);
    shown.title.clone_from(&argument.title);
    shown.description.clone_from(&argument.description);
    shown
}

impl Entry {
    /// Checks what the client gave, and fills in the text.
    fn fill(&self, given: JsonObject) -> Result<GetPromptResult, String> {
        let mut values = BTreeMap::new();
        for (name, value) in given {
            if !self.arguments.iter().any(|argument| argument.name == name) {
                return Err(format!("the prompt has no argument '{name}'"));
            }
            let Value::String(value) = value else {
                return Err(format!("the argument '{name}' has to be a text"));
            };
            values.insert(name, value);
        }
        let mut required = self.arguments.iter().filter(|argument| argument.required);
        if let Some(missing) = required.find(|argument| !values.contains_key(&argument.name)) {
            return Err(format!("the argument '{}' is missing", missing.name));
        }
        let message = PromptMessage::new_text(Role::User, self.text.fill(&values));
        let mut result = GetPromptResult::new(vec![message]);
        result.description.clone_from(&self.shown.description);
        Ok(result)
    }
}

impl PromptProvider for Prompts {
    fn prompts(&self) -> Vec<Prompt> {
        self.0.values().map(|entry| entry.shown.clone()).collect()
    }

    fn get(
        &self,
        request: GetPromptRequestParams,
        _: CallContext,
    ) -> Answer<'_, GetPromptResponse> {
        Box::pin(async move {
            let entry = self
                .0
                .get(&request.name)
                .ok_or_else(|| "unknown prompt".to_owned());
            entry
                .and_then(|entry| entry.fill(request.arguments.unwrap_or_default()))
                .map(GetPromptResponse::from)
                .map_err(|reason| ErrorData::invalid_params(reason, None))
        })
    }

    fn values(
        &self,
        prompt: &str,
        argument: &str,
        _: &BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        let arguments = &self.0.get(prompt)?.arguments;
        let found = arguments.iter().find(|one| one.name == argument)?;
        Some(found.suggestions.clone())
    }
}
