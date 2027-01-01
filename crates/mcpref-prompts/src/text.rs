//! The text of a prompt, with a place for each argument.

use std::collections::{BTreeMap, BTreeSet};

/// A part of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Words(String),
    /// The place for an argument.
    Place(String),
}

/// The text, taken apart once when the server starts. A value goes in between the parts and is never
/// read for places itself, so it cannot add one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text(Vec<Part>);

impl Text {
    /// Finds each place. Braces around anything but a name are ordinary text.
    pub fn parse(text: &str) -> Self {
        let mut parts = Vec::new();
        let mut words = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("{{") {
            words.push_str(before);
            if let Some((name, after)) = place(after) {
                parts.push(Part::Words(std::mem::take(&mut words)));
                parts.push(Part::Place(name.to_owned()));
                rest = after;
            } else {
                words.push('{');
                // From the second brace, because `{{{name}}` holds a place too.
                rest = &rest[before.len() + 1..];
            }
        }
        words.push_str(rest);
        parts.push(Part::Words(words));
        Self(parts)
    }

    /// The name of each place.
    pub fn places(&self) -> BTreeSet<&str> {
        let parts = self.0.iter();
        parts
            .filter_map(|part| match part {
                Part::Place(name) => Some(name.as_str()),
                Part::Words(_) => None,
            })
            .collect()
    }

    /// Puts each value in its place. An argument that was not given leaves nothing there.
    pub fn fill(&self, values: &BTreeMap<String, String>) -> String {
        let parts = self.0.iter();
        parts
            .map(|part| match part {
                Part::Words(words) => words.as_str(),
                Part::Place(name) => values.get(name).map_or("", String::as_str),
            })
            .collect()
    }
}

/// The name at the start of this text, up to the closing braces, and what follows them.
fn place(text: &str) -> Option<(&str, &str)> {
    let (name, after) = text.split_once("}}")?;
    let name = name.trim_matches(' ');
    is_name(name).then_some((name, after))
}

/// Whether a text can be the name of an argument.
pub fn is_name(text: &str) -> bool {
    let good = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    !text.is_empty() && text.chars().all(good)
}
