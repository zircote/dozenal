//! Asks the user for something while a request is answered.
//!
//! A tool calls [`form`] or [`page`] and passes the error on with `?`. The question goes to the client,
//! and the call comes again with the answer, so **the tool runs from the top each time**. Ask before you
//! change anything.
//!
//! Between the calls the server keeps nothing. The earlier answers travel in `requestState`, which is
//! signed but not encrypted, and is refused if it was changed, is too old, or is for another request.

mod ask;
mod signed;

pub use ask::{Reply, form, page};
pub use signed::{KeyError, SignedInput};
