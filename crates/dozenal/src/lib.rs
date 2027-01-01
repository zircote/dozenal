//! This project's server: its name, and what it adds to the server of the template.

use mcpref_server::App;

/// The namespace: a domain that you control, in reverse.
const NAMESPACE: &str = "com.zircote";

/// The name that clients see.
const NAME: &str = "dozenal";

/// What the server does, in at most 100 characters.
const DESCRIPTION: &str =
    "Duodecimal (base-12) number, text-word, string-blob, and dozenal assistant";

/// What this project adds to the server, one entry for each crate of its own.
const OWN: &[fn(App) -> App] = &[
    #[cfg(feature = "tools")]
    |app| app.tools(dozenal_custom::register),
];

/// The server, with this project's name and everything that it adds.
pub fn app() -> App {
    let app = App::new(NAMESPACE, NAME, DESCRIPTION, env!("CARGO_PKG_VERSION"));
    OWN.iter().fold(app, |app, add| add(app))
}
