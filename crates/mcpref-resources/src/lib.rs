//! Serves the files of a mounted folder as resources.
//!
//! Each file becomes one resource, with a URI such as `content:///guides/start.md`. An optional
//! `resources.toml` in the same folder adds titles, descriptions, types, and templates.

mod about;
mod files;
mod template;
mod uri;

pub use files::Resources;
