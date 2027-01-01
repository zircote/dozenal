//! What the author of a tool writes.

use std::marker::PhantomData;
use std::sync::Arc;

use mcpref_tools::{Ended, Linked, Output, ToolError};
use rmcp::model::{CallToolResult, JsonObject, MetaObject, Resource, ResourceContents};
use serde_json::{Value, json};

use crate::check::check;

/// The only kind of page that the extension has so far.
const MIME_TYPE: &str = "text/html;profile=mcp-app";

/// A page that shows the result of a tool. It is part of the program, so nobody can change it while the server
/// runs.
///
/// ```
/// # use mcpref_apps::{Page, Shown};
/// # use mcpref_core::CallContext;
/// # use mcpref_tools::{ReadTool, Text, ToolError};
/// # #[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
/// # struct Nothing {}
/// struct Forecast;
///
/// impl Page for Forecast {
///     const URI: &'static str = "ui://weather/forecast";
///     const NAME: &'static str = "forecast";
///     const DESCRIPTION: &'static str = "Shows the forecast.";
///     const HTML: &'static str = "<!doctype html><title>Forecast</title>";
/// }
///
/// # struct GetForecast;
/// # impl ReadTool for GetForecast {
/// #     const NAME: &'static str = "weather_get_forecast";
/// #     const DESCRIPTION: &'static str = "Gets the forecast.";
/// #     type Input = Nothing;
///     type Output = Shown<Forecast, Text>;
/// #     fn sample() -> Nothing { Nothing {} }
///
///     async fn run(&self, _: Nothing, _: CallContext) -> Result<Shown<Forecast, Text>, ToolError> {
///         Ok(Shown::new(Text("sunny".to_owned())))
///     }
/// # }
/// # mcpref_tools::Registry::new().read(GetForecast);
/// ```
pub trait Page: 'static {
    /// The address, such as `ui://weather/forecast`. Each page has its own.
    const URI: &'static str;
    /// A short name.
    const NAME: &'static str;
    /// What the page shows.
    const DESCRIPTION: &'static str;
    /// The whole page, which starts with `<!doctype html>`. Use `include_str!` to keep it in a file.
    const HTML: &'static str;
    /// What the page may do. Without this, it reaches nothing.
    const SETTINGS: Settings = Settings::NONE;
}

/// What a page asks the client for. The client can allow less.
///
/// It does not compile with an origin that stands for every site, or that is not encrypted:
///
/// ```compile_fail,E0080
/// # use mcpref_apps::{Page, Settings, Shown};
/// # use mcpref_tools::{Output, Text};
/// struct Open;
///
/// impl Page for Open {
///     const URI: &'static str = "ui://weather/open";
///     const NAME: &'static str = "open";
///     const DESCRIPTION: &'static str = "Reaches every site.";
///     const HTML: &'static str = "<!doctype html>";
///     const SETTINGS: Settings = Settings { connect: &["*"], ..Settings::NONE };
/// }
/// # Shown::<Open, Text>::linked();
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// The origins that scripts may send requests to, such as `https://api.example.com`.
    pub connect: &'static [&'static str],
    /// The origins of images, scripts, styles, fonts, and media.
    pub load: &'static [&'static str],
    /// The origins of pages inside this one.
    pub frames: &'static [&'static str],
    /// The origins that a `<base>` may name.
    pub bases: &'static [&'static str],
    /// What the browser asks the user for.
    pub permissions: &'static [Permission],
    /// An origin of its own, in the form that the client's documentation gives.
    pub domain: Option<&'static str>,
    /// Whether the client draws a border. Without this, the client decides.
    pub border: Option<bool>,
}

impl Settings {
    /// Nothing. Start from this, and add what the page needs.
    pub const NONE: Self = Self {
        connect: &[],
        load: &[],
        frames: &[],
        bases: &[],
        permissions: &[],
        domain: None,
        border: None,
    };

    fn to_meta(self) -> MetaObject {
        let mut csp = JsonObject::new();
        for (name, origins) in [
            ("connectDomains", self.connect),
            ("resourceDomains", self.load),
            ("frameDomains", self.frames),
            ("baseUriDomains", self.bases),
        ] {
            if !origins.is_empty() {
                csp.insert(name.to_owned(), json!(origins));
            }
        }
        let permissions = self.permissions.iter().map(|one| (one.name(), json!({})));
        let permissions: JsonObject = permissions.collect();
        let mut ui = JsonObject::new();
        if !csp.is_empty() {
            ui.insert("csp".to_owned(), csp.into());
        }
        if !permissions.is_empty() {
            ui.insert("permissions".to_owned(), permissions.into());
        }
        if let Some(domain) = self.domain {
            ui.insert("domain".to_owned(), json!(domain));
        }
        if let Some(border) = self.border {
            ui.insert("prefersBorder".to_owned(), json!(border));
        }
        meta(ui.into())
    }
}

/// Something that the browser lets a page use only when it is allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// The camera.
    Camera,
    /// The microphone.
    Microphone,
    /// Where the user is.
    Geolocation,
    /// To put something on the clipboard.
    ClipboardWrite,
}

impl Permission {
    fn name(self) -> String {
        let name = match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Geolocation => "geolocation",
            Self::ClipboardWrite => "clipboardWrite",
        };
        name.to_owned()
    }
}

fn meta(ui: Value) -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert("ui".to_owned(), ui);
    meta
}

/// What a tool with this page links to. `seen_by` says who may call the tool.
fn link<P: Page>(seen_by: &[&str]) -> Linked {
    const { check(P::URI, P::HTML, &P::SETTINGS) };
    let about = P::SETTINGS.to_meta();
    let mut resource = Resource::new(P::URI, P::NAME)
        .with_description(P::DESCRIPTION)
        .with_mime_type(MIME_TYPE);
    resource.size = u64::try_from(P::HTML.len()).ok();
    resource.meta = Some(about.clone());
    let contents = ResourceContents::text(P::HTML, P::URI)
        .with_mime_type(MIME_TYPE)
        .with_meta(about);
    let tool = meta(json!({"resourceUri": P::URI, "visibility": seen_by}));
    Linked {
        meta: tool,
        resource,
        contents,
    }
}

/// A result that a page shows. The result itself has to make sense without the page, because not every client
/// has pages, and the model reads only the result.
pub struct Shown<P, O>(O, PhantomData<fn() -> P>);

/// The result of a tool that only a page calls, such as one that loads the next part. Clients with pages do not
/// offer the tool to the model. Others do, so it has to be as safe as any other tool.
pub struct OnlyForPage<P, O>(O, PhantomData<fn() -> P>);

macro_rules! output {
    ($name:ident, $seen_by:expr) => {
        impl<P: Page, O: Output> $name<P, O> {
            /// Adds the page to the result.
            pub const fn new(result: O) -> Self {
                Self(result, PhantomData)
            }
        }

        impl<P: Page, O: Output> Output for $name<P, O> {
            const IS_TASK: bool = O::IS_TASK;

            fn schema() -> Option<Arc<JsonObject>> {
                O::schema()
            }

            fn linked() -> Option<Linked> {
                Some(link::<P>($seen_by))
            }

            fn into_result(self) -> Result<CallToolResult, ToolError> {
                self.0.into_result()
            }

            fn into_end(self) -> Result<Ended, ToolError> {
                self.0.into_end()
            }
        }
    };
}

output!(Shown, &["model", "app"]);
output!(OnlyForPage, &["app"]);
