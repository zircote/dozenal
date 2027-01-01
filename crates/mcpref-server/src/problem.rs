//! Why the program stopped, for a person and for another program.

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use mcpref_core::LogError;
use serde::Serialize;
use serde_json::Value;

/// A file that cannot be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadFile {
    /// Where it is in the content folder.
    pub path: String,
    /// What is wrong with it.
    pub reason: String,
}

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
    /// The key that signs the state of a question cannot be used.
    #[error("the key in '{}' cannot be used: {reason}", path.display())]
    Key {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// The file adds no certificates.
    #[error("cannot use the certificates in '{}': {reason}", path.display())]
    Certificates {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// Some of the content cannot be served.
    #[error("cannot serve all of the content in '{}':{}", folder.display(), list(files))]
    Content {
        /// The content folder.
        folder: PathBuf,
        /// Every bad file.
        files: Vec<BadFile>,
    },
    // only: content-oci
    /// The mounts cannot be used as the operator wrote them.
    #[error("cannot use the mounts:{}", lines(faults))]
    Mounts {
        /// Each fault, with its mount.
        faults: Vec<String>,
    },
    /// An artifact is not what its mount names, or cannot be read.
    #[error("cannot load the artifacts:{}", lines(faults))]
    Artifacts {
        /// Each fault, with its domain.
        faults: Vec<String>,
    },
    /// Some of the content of a mount cannot be served.
    #[error("cannot serve all of the content of the mounts:{}", list(files))]
    MountContent {
        /// Every bad file, with its mount.
        files: Vec<BadFile>,
    },
    /// A mount gives a name or a URI that another source gives too.
    #[error("a mount and another source both give {what}: one of them would hide the other")]
    Clash {
        /// What both give, such as a resource with its URI.
        what: String,
    },
    /// Mounting at run time cannot be turned on as the options say.
    #[error("cannot turn on mounting at run time: {reason}")]
    RuntimeMounts {
        /// What is missing, or what does not fit.
        reason: String,
    },
    // end: content-oci
    /// Tools that write are on, with no place for the audit log.
    #[error("--allow-writes needs --audit-file, so that every change is recorded")]
    NoAuditFile,
    /// The server signs what clients keep, and other copies of it could not check that.
    #[error(
        "this transport needs --state-key-file, so that every copy of the server has the same key"
    )]
    NoStateKey,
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
    /// The server card cannot say where clients connect.
    NoPublicUrl,
    /// Traces cannot be sent as the settings say.
    Traces,
    /// Others could read the metrics.
    OpenMetrics,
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
                "use only addresses of this computer, turn authorization on, or add --allow-no-authorization to accept the risk",
            ),
            Self::NoHttps => (
                "https-missing",
                "Requests would not be encrypted",
                400,
                2,
                "give the https address of the proxy with --public-url, or add --allow-plain-http to accept the risk",
            ),
            Self::NoPublicUrl => (
                "public-url-missing",
                "The server card has no address",
                400,
                2,
                "give the address that clients use with --public-url",
            ),
            Self::Traces => (
                "traces-invalid",
                "Traces cannot be sent with these settings",
                400,
                2,
                "use https for a collector that needs headers, and check the variables that start with OTEL_",
            ),
            Self::OpenMetrics => (
                "metrics-open",
                "The metrics would be open to others",
                400,
                2,
                "use an address of this computer, or add --allow-open-metrics to accept the risk",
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

    /// The file adds no certificates.
    pub fn certificates(path: &Path, reason: &dyn Error) -> Self {
        Self::Certificates {
            path: path.to_owned(),
            reason: reason.to_string(),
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

const CONTENT: About = (
    "content-invalid",
    "Some of the content cannot be served",
    400,
    4,
    "correct each file, or add --skip-bad-content to start without them",
);

// only: content-oci
/// A file of a mount is corrected as a file of the content folder is.
const MOUNT_CONTENT: About = CONTENT;

const CLASH: About = (
    "content-clash",
    "Two sources give one name",
    400,
    2,
    "give the mount another domain, or rename the file in the content folder",
);

const MOUNTS: About = (
    "mount-invalid",
    "A mount cannot be used",
    400,
    2,
    "correct each mount; the reference page of mounts lists the keys and the rules",
);

const ARTIFACTS: About = (
    "artifact-invalid",
    "An artifact cannot be loaded",
    400,
    4,
    "name the digest that the layout lists, build the artifact again, or raise a limit; --skip-bad-content does not help",
);

const RUNTIME_MOUNTS: About = (
    "runtime-mounts-refused",
    "Mounting at run time cannot be turned on",
    400,
    2,
    "name a folder of layouts with --runtime-source, add --allow-writes with --audit-file, and use the transport stdio, or http with --single-instance and --issuer; or leave out --allow-runtime-mounts",
);
// end: content-oci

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
            Self::Key { .. } => (
                "key-invalid",
                "The key cannot be used",
                400,
                4,
                "make a new one, for example with `openssl rand -hex 32`",
            ),
            Self::Certificates { .. } => (
                "certificates-invalid",
                "The certificates cannot be used",
                400,
                4,
                "give a PEM file that this user may read, with certificates and nothing else",
            ),
            Self::Content { .. } => CONTENT,
            // only: content-oci
            Self::Mounts { .. } => MOUNTS,
            Self::Artifacts { .. } => ARTIFACTS,
            Self::MountContent { .. } => MOUNT_CONTENT,
            Self::Clash { .. } => CLASH,
            Self::RuntimeMounts { .. } => RUNTIME_MOUNTS,
            // end: content-oci
            Self::NoAuditFile => (
                "audit-file-missing",
                "No place for the audit log",
                400,
                2,
                "add --audit-file PATH, or leave out --allow-writes",
            ),
            Self::NoStateKey => (
                "state-key-missing",
                "No key for the state of a question",
                400,
                2,
                "make a key with `openssl rand -hex 32`, and name its file with --state-key-file",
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

/// One line for each file.
fn list(files: &[BadFile]) -> String {
    let line = |file: &BadFile| format!("\n  {}: {}", file.path, file.reason);
    files.iter().map(line).collect()
}

// only: content-oci
/// One line for each fault.
fn lines(faults: &[String]) -> String {
    let mut lines = String::new();
    for fault in faults {
        lines.push_str("\n  ");
        lines.push_str(fault);
    }
    lines
}
// end: content-oci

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
