//! Pages that show the result of a tool, for the Apps extension.
//!
//! A tool names its [`Page`] in the type of its result, [`Shown`]. That is all: the page is then in the list of
//! resources, and the tool links to it. A client that shows pages puts it in a closed frame. Every other client
//! uses the text of the result.
//!
//! Built from the stable version 2026-01-26 of <https://github.com/modelcontextprotocol/ext-apps>.

mod check;
mod page;
mod pages;

pub use page::{OnlyForPage, Page, Permission, Settings, Shown};
pub use pages::{PageError, Pages};
