//! What the author of a tool writes.

use std::time::Duration;

use mcpref_core::CallContext;

use crate::{Input, Output, ToolError};

const HALF_A_MINUTE: Duration = Duration::from_secs(30);

/// A tool that changes nothing.
///
/// ```
/// # use mcpref_core::CallContext;
/// # use mcpref_tools::{ReadTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// struct Hello;
///
/// impl ReadTool for Hello {
///     const NAME: &'static str = "demo_say_hello";
///     const DESCRIPTION: &'static str = "Says hello.";
///     type Input = Nothing;
///     type Output = Text;
///
///     fn sample() -> Nothing {
///         Nothing {}
///     }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Text, ToolError> {
///         Ok(Text("hello".to_owned()))
///     }
/// }
/// # mcpref_tools::Registry::new().read(Hello);
/// ```
///
/// It does not compile without a description:
///
/// ```compile_fail
/// # use mcpref_core::CallContext;
/// # use mcpref_tools::{ReadTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// struct Hello;
///
/// impl ReadTool for Hello {
///     const NAME: &'static str = "demo_say_hello";
///     type Input = Nothing;
///     type Output = Text;
///
///     fn sample() -> Nothing {
///         Nothing {}
///     }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Text, ToolError> {
///         Ok(Text("hello".to_owned()))
///     }
/// }
/// # mcpref_tools::Registry::new().read(Hello);
/// ```
///
/// Nor with an empty one:
///
/// ```compile_fail
/// # use mcpref_core::CallContext;
/// # use mcpref_tools::{ReadTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// struct Hello;
///
/// impl ReadTool for Hello {
///     const NAME: &'static str = "demo_say_hello";
///     const DESCRIPTION: &'static str = " ";
///     type Input = Nothing;
///     type Output = Text;
///
///     fn sample() -> Nothing {
///         Nothing {}
///     }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Text, ToolError> {
///         Ok(Text("hello".to_owned()))
///     }
/// }
/// # mcpref_tools::Registry::new().read(Hello);
/// ```
pub trait ReadTool: Send + Sync + Sized + 'static {
    /// The name, such as `weather_get_forecast`: letters, digits, `_`, `-`, and `.`.
    const NAME: &'static str;
    /// When to use the tool, and what it returns. A model reads this to choose it.
    const DESCRIPTION: &'static str;
    /// Whether it reaches systems outside this server.
    const OPEN_WORLD: bool = true;
    /// How long one call may take. Over standard input and output, a call also ends about ten minutes
    /// after the client has closed its input.
    const TIME_LIMIT: Duration = HALF_A_MINUTE;
    /// The arguments.
    type Input: Input;
    /// The result: [`crate::Text`] or [`crate::Structured`].
    type Output: Output;

    /// Arguments that work, for the safety tests. They have to give a result that is not empty.
    fn sample() -> Self::Input;

    /// Does the work. Say so in the error when something is missing, and what to do next.
    fn run(
        &self,
        input: Self::Input,
        context: CallContext,
    ) -> impl Future<Output = Result<Self::Output, ToolError>> + Send;
}

/// A tool that changes something. It is off until the server has an audit log for it.
///
/// ```
/// # use mcpref_core::CallContext;
/// # use mcpref_tools::{WriteTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// struct Hello;
///
/// impl WriteTool for Hello {
///     const NAME: &'static str = "demo_say_hello";
///     const DESCRIPTION: &'static str = "Says hello.";
///     type Input = Nothing;
///     type Output = Text;
///
///     fn target(_: &Nothing) -> String {
///         "nothing".to_owned()
///     }
///
///     fn stand_in() -> (Self, Nothing) {
///         (Self, Nothing {})
///     }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Text, ToolError> {
///         Ok(Text("hello".to_owned()))
///     }
/// }
/// # mcpref_tools::Registry::new().write(Hello);
/// ```
///
/// It does not compile without saying what it changes:
///
/// ```compile_fail
/// # use mcpref_core::CallContext;
/// # use mcpref_tools::{WriteTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// struct Hello;
///
/// impl WriteTool for Hello {
///     const NAME: &'static str = "demo_say_hello";
///     const DESCRIPTION: &'static str = "Says hello.";
///     type Input = Nothing;
///     type Output = Text;
///
///     fn stand_in() -> (Self, Nothing) {
///         (Self, Nothing {})
///     }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Text, ToolError> {
///         Ok(Text("hello".to_owned()))
///     }
/// }
/// # mcpref_tools::Registry::new().write(Hello);
/// ```
pub trait WriteTool: Send + Sync + Sized + 'static {
    /// The name, such as `calendar_delete_event`: letters, digits, `_`, `-`, and `.`.
    const NAME: &'static str;
    /// When to use the tool, and what it changes. A model reads this to choose it.
    const DESCRIPTION: &'static str;
    /// Whether it can remove or replace something, rather than only add.
    const DESTRUCTIVE: bool = true;
    /// Whether a second call with the same arguments changes nothing more.
    const IDEMPOTENT: bool = false;
    /// Whether it reaches systems outside this server.
    const OPEN_WORLD: bool = true;
    /// How long one call may take. Over standard input and output, a call also ends about ten minutes
    /// after the client has closed its input.
    const TIME_LIMIT: Duration = HALF_A_MINUTE;
    /// The arguments.
    type Input: Input;
    /// The result: [`crate::Text`] or [`crate::Structured`].
    type Output: Output;

    /// What a call changes, for the audit log, such as `event 42`. Never include private content.
    fn target(input: &Self::Input) -> String;

    /// The same tool with a harmless stand-in for what it changes, and arguments that work. The
    /// safety tests use only this, so they never make a real change.
    fn stand_in() -> (Self, Self::Input);

    /// Does the work. It may be stopped at any `await`, at its time limit or when the client gives
    /// up.
    fn run(
        &self,
        input: Self::Input,
        context: CallContext,
    ) -> impl Future<Output = Result<Self::Output, ToolError>> + Send;
}

/// Checks a tool's name and description while the program is built.
pub const fn check(name: &str, description: &str) {
    let name = name.as_bytes();
    assert!(
        !name.is_empty() && name.len() <= 128,
        "a tool's name needs 1 to 128 characters"
    );
    let mut at = 0;
    while at < name.len() {
        let ok = name[at].is_ascii_alphanumeric() || matches!(name[at], b'_' | b'-' | b'.');
        assert!(
            ok,
            "a tool's name may hold only letters, digits, '_', '-', and '.'"
        );
        at += 1;
    }
    assert!(
        !description.trim_ascii().is_empty(),
        "a tool needs a description"
    );
}
