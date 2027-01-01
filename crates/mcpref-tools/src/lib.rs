//! Tools: what an author writes, and everything the server does around it.
//!
//! An author implements [`ReadTool`] for a tool that changes nothing, or [`WriteTool`] for one that
//! does. The [`Registry`] derives the schema, checks the arguments, and runs each call under a time
//! limit, a size limit, and a limit on how many run at once. A tool that writes is off until it is
//! given an audit log.

mod error;
mod input;
mod later;
mod output;
mod pages;
mod registry;
mod run;
mod tool;

pub use error::{RegistryError, ToolError};
pub use input::Input;
pub use later::{Ended, Later};
pub use output::{Linked, Output, Structured, Text};
pub use pages::{Part, page_items, page_text};
pub use registry::Registry;
pub use run::{Limits, Tools};
pub use tool::{ReadTool, WriteTool};

/// Lists the modules that hold a project's tools, one on each line.
///
/// Each module has a function `register(registry: &mut Registry)`. The macro declares the modules
/// and a public function of the same name that calls them all.
#[macro_export]
macro_rules! tools {
    ($($module:ident,)*) => {
        $(mod $module;)*

        /// Adds every tool of this crate.
        #[allow(unused_variables, clippy::missing_const_for_fn, clippy::needless_pass_by_ref_mut)]
        pub fn register(registry: &mut $crate::Registry) {
            $($module::register(registry);)*
        }
    };
}
