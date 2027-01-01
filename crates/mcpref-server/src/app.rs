//! The entry point for the crate that builds a program from this server.

use std::fmt;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use clap::{ArgMatches, Command};

use crate::{Feature, Problem, StartError, cli, start};

/// How long the program waits for somebody to read why it stopped.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// The longest name of a project.
const NAME_LIMIT: usize = 40;

/// The longest namespace.
const NAMESPACE_LIMIT: usize = 100;

/// The longest description, in characters.
const DESCRIPTION_LIMIT: usize = 100;

/// A server with the name and the parts that a project gives it.
///
/// The program's crate of a project makes one and calls [`App::main`]. The values follow the rules for the
/// answers of a new project. A value that breaks them stops [`App::run`] and [`App::main`], which say which
/// one it is.
///
/// ```
/// let app = mcpref_server::App::new("com.example", "weather", "Forecasts for hikers", "1.0.0");
/// assert_eq!(app.name(), "weather");
/// ```
#[derive(Clone)]
pub struct App {
    namespace: &'static str,
    name: &'static str,
    description: &'static str,
    version: &'static str,
    /// The name in upper case, with `_` for each `-`: the start of the program's environment variables.
    prefix: String,
    /// The functions that add the project's own tools.
    #[cfg(feature = "tools")]
    pub(crate) tools: Vec<fn(&mut mcpref_tools::Registry)>,
    /// The functions that add the project's own events.
    #[cfg(feature = "events")]
    pub(crate) events: Vec<fn(&mut mcpref_events::Registry)>,
    /// The features that the project adds, after those of the template.
    features: Vec<&'static dyn Feature>,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("namespace", &self.namespace)
            .field("name", &self.name)
            .field("description", &self.description)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl App {
    /// Takes the namespace, which is a domain in reverse, the name of the project, what the server does, and
    /// the version of the program.
    pub fn new(
        namespace: &'static str,
        name: &'static str,
        description: &'static str,
        version: &'static str,
    ) -> Self {
        Self {
            namespace,
            name,
            description,
            version,
            prefix: name.replace('-', "_").to_ascii_uppercase(),
            #[cfg(feature = "tools")]
            tools: Vec::new(),
            #[cfg(feature = "events")]
            events: Vec::new(),
            features: Vec::new(),
        }
    }

    /// Adds the tools of a crate of the project, by its function `register`.
    #[cfg(feature = "tools")]
    #[must_use]
    pub fn tools(mut self, register: fn(&mut mcpref_tools::Registry)) -> Self {
        self.tools.push(register);
        self
    }

    /// Adds the events of a crate of the project, by its function `register`.
    #[cfg(feature = "events")]
    #[must_use]
    pub fn events(mut self, register: fn(&mut mcpref_events::Registry)) -> Self {
        self.events.push(register);
        self
    }

    /// Adds a feature of the project. It joins the server after the features of the template, in the
    /// order in which the project adds them.
    #[must_use]
    pub fn feature(mut self, feature: &'static dyn Feature) -> Self {
        self.features.push(feature);
        self
    }

    /// Every feature that is built in: those of the template first, then the project's own.
    pub(crate) fn features(&self) -> impl Iterator<Item = &'static dyn Feature> {
        let own = self.features.iter();
        crate::features::FEATURES.iter().chain(own).copied()
    }

