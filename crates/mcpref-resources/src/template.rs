//! Templates such as `guides/{topic}.md`, which stand for several files.

use std::collections::{BTreeMap, BTreeSet};

use mcpref_content::encode;

use crate::uri;

/// A part of a template.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// Text that has to be there.
    Text(String),
    /// A name in braces. It stands for one or more characters, but never for a `/`.
    Name(String),
}

/// A template that was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// The template as clients see it, in the form of RFC 6570.
    pub uri: String,
    parts: Vec<Part>,
}

impl Template {
    /// Reads a template that is written as a path.
    pub fn parse(path: &str) -> Result<Self, &'static str> {
        const BRACES: &str = "a brace has no partner";
        let mut parts = Vec::new();
        let mut names = BTreeSet::new();
        let mut shown = String::new();
        let mut rest = path;
        while let Some((text, after)) = rest.split_once('{') {
            let (name, after) = after.split_once('}').ok_or(BRACES)?;
            let good = |c: char| c.is_ascii_alphanumeric() || c == '_';
            if name.is_empty() || !name.chars().all(good) {
                return Err("a name in braces needs letters, digits, and '_' only");
            }
            if !names.insert(name) {
                return Err("a name in braces is used twice");
            }
            parts.push(literal(text)?);
            parts.push(Part::Name(name.to_owned()));
            shown.extend([&encode(text), "{", name, "}"]);
            rest = after;
        }
        if names.is_empty() {
            return Err("it has no name in braces, such as {topic}");
        }
        parts.push(literal(rest)?);
        shown.push_str(&encode(rest));
        Ok(Self {
            uri: format!("{}{shown}", uri::of("")),
            parts,
        })
    }

    /// Whether the template stands for a file.
    pub fn covers(&self, path: &str) -> bool {
        self.read(path).is_some()
    }

    /// Whether the template has this name in braces.
    pub fn has(&self, name: &str) -> bool {
        let mut parts = self.parts.iter();
        parts.any(|part| matches!(part, Part::Name(known) if known == name))
    }

    /// What each name stands for in the path of a file, or `None` if the template does not cover it.
    pub fn read<'a>(&'a self, path: &'a str) -> Option<BTreeMap<&'a str, &'a str>> {
        let mut values = BTreeMap::new();
        fits(&self.parts, path, &mut values).then_some(values)
    }
}

fn literal(text: &str) -> Result<Part, &'static str> {
    if text.contains('}') {
        return Err("a brace has no partner");
    }
    Ok(Part::Text(text.to_owned()))
}

fn fits<'a>(parts: &'a [Part], path: &'a str, values: &mut BTreeMap<&'a str, &'a str>) -> bool {
    match parts.split_first() {
        None => path.is_empty(),
        Some((Part::Text(text), after)) => {
            let rest = path.strip_prefix(text.as_str());
            rest.is_some_and(|rest| fits(after, rest, values))
        },
        Some((Part::Name(name), after)) => {
            let end = path.find('/').unwrap_or(path.len());
            let mut ends = (1..=end).filter(|at| path.is_char_boundary(*at));
            let found = ends.find(|at| fits(after, &path[*at..], values));
            found.is_some_and(|at| values.insert(name, &path[..at]).is_none())
        },
    }
}
