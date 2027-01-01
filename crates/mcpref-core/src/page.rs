//! Pages of a list.

use std::hash::{DefaultHasher, Hash, Hasher};

use rmcp::ErrorData;

/// One page of a list, and where the next one starts.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Page<T> {
    /// The items on this page.
    pub items: Vec<T>,
    /// The cursor of the next page, or `None` on the last one.
    pub next: Option<String>,
}

/// Cuts one page out of a list. `name` tells its items apart.
///
/// A cursor that this function did not make for the same names is refused with `-32602`. So a list that
/// changes between two pages gives an error, and not a gap.
pub fn page<T>(
    items: Vec<T>,
    cursor: Option<&str>,
    size: usize,
    name: impl Fn(&T) -> &str,
) -> Result<Page<T>, ErrorData> {
    let mut hasher = DefaultHasher::new();
    for item in &items {
        name(item).hash(&mut hasher);
    }
    let digest = hasher.finish();
    let cursor_at = |start: usize| format!("{start}-{digest:016x}");
    let size = size.max(1);
    let start = match cursor {
        None => 0,
        Some(cursor) => cursor
            .split_once('-')
            .and_then(|(start, _)| start.parse::<usize>().ok())
            .filter(|start| *start > 0 && *start < items.len() && start.is_multiple_of(size))
            .filter(|start| cursor_at(*start) == cursor)
            .ok_or_else(|| {
                let message = "unknown cursor, or the list changed; start again without one";
                ErrorData::invalid_params(message, None)
            })?,
    };
    let end = start.saturating_add(size);
    let next = (end < items.len()).then(|| cursor_at(end));
    Ok(Page {
        items: items.into_iter().skip(start).take(size).collect(),
        next,
    })
}