    /// The namespace: a domain in reverse.
    pub const fn namespace(&self) -> &'static str {
        self.namespace
    }

    /// The name of the project, which the help, `server/discover`, and the traces show.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// What the server does.
    pub const fn description(&self) -> &'static str {
        self.description
    }

    /// The version of the program.
    pub const fn version(&self) -> &'static str {
        self.version
    }

    /// The name of an environment variable of this program: the project's name in upper case with `_` for
    /// each `-`, then `_` and `suffix`.
    ///
    /// A feature calls this in [`Feature::options`](crate::Feature::options), so that its variables carry
    /// the name of the project and not that of the template.
    ///
    /// ```
    /// let app = mcpref_server::App::new("com.example", "trail-notes", "Notes for hikers", "1.0.0");
    /// assert_eq!(app.variable("MOUNT"), "TRAIL_NOTES_MOUNT");
    /// ```
    pub fn variable(&self, suffix: &str) -> String {
        format!("{}_{suffix}", self.prefix)
    }

    /// Every tool that is built in, on or off.
    #[cfg(feature = "tools")]
    pub fn registry(&self) -> mcpref_tools::Registry {
        crate::features::tools::registry(self)
    }

    /// The command line, with one command for each transport that is built in.
    pub fn command(&self) -> Command {
        cli::command(self)
    }

    /// Runs the server until the client leaves or the system asks it to stop.
    pub fn run(&self, matches: &ArgMatches) -> Result<(), StartError> {
        self.check()?;
        start::run(self, matches)
    }

    /// Reads the command line, runs the server, and reports why it stopped. It ends the program itself
    /// after it showed the help or the version.
    pub fn main(&self) -> ExitCode {
        let result = self.check().and_then(|()| self.ask());
        let Err(error) = result else {
            return ExitCode::SUCCESS;
        };
        let problem = Problem::from(&error);
        let text = if std::io::stderr().is_terminal() {
            problem.to_string()
        } else {
            serde_json::to_string(&problem).unwrap_or_else(|_| problem.to_string())
        };
        let (done, wait) = channel();
        thread::spawn(move || {
            // There is nowhere left to report a failure to write this.
            let _ = writeln!(std::io::stderr(), "{text}");
            let _ = done.send(());
        });
        // If nobody reads it, the program still has to end.
        let _ = wait.recv_timeout(LAST_WORDS);
        ExitCode::from(problem.exit_code)
    }

    fn ask(&self) -> Result<(), StartError> {
        match self.command().try_get_matches() {
            Ok(matches) => start::run(self, &matches),
            Err(error) if error.use_stderr() => Err(StartError::usage(&error)),
            // The help or the version, which are not errors.
            Err(answer) => answer.exit(),
        }
    }

    /// Refuses the values that the questions for a new project refuse.
    fn check(&self) -> Result<(), StartError> {
        let refuse = |value, given: &str, reason| StartError::Identity {
            value,
            given: given.to_owned(),
            reason,
        };
        if !is_name(self.name) {
            let reason = "use at most 40 lower-case letters, digits, and single hyphens, and start with a letter";
            return Err(refuse("name", self.name, reason));
        }
        if !is_namespace(self.namespace) {
            let reason =
                "use a domain in reverse, such as com.example, with at most 100 characters";
            return Err(refuse("namespace", self.namespace, reason));
        }
        let length = self.description.chars().count();
        if length == 0 || length > DESCRIPTION_LIMIT {
            let reason = "use 1 to 100 characters";
            return Err(refuse("description", self.description, reason));
        }
        if self.description.chars().any(is_invisible) {
            let reason = "it has a line break or an invisible character";
            return Err(refuse("description", self.description, reason));
        }
        Ok(())
    }
}

const fn is_plain(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

/// Whether Cargo could use the text as the name of a crate, by the rule for the name of a new project.
fn is_name(text: &str) -> bool {
    let is_part = |part: &str| !part.is_empty() && part.chars().all(is_plain);
    text.len() <= NAME_LIMIT
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.split('-').all(is_part)
}

/// Whether the text is a domain in reverse, with two parts or more.
fn is_namespace(text: &str) -> bool {
    let is_label = |label: &str| {
        let inside = label.chars().all(|c| is_plain(c) || c == '-');
        !label.is_empty() && inside && !label.starts_with('-') && !label.ends_with('-')
    };
    text.len() <= NAMESPACE_LIMIT && text.contains('.') && text.split('.').all(is_label)
}

/// Whether nobody could see the character, or it ends a line. Rust knows no list of the characters that
/// Unicode has not given a meaning yet, so those pass.
fn is_invisible(c: char) -> bool {
    let code = u32::from(c);
    let is_format = matches!(
        code,
        0xAD | 0x600..=0x605
            | 0x61C
            | 0x6DD
            | 0x70F
            | 0x890..=0x891
            | 0x8E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    );
    let is_private = matches!(code, 0xE000..=0xF8FF | 0xF_0000..=0x10_FFFF);
    c.is_control() || is_format || is_private
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_follows_the_rule_for_a_new_project() {
        for good in ["weather", "trail-notes", "a1-2b"] {
            assert!(is_name(good), "{good}");
        }
        let long = "x".repeat(41);
        for bad in ["", "Weather", "1st", "a--b", "a-", "-a", "a_b", &long] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_namespace_is_a_domain_in_reverse() {
        for good in ["com.example", "org.example.tools-team", "io.github.a1"] {
            assert!(is_namespace(good), "{good}");
        }
        let long = format!("com.{}", "x".repeat(97));
        for bad in [
            "",
            "com",
            "not a domain",
            "com..example",
            "com.-a",
            "com.a-",
            "Com.example",
            &long,
        ] {
            assert!(!is_namespace(bad), "{bad}");
        }
    }

    #[test]
    fn a_character_that_nobody_sees_is_found() {
        for hidden in [
            '\n', '\u{202E}', '\u{2028}', '\u{2029}', '\u{FEFF}', '\u{E000}', '\u{0}',
        ] {
            assert!(is_invisible(hidden), "{hidden:?}");
        }
        assert!(!"It's \"quick\" é 🦀".chars().any(is_invisible));
    }
}
