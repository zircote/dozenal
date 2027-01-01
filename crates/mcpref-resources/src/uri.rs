//! The URIs of files.

use mcpref_content::encode;

/// The start of every URI. The rest is the path in the folder.
const START: &str = "content:///";

/// The URI of a file.
pub fn of(path: &str) -> String {
    format!("{START}{}", encode(path))
}
