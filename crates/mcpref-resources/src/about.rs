//! What `resources.toml` says about the files.

use std::collections::BTreeMap;

use serde::Deserialize;

/// The whole of `resources.toml`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notes {
    /// By the path of a file.
    #[serde(default)]
    pub files: BTreeMap<String, About>,
    /// By the path of the files that it stands for, such as `guides/{topic}.md`.
    #[serde(default)]
    pub templates: BTreeMap<String, About>,
}

/// What it says about a file or a template.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    pub title: Option<String>,
    pub description: Option<String>,
    /// The MIME type.
    #[serde(rename = "type")]
    pub mime_type: Option<String>,
}

impl About {
    /// What is wrong with it.
    pub fn fault(&self) -> Option<&'static str> {
        let word = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
        };
        let good = |mime: &str| {
            let essence = mime.split(';').next().unwrap_or_default();
            let halves = essence.trim_end().split_once('/');
            halves.is_some_and(|(kind, name)| word(kind) && word(name))
                && !mime.contains(char::is_control)
        };
        let bad = self.mime_type.as_deref().is_some_and(|mime| !good(mime));
        bad.then_some("its type is not a MIME type, such as text/markdown")
    }
}
