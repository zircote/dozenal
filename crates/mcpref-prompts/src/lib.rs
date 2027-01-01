//! Serves the Markdown files of a mounted folder as prompts.
//!
//! Each file starts with a header that names the arguments. The text below it has a place for each
//! one, such as `{{topic}}`.

mod files;
mod header;
mod text;

pub use files::Prompts;
