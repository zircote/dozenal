//! Serves the folders of a mounted folder as skills, for the Skills extension.
//!
//! A skill is a folder with a `SKILL.md`. Its files become resources, with URIs such as
//! `skill://review-text/SKILL.md`. A client finds the skills in `skills/list`, each with the size and the
//! digest of all of its files.
//!
//! Built from the beta of the extension at commit `1556add` (2026-12-19) of
//! <https://github.com/modelcontextprotocol/ext-skills>.

mod files;
mod header;

pub use files::Skills;
