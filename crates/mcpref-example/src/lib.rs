//! Sample tools. When you no longer need them, `docs/how-to/add-a-tool.md` says how to delete this crate.
//!
//! `mcpref_list_notes` shows a result in pages. `mcpref_save_note` shows a tool that writes: it is
//! off until the server is started with `--allow-writes`. The notes are kept in memory only.

use std::sync::{Arc, Mutex, PoisonError};

use mcpref_core::CallContext;
use mcpref_tools::{ReadTool, Registry, Structured, Text, ToolError, WriteTool, page_items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const NOTES_ON_A_PAGE: usize = 20;

/// The longest note, in the characters that it takes in the result. A full page of them stays below the
/// default limit of 25,000 characters. Otherwise that page could never be read.
const LONGEST_NOTE: usize = 1_000;

/// Adds the samples.
pub fn register(registry: &mut Registry) {
    let notes = Notes::default();
    registry
        .read(ListNotes(notes.clone()))
        .write(SaveNote(notes));
}

/// The notes that both tools share.
#[derive(Clone)]
struct Notes(Arc<Mutex<Vec<String>>>);

impl Notes {
    fn all(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Adds a note and says how many there are.
    fn add(&self, text: String) -> usize {
        let mut notes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        notes.push(text);
        notes.len()
    }
}

impl Default for Notes {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(vec![
            "This is a sample note.".to_owned(),
        ])))
    }
}

struct ListNotes(Notes);

#[derive(Serialize, Deserialize, JsonSchema)]
struct ListInput {
    /// The `next` value of the page before. Leave it out for the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct ListOutput {
    /// The notes on this page, oldest first.
    notes: Vec<String>,
    /// The cursor of the next page. It is missing on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

impl ReadTool for ListNotes {
    const NAME: &'static str = "mcpref_list_notes";
    const DESCRIPTION: &'static str = "Lists the saved notes, 20 on a page. Use it to look something \
        up in the notes. Pass the `next` value back as `cursor` for more.";
    const OPEN_WORLD: bool = false;
    type Input = ListInput;
    type Output = Structured<ListOutput>;

    fn sample() -> ListInput {
        ListInput { cursor: None }
    }

    async fn run(
        &self,
        input: ListInput,
        _: CallContext,
    ) -> Result<Structured<ListOutput>, ToolError> {
        let notes = self.0.all();
        let page = page_items(notes, input.cursor.as_deref(), NOTES_ON_A_PAGE)?;
        Ok(Structured(ListOutput {
            notes: page.content,
            next: page.next,
        }))
    }
}

struct SaveNote(Notes);

#[derive(Serialize, Deserialize, JsonSchema)]
struct SaveInput {
    /// The text of the note, up to 1,000 characters. A quote, a backslash, a line break, or a
    /// tab counts as two, and any other control character as up to six.
    text: String,
}

impl WriteTool for SaveNote {
    const NAME: &'static str = "mcpref_save_note";
    const DESCRIPTION: &'static str = "Saves a note until the server stops, and returns how many \
        there are. `mcpref_list_notes` shows them.";
    const DESTRUCTIVE: bool = false;
    const OPEN_WORLD: bool = false;
    type Input = SaveInput;
    type Output = Text;

    fn target(_: &SaveInput) -> String {
        "a new note".to_owned()
    }

    fn stand_in() -> (Self, SaveInput) {
        (
            Self(Notes::default()),
            SaveInput {
                text: "A note from the safety tests.".to_owned(),
            },
        )
    }

    async fn run(&self, input: SaveInput, _: CallContext) -> Result<Text, ToolError> {
        if input.text.trim().is_empty() {
            return Err(ToolError::new("the note is empty; give it some text"));
        }
        let json = Value::from(input.text.as_str()).to_string();
        // Without the quotes around the text, which the client does not count.
        let length = json.chars().count().saturating_sub(2);
        if length > LONGEST_NOTE {
            return Err(ToolError::new(format!(
                "the note takes {length} characters where the limit is {LONGEST_NOTE}; split it"
            )));
        }
        Ok(Text(format!("saved; notes: {}", self.0.add(input.text))))
    }
}
