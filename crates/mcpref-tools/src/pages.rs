//! Pages of a tool's result, for a tool that can return a lot.
//!
//! Give the tool's input a `cursor` field, and pass it here with the whole result. The cursor holds
//! a digest of that result, so a change between two pages is an error and not a gap.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::Serialize;

use crate::ToolError;

/// One page, and the cursor of the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Part<T> {
    /// What is on this page.
    pub content: T,
    /// The cursor of the next page, or `None` on the last one.
    pub next: Option<String>,
}

/// Cuts one page of at most `size` items out of a list.
///
/// Give the items in the same order each time. The order of the keys in a map does not matter, but a
/// set has to be a `BTreeSet`: the order of a `HashSet` changes, and that looks like a change.
pub fn page_items<T: Serialize>(
    whole: Vec<T>,
    cursor: Option<&str>,
    size: usize,
) -> Result<Part<Vec<T>>, ToolError> {
    let mut json = serde_json::to_value(&whole)
        .map_err(|_| ToolError::new("the result cannot be written as JSON"))?;
    json.sort_all_objects();
    let place = Place::find(&json.to_string(), whole.len(), cursor, size)?;
    let content = whole
        .into_iter()
        .skip(place.start)
        .take(place.size)
        .collect();
    Ok(Part {
        content,
        next: place.next,
    })
}

/// Cuts one page of at most `size` characters out of a text.
pub fn page_text(
    whole: &str,
    cursor: Option<&str>,
    size: usize,
) -> Result<Part<String>, ToolError> {
    let place = Place::find(whole, whole.chars().count(), cursor, size)?;
    let content = whole.chars().skip(place.start).take(place.size).collect();
    Ok(Part {
        content,
        next: place.next,
    })
}

struct Place {
    start: usize,
    size: usize,
    next: Option<String>,
}

impl Place {
    fn find(
        whole: &str,
        length: usize,
        cursor: Option<&str>,
        size: usize,
    ) -> Result<Self, ToolError> {
        let mut hasher = DefaultHasher::new();
        whole.hash(&mut hasher);
        let digest = format!("{:016x}", hasher.finish());
        let size = size.max(1);
        let start = cursor.map_or(Ok(0), |cursor| {
            let unknown = || ToolError::new("unknown cursor; start again without one");
            let (start, seen) = cursor.split_once('-').ok_or_else(unknown)?;
            let start = start
                .parse::<usize>()
                .ok()
                .filter(|number| number.to_string() == start)
                .ok_or_else(unknown)?;
            if seen != digest {
                return Err(ToolError::new(
                    "the result changed since the last page; start again without a cursor",
                ));
            }
            if start == 0 || start >= length {
                Err(unknown())
            } else {
                Ok(start)
            }
        })?;
        let end = start.saturating_add(size);
        Ok(Self {
            start,
            size,
            next: (end < length).then(|| format!("{end}-{digest}")),
        })
    }
}
