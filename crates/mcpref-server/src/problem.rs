//! Why the program stopped, for a person and for another program.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use mcpref_core::LogError;
use serde::Serialize;
use serde_json::Value;

/// Why the server did not start, or stopped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StartError {
    /// The command line has a mistake.
    #[error("{message}")]
    Usage {
        /// What is wrong with it.
        message: String,
    },
    /// The log and the audit log would be mixed in one file.
    #[error("the log and the audit log both lead to '{}'", path.display())]
    SameFile {
        /// The file.
        path: PathBuf,
    },
    /// A log would be mixed with the messages of the protocol.
    #[error("'{}' leads to standard output, which carries the messages to the client", path.display())]
    OnOutput {
        /// The file.
        path: PathBuf,
    },
    /// The log or audit file cannot be used.
    #[error("cannot open '{}': {source}", path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: io::Error,
    },
    /// Tools that write are on, with no place for the audit log.
    #[error("--allow-writes needs --audit-file, so that every change is recorded")]
    NoAuditFile,
    /// The server cannot be reached safely over the network, or not at all.
    #[error("{source}")]
    Network {
        /// What is wrong.
        kind: NetworkFault,
        /// The cause, from the transport.
        source: Box<dyn Error + Send + Sync>,
    },
    /// The program's crate gave a name, a namespace, or a description that cannot be used.
    #[error("the {value} '{given}' of this program cannot be used: {reason}")]
    Identity {
        /// Which value: the name, the namespace, or the description.
        value: &'static str,
        /// What the program's crate gave.
        given: String,
        /// The rule that it breaks.
        reason: &'static str,
    },
    /// The program was built with no transport.
    #[error("this program was built with no transport, so no client can connect")]
    NoTransport,
    /// The connection to the client failed.
    #[error("{source}")]
    Connection {
        /// The cause, from the transport.
        source: Box<dyn Error + Send + Sync>,
    },
    /// The server stopped because of a mistake in the program.
    #[error("{source}")]
    Fault {
        /// The cause, from the transport.
        source: Box<dyn Error + Send + Sync>,
    },
    /// The features do not fit together, or one of them is not valid.
    #[error("{source}")]
    Parts {
        /// The cause, from the feature.
        source: Box<dyn Error + Send + Sync>,
    },
    /// Logging could not start.
    #[error(transparent)]
    Log(#[from] LogError),
    /// The operating system refused to give the program what it needs.
    #[error("cannot start the runtime: {source}")]
    Runtime {
        /// The cause.
        source: io::Error,
    },
}

/// Why the server cannot be reached over the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NetworkFault {
    /// Anyone who reaches the server could use it.
    NoAuthorization,
    /// Requests would cross a network in clear text.
    NoHttps,
    /// The address cannot be used.
    Address,
}

/// The end of the problem's address, its title, HTTP status, exit code, and fix.
type About = (&'static str, &'static str, u16, u8, &'static str);

impl NetworkFault {
    const fn about(self) -> About {
        match self {
            Self::NoAuthorization => (
                "authorization-missing",
                "The server would be open to anyone",
                400,
                2,
                "use only addresses of this computer, put an authenticating reverse proxy in front, or add --allow-no-authorization to accept the risk",
            ),
            Self::NoHttps => (
                "https-missing",
                "Requests would not be encrypted",
                400,
                2,
                "give the https address of the proxy with --public-url, or add --allow-plain-http to accept the risk",
            ),
            Self::Address => (
                "address-unusable",
                "The address cannot be used",
                500,
                5,
                "stop the other program that uses the port, or choose another address",
            ),
        }
    }
}

impl StartError {
    /// The command line has a mistake. The advice that `clap` adds is left out, because a problem has its
    /// own.
    pub fn usage(error: &clap::Error) -> Self {
        let text = error.render().to_string();
        let text = text.split("\n\nUsage:").next().unwrap_or_default();
        let text = text.split("\n\nFor more information").next();
        let text = text.unwrap_or_default();
        let text = text.strip_prefix("error:").unwrap_or(text);
        Self::Usage {
            message: text.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }

    /// The connection to the client failed.
    pub fn connection(source: impl Error + Send + Sync + 'static) -> Self {
        Self::Connection {
            source: Box::new(source),
        }
    }

    /// The server stopped because of a mistake in the program.
    pub fn fault(source: impl Error + Send + Sync + 'static) -> Self {
        Self::Fault {
            source: Box::new(source),
        }
    }

    /// The features do not fit together, or one of them is not valid.
    pub fn parts(source: impl Error + Send + Sync + 'static) -> Self {
        Self::Parts {
            source: Box::new(source),
        }
    }
}

/// The same, as RFC 9457 problem details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Problem {
    /// The address of the page about this type of problem.
    #[serde(rename = "type")]
    pub kind: String,
    /// The same for every problem of this type.
    pub title: &'static str,
    /// The closest HTTP status.
    pub status: u16,
    /// What happened this time.
    pub detail: String,
    /// The exit code of the program.
    pub exit_code: u8,
    /// How many seconds to wait before trying again, or `None` when that will not help.
    pub retry_after: Option<u64>,
    /// What to do.
    pub suggested_fix: Fix,
    /// Edits that a tool could apply. There are none.
    pub code_actions: Vec<Value>,
}

/// What to do about a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Fix {
    /// The advice.
    pub description: &'static str,
    /// How sure the advice is.
    pub applicability: &'static str,
}

const ON_OUTPUT: About = (
    "output-shared",
    "A log would go to standard output",
    400,
    2,
    "give --log-file or --audit-file a file of its own",
);

const IDENTITY: About = (
    "identity-invalid",
    "The program's own name cannot be used",
    500,
    70,
    "correct the name, the namespace, or the description in the program's crate",
);

impl StartError {
    const fn about(&self) -> About {
        match self {
            Self::Usage { .. } => (
                "usage-invalid",
                "The command line has a mistake",
                400,
                2,
                "correct the option; `--help` after the command lists them all",
            ),
            Self::SameFile { .. } => (
                "files-shared",
                "Two logs share a file",
                400,
                2,
                "give --log-file and --audit-file different files",
            ),
            Self::OnOutput { .. } => ON_OUTPUT,
            Self::File { .. } => (
                "file-unusable",
                "A file cannot be used",
                400,
                4,
                "check that the folder exists and that this user may write to the file",
            ),
            Self::NoAuditFile => (
                "audit-file-missing",
                "No place for the audit log",
                400,
                2,
                "add --audit-file PATH, or leave out --allow-writes",
            ),
            Self::Network { kind, .. } => kind.about(),
            Self::NoTransport => (
                "no-transport",
                "No transport is built in",
                500,
                70,
                "build the program with a transport, such as the Cargo feature `stdio` or `http`",
            ),
            Self::Identity { .. } => IDENTITY,
            Self::Connection { .. } => (
                "connection-failed",
                "The connection failed",
                502,
                5,
                "check that the client speaks MCP 2026-07-28 over this transport",
            ),
            Self::Fault { .. } => (
                "server-fault",
                "The server has a fault",
                500,
                70,
                "start the server again, and report it with the last lines of the log",
            ),
            Self::Parts { .. } => (
                "parts-invalid",
                "The parts of this server do not fit together",
                500,
                70,
                "correct the source code of the server; `just check` finds this before a release",
            ),
            Self::Log(_) | Self::Runtime { .. } => (
                "start-failed",
                "The program could not start",
                500,
                70,
                "try again, and report it if it happens each time",
            ),
        }
    }
}

impl From<&StartError> for Problem {
    fn from(error: &StartError) -> Self {
        let (slug, title, status, exit_code, fix) = error.about();
        Self {
            kind: page(env!("CARGO_PKG_REPOSITORY"), slug),
            title,
            status,
            detail: error.to_string(),
            exit_code,
            retry_after: None,
            suggested_fix: Fix {
                description: fix,
                applicability: "maybe_incorrect",
            },
            code_actions: Vec::new(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Error: {}\n  Fix: {}",
            self.detail, self.suggested_fix.description
        )
    }
}

/// The address of a section on the errors page. Without a repository it is relative, which RFC 9457
/// allows.
fn page(repository: &str, slug: &str) -> String {
    let page = format!("docs/reference/errors.md#{slug}");
    if repository.is_empty() {
        page
    } else {
        format!("{repository}/blob/main/{page}")
    }
}
