//! Joins the OCI artifacts that an operator names to the program.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::builder::BoolishValueParser;
use clap::parser::ValueSource;
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Args, Command, FromArgMatches};
use mcpref_content::Refused;
use mcpref_content_oci::{
    Domain, Domains, Key, Kind, Limits, Make, Mount, Mounts, OciError, Sources,
};
// only: tools
#[cfg(feature = "tools")]
use mcpref_content_oci::Runtime;
// end: tools
use mcpref_core::log::Event;
use mcpref_core::{BuildError, ServerBuilder};
use tracing::Level;

use crate::{App, BadFile, Feature, StartError, Transport};

/// The kinds of content that this program can serve from a mount, each with the crate that serves it.
const MAKERS: &[(Kind, Make)] = &[
    // only: prompts
    #[cfg(feature = "prompts")]
    (Kind::Prompts, |kind, files, _| {
        let (found, refused) = mcpref_prompts::Prompts::new(kind, files);
        (
            mcpref_content_oci::Served::prompts(Arc::new(found)),
            refused,
        )
    }),
    // end: prompts
    // only: resources
    #[cfg(feature = "resources")]
    (Kind::Resources, |kind, files, _| {
        let (found, refused) = mcpref_resources::Resources::new(kind, files);
        (
            mcpref_content_oci::Served::resources(Arc::new(found)),
            refused,
        )
    }),
    // end: resources
    // only: skills
    #[cfg(feature = "skills")]
    (Kind::Skills, |kind, files, lost| {
        let (found, refused) = mcpref_skills::Skills::new(kind, &files, lost);
        (mcpref_content_oci::Served::skills(Arc::new(found)), refused)
    }),
    // end: skills
];

/// The option that starts the server without bad content, as the content feature names it.
const SKIP: &str = "skip_bad_content";

/// The options that name content: the folder, and the mounts.
const SOURCES: &str = "content_sources";

/// The target of this program's own events, which `mcpref_core::log` writes and nothing else.
const EVENTS: &str = "mcpref::event";

/// The artifacts that the operator names, each with a mount.
pub struct Artifacts;

#[derive(Args)]
struct MountOptions {
    /// Load the OCI artifact that this mount names, such as
    /// type=oci,source=/layout@sha256:DIGEST,domain=handbook. Give the option once for each artifact. The
    /// variable is read only without the option, and has ';' between its mounts.
    #[arg(long, value_name = "MOUNT", hide_env_values = true)]
    mount: Vec<String>,
    /// Add the mounts of this TOML file, which has one [[mount]] table for each.
    #[arg(long, value_name = "FILE", hide_env_values = true)]
    mounts: Option<PathBuf>,
    /// The most artifacts at once.
    #[arg(long, value_name = "COUNT", default_value_t = Limits::DEFAULT.mounts)]
    max_mounts: usize,
    /// The most files in one artifact.
    #[arg(long, value_name = "COUNT", default_value_t = Limits::DEFAULT.files)]
    max_mount_files: usize,
    /// The most bytes in one artifact, after it is unpacked.
    #[arg(long, value_name = "BYTES", default_value_t = Limits::DEFAULT.bytes)]
    max_mount_bytes: u64,
    /// Let a client mount and unmount artifacts while the server runs. Needs --runtime-source and
    /// --allow-writes. Over a transport that several copies of the program can serve, such as http, it also
    /// needs --single-instance and authorization. The variable takes a yes or a no, such as true or false.
    #[arg(long)]
    allow_runtime_mounts: bool,
    /// State that one copy of the program serves the clients, so that a change in this copy reaches each of
    /// them. The variable takes a yes or a no, such as true or false.
    #[arg(long)]
    single_instance: bool,
    /// A source that a client may mount from while the server runs: a folder that holds layouts, or, in a
    /// program that fetches, a registry with a repository, which --mount-registry must allow too. Give the
    /// option once for each.
    #[arg(long, value_name = "PREFIX", requires = "allow_runtime_mounts")]
    runtime_source: Vec<String>,
    /// Require a cosign signature under the public key in this file on every artifact that is mounted while
    /// the server runs.
    #[arg(long, value_name = "FILE", requires = "allow_runtime_mounts")]
    runtime_key: Option<String>,
}

impl Feature for Artifacts {
    fn options(&self, app: &App, command: Command) -> Command {
        // The option of the content folder is for the content of a mount too. It asked for a folder, and now
        // asks for a folder or a mount. The content feature comes first, so the option is there.
        let skip = Arg::new(SKIP)
            .long("skip-bad-content")
            .action(ArgAction::SetTrue)
            .requires(SOURCES)
            .help("Start without the files that cannot be served, instead of stopping");
        let sources = ArgGroup::new(SOURCES)
            .args(["content", "mount", "mounts"])
            .multiple(true);
        #[cfg(feature = "content-oci-fetch")]
        let command = fetching::options(command);
        // The variables carry the name of the project, which only the program knows.
        MountOptions::augment_args(command)
            .mut_arg("mount", |arg| arg.env(app.variable("MOUNT")))
            .mut_arg("mounts", |arg| arg.env(app.variable("MOUNTS_FILE")))
            // A word that is neither a yes nor a no is an error, so a mistake never turns the switch on.
            .mut_arg("allow_runtime_mounts", |arg| {
                arg.env(app.variable("ALLOW_RUNTIME_MOUNTS"))
                    .value_parser(BoolishValueParser::new())
            })
            .mut_arg("single_instance", |arg| {
                arg.env(app.variable("SINGLE_INSTANCE"))
                    .value_parser(BoolishValueParser::new())
            })
            .mut_arg(SKIP, |_| skip)
            .group(sources)
    }

    fn check(&self, options: &ArgMatches, transport: &dyn Transport) -> Result<(), StartError> {
        let chosen = MountOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let refused = |reason: String| StartError::RuntimeMounts { reason };
        let is_asked_for = !chosen.runtime_source.is_empty() || chosen.runtime_key.is_some();
        if !chosen.allow_runtime_mounts && is_asked_for {
            // The variable can say no while an option for run time is given.
            return Err(refused(
                "an option for mounts at run time is given, and the variable turns them off"
                    .to_owned(),
            ));
        }
        if !chosen.allow_runtime_mounts {
            return Ok(());
        }
        let sources =
            Sources::new(&chosen.runtime_source).map_err(|fault| refused(fault.to_string()))?;
        // A registry among the sources needs what the fetch needs, or every later mount from it would fail.
        #[cfg(feature = "content-oci-fetch")]
        fetching::fits(options, &sources, chosen.runtime_key.is_some())?;
        #[cfg(not(feature = "content-oci-fetch"))]
        drop(sources);
        // A key that cannot be used would refuse every later mount, so it stops the start.
        if let Some(key) = &chosen.runtime_key {
            Key::read(Path::new(key)).map_err(|fault| refused(fault.to_string()))?;
        }
        if transport.is_shared() {
            shared(options, chosen.single_instance, transport.name()).map_err(refused)?;
        }
        // The two tools change what the server serves, so they are tools that write. The option of those
        // tools is there only when they are built in.
        let reason = match options.try_get_one::<bool>("allow_writes") {
            Ok(Some(true)) => return Ok(()),
            Ok(_) => {
                "the two tools change what is served, so they need --allow-writes and --audit-file"
            },
            Err(_) => {
                "this program was built without the Cargo feature 'tools', which the two tools need"
            },
        };
        Err(refused(reason.to_owned()))
    }

    fn add(
        &self,
        _: &App,
        options: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        let chosen = MountOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let limits = Limits::new(
            chosen.max_mounts,
            chosen.max_mount_files,
            chosen.max_mount_bytes,
        );
        let mounts = chosen.read(options)?.check(&limits).map_err(|faults| {
            let faults = faults.iter().map(ToString::to_string).collect();
            StartError::Mounts { faults }
        })?;
        if mounts.is_empty() && !chosen.allow_runtime_mounts {
            return Ok(builder);
        }
        #[cfg(feature = "content-oci-fetch")]
        let fetch = fetching::new(options, &mounts)?;
        // A mount of a registry is fetched first. Only a program that is built to fetch has such a mount.
        let load = |mount: &Mount| {
            #[cfg(feature = "content-oci-fetch")]
            if mount.registry.is_some() {
                return fetching::load(&fetch, mount, &limits);
            }
            Domain::load(mount, &limits, MAKERS)
        };
        let mut faults = Faults::default();
        let mut loaded = Vec::new();
        // Only domains that can change say so to the clients.
        let domains = Arc::new(if chosen.allow_runtime_mounts {
            Domains::reporting()
        } else {
            Domains::default()
        });
        for mount in &mounts {
            let added = load(mount).and_then(|(domain, refused)| {
                faults.refuse(&mount.domain, refused);
                loaded.push(Loaded::new(&mount.domain, &domain));
                domains.add(&mount.domain, domain)
            });
            if let Err(fault) = added {
                faults.add(&mount.domain, &fault);
            }
        }
        let skips = options.get_flag(SKIP);
        faults.settle(skips)?;
        let (joined, clash) = join(&builder, &domains);
        if let Some(what) = clash {
            return Err(StartError::Clash { what });
        }
        // only: tools
        #[cfg(feature = "tools")]
        if chosen.allow_runtime_mounts {
            let refused = |fault: OciError| StartError::RuntimeMounts {
                reason: fault.to_string(),
            };
            let sources = Sources::new(&chosen.runtime_source).map_err(refused)?;
            let runtime = Runtime::new(Arc::clone(&domains), limits, MAKERS, sources)
                .key(chosen.runtime_key)
                .skipping(skips);
            // The same fetch as at the start: its registries, its files, its folder, and its time limit.
            #[cfg(feature = "content-oci-fetch")]
            let runtime = runtime.fetch(fetch.clone());
            // The other sources are in the builder as it came, before the domains joined it.
            runtime_tools::start(runtime, builder);
        }
        // end: tools
        loaded.iter().for_each(Loaded::log);
        Ok(joined)
    }
}

/// Whether clients may change the mounts over a transport that several copies of the program can serve, or
/// why not. The operator has to say that one copy runs, and every caller has to have a token, because the
/// scope of a token is what keeps a caller from the two tools.
fn shared(options: &ArgMatches, is_single: bool, transport: &str) -> Result<(), String> {
    if !is_single {
        return Err(format!(
            "several copies of the program can serve one client over '{transport}', and a mount at run time lives in one copy only: if one copy runs, say so with --single-instance"
        ));
    }
    // The option of the issuers is there only in a program that is built with authorization.
    let is_guarded = options.try_contains_id("issuer").is_ok_and(|given| given);
    if is_guarded {
        return Ok(());
    }
    Err(format!(
        "over '{transport}' a mount at run time needs authorization, so that only a caller with the scope for writing can change what is served: name an issuer with --issuer"
    ))
}

/// The fetch from a registry, in a program that is built to fetch.
#[cfg(feature = "content-oci-fetch")]
mod fetching {
    use std::path::PathBuf;
    use std::time::Duration;

    use clap::{ArgMatches, Args, Command, FromArgMatches};
    use mcpref_content::Refused;
    use mcpref_content_oci::{Domain, Fetch, Limits, Mount, OciError, Sources};

    use super::MAKERS;
    use crate::StartError;

    /// How long a call of `mount_artifact` may take, in seconds, in a program that fetches. A fetch with
    /// its wait takes `--mount-fetch-seconds` at most, so that has to be less.
    pub(super) const CALL_SECONDS: u64 = 360;

    #[derive(Args)]
    struct FetchOptions {
        /// Allow a fetch from this registry: a host, with its port if it has one. Give the option once for
        /// each registry.
        #[arg(id = "mount_registry", long = "mount-registry", value_name = "HOST")]
        registry: Vec<String>,
        /// Make the folder of each fetch in this folder. The server removes it when the artifact is loaded.
        /// Without the option, it is the folder for temporary files of the system.
        #[arg(id = "mount_scratch", long = "mount-scratch", value_name = "FOLDER")]
        scratch: Option<PathBuf>,
        /// Give skopeo this file of registry credentials. The server never reads it.
        #[arg(id = "mount_auth_file", long = "mount-auth-file", value_name = "FILE")]
        auth_file: Option<PathBuf>,
        /// Give skopeo this signature policy in place of the policy of the system, for a mount without a key.
        /// For a mount with a key, the server writes the policy from that key, and does not use this file.
        #[arg(id = "mount_policy", long = "mount-policy", value_name = "FILE")]
        policy: Option<PathBuf>,
        /// Give skopeo this registries.d folder, which says where it finds signatures. Without it, the server
        /// writes one for a mount with a key.
        #[arg(
            id = "mount_registries_d",
            long = "mount-registries-d",
            value_name = "FOLDER"
        )]
        registries_d: Option<PathBuf>,
        /// Stop a fetch that takes longer than this.
        #[arg(
            id = "mount_fetch_seconds",
            long = "mount-fetch-seconds",
            value_name = "SECONDS",
            default_value_t = 300
        )]
        fetch_seconds: u64,
    }

    /// Adds the options of the fetch.
    pub(super) fn options(command: Command) -> Command {
        FetchOptions::augment_args(command)
    }

    /// Makes sure that a client can mount from each registry among the sources for run time. Such a
    /// registry has to be one that may be fetched from. A key or a policy of the operator has to say what
    /// skopeo accepts. And a fetch has to end before the call of the tool is given up.
    pub(super) fn fits(
        options: &ArgMatches,
        sources: &Sources,
        has_key: bool,
    ) -> Result<(), StartError> {
        let mut hosts = sources.registries().peekable();
        if hosts.peek().is_none() {
            return Ok(());
        }
        let chosen = FetchOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let allowed = Fetch::new(&chosen.registry, PathBuf::new());
        let reason = if let Some(host) = hosts.find(|host| !allowed.allows(host)) {
            format!(
                "a source for run time is at the registry '{host}', which is not allowed: name it with --mount-registry too"
            )
        } else if !has_key && chosen.policy.is_none() {
            "a source for run time is a registry, and nothing says which signatures count: name a key with --runtime-key, or a signature policy with --mount-policy".to_owned()
        } else if chosen.fetch_seconds >= CALL_SECONDS {
            format!(
                "a source for run time is a registry, and a call of mount_artifact is given up after {CALL_SECONDS} seconds: give --mount-fetch-seconds less than that"
            )
        } else {
            return Ok(());
        };
        Err(StartError::RuntimeMounts { reason })
    }

    /// What fetches, as the operator set it. A mount of a registry that may not be fetched stops the server
    /// here, before skopeo is started for any mount.
    pub(super) fn new(options: &ArgMatches, mounts: &[Mount]) -> Result<Fetch, StartError> {
        let chosen = FetchOptions::from_arg_matches(options).map_err(StartError::parts)?;
        let scratch = chosen.scratch.unwrap_or_else(std::env::temp_dir);
        let fetch = Fetch::new(&chosen.registry, scratch)
            .auth_file(chosen.auth_file)
            .policy(chosen.policy)
            .lookaside(chosen.registries_d)
            .time(Duration::from_secs(chosen.fetch_seconds));
        let of_a_registry = mounts.iter().filter(|mount| mount.registry.is_some());
        let faults: Vec<String> = of_a_registry
            .filter_map(|mount| {
                let fault = fetch.allow(mount).err()?;
                Some(format!(
                    "the mount of the domain '{}' cannot be used: {fault}",
                    mount.domain
                ))
            })
            .collect();
        if faults.is_empty() {
            Ok(fetch)
        } else {
            Err(StartError::Mounts { faults })
        }
    }

    /// Fetches a mount of a registry, and loads it as a mount of a folder. The folder of the fetch is
    /// removed when this returns, because everything that is served is in memory by then.
    pub(super) fn load(
        fetch: &Fetch,
        mount: &Mount,
        limits: &Limits,
    ) -> Result<(Domain, Vec<Refused>), OciError> {
        let fetched = fetch.fetch(mount, limits)?;
        Domain::load(fetched.mount(), limits, MAKERS)
    }
}

/// The builder with every domain in it, and what a domain gives that another source gives too.
fn join(builder: &ServerBuilder, domains: &Arc<Domains>) -> (ServerBuilder, Option<String>) {
    let serves = |kind| MAKERS.iter().any(|(built, _)| *built == kind);
    let mut joined = builder.clone();
    if serves(Kind::Resources) || serves(Kind::Skills) {
        joined = joined.resources(Arc::clone(domains) as _);
    }
    if serves(Kind::Prompts) {
        joined = joined.prompts(Arc::clone(domains) as _);
    }
    if serves(Kind::Skills) {
        joined = joined.skills(Arc::clone(domains) as _);
    }
    // The core finds a name that two providers give. This feature is the last one, so every other
    // provider is there. A fault that was there before the mounts is not theirs.
    let before = builder.clone().build().err();
    let what = match joined.clone().build().err() {
        after if after == before => None,
        Some(BuildError::ResourceTwice { uri }) => Some(format!("the resource '{uri}'")),
        Some(BuildError::PromptTwice { name }) => Some(format!("the prompt '{name}'")),
        Some(BuildError::SkillTwice { uri }) => Some(format!("the skill '{uri}'")),
        _ => None,
    };
    (joined, what)
}

// only: tools
/// The two tools that mount and unmount while the server runs.
#[cfg(feature = "tools")]
pub mod runtime_tools {
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};

    use clap::ArgMatches;
    use mcpref_content_oci::{Digest, Domains, MountRequest, OciError, Runtime, UnmountRequest};
    use mcpref_core::{CallContext, ServerBuilder};
    use mcpref_tools::{Registry, Text, ToolError, WriteTool};
    use tokio_util::sync::CancellationToken;

    /// What the two tools work on. The tools join the server before this feature does, because the tools
    /// come first in the list of features. So they find their work here, where this feature puts it before
    /// the first request is served. One program starts one server, so one place is enough.
    static WORK: OnceLock<Work> = OnceLock::new();

    struct Work {
        runtime: Runtime,
        /// The server without the domains, in which the core finds a name that two sources give.
        others: Mutex<ServerBuilder>,
    }

    /// Gives the two tools what they work on.
    pub(super) fn start(runtime: Runtime, others: ServerBuilder) {
        let work = Work {
            runtime,
            others: Mutex::new(others),
        };
        // A second start in one program would keep the first, which a program never does.
        let _ = WORK.set(work);
    }

    /// Adds the two tools, on or off.
    pub fn register(registry: &mut Registry) {
        registry
            .write(MountArtifact { is_real: true })
            .write(UnmountArtifact { is_real: true });
    }

    /// Adds the two tools if the operator turned them on.
    pub fn offer(options: &ArgMatches, registry: &mut Registry) {
        let is_on = options.try_get_one::<bool>("allow_runtime_mounts");
        if matches!(is_on, Ok(Some(true))) {
            register(registry);
        }
    }

    fn work() -> Result<&'static Work, ToolError> {
        let none = || ToolError::new("mounting at run time is not ready; try again in a moment");
        WORK.get().ok_or_else(none)
    }

    impl Work {
        /// Refuses a domain when the call was given up, or when another source of the server gives a
        /// name or a URI of the domain.
        fn last_check(
            &self,
            cancelled: &CancellationToken,
            alone: &Arc<Domains>,
        ) -> Result<(), OciError> {
            if cancelled.is_cancelled() {
                return Err(OciError::GivenUp);
            }
            let others =
                ServerBuilder::clone(&self.others.lock().unwrap_or_else(PoisonError::into_inner));
            let (_, clash) = super::join(&others, alone);
            clash.map_or(Ok(()), |what| Err(OciError::Clash { what }))
        }

        /// Mounts, unless the call was given up or another source gives a name of the mount.
        fn mount(
            &self,
            request: &MountRequest,
            cancelled: &CancellationToken,
        ) -> Result<Text, OciError> {
            let check = |alone: &Arc<Domains>| self.last_check(cancelled, alone);
            let mounted = self.runtime.mount(request, &check)?;
            let [prompts, resources, skills] = mounted.counts;
            Ok(Text(format!(
                "mounted the domain '{}' from {}: {prompts} files of prompts, {resources} of resources, and {skills} of skills; {} files were passed over. Read the lists again. The mount is lost when the server stops.",
                mounted.domain, mounted.digest, mounted.skipped
            )))
        }
    }

    /// The domain of a request for the audit log, if it is a name that a domain can have. Anything else
    /// could be private text.
    fn domain(written: &str) -> &str {
        let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if !written.is_empty() && written.len() <= 63 && written.chars().all(good) {
            written
        } else {
            "(no valid name)"
        }
    }

    /// What the audit log says that a call changes: the domain and the digest, and nothing else of the
    /// request.
    fn target(written: &str, digest: Option<Digest>) -> String {
        let digest = digest.map_or_else(|| "(no digest)".to_owned(), |digest| digest.to_string());
        format!("domain {} {digest}", domain(written))
    }

    /// An invented request that the rules accept.
    fn sample() -> MountRequest {
        MountRequest {
            source: format!("/layouts/sample@{}", Digest::of(b"invented")),
            domain: "sample".to_owned(),
            path: None,
            kind: None,
        }
    }

    struct MountArtifact {
        /// Whether it mounts. The stand-in of the safety tests does not.
        is_real: bool,
    }

    impl WriteTool for MountArtifact {
        const NAME: &'static str = "mount_artifact";
        const DESCRIPTION: &'static str = "Adds the prompts, resources, and skills of an OCI artifact \
            to this server under a new domain, until the server stops. Use it to bring in a pack of \
            content for the work at hand. The source is a layout folder under a folder that the \
            operator allows, or a registry with a repository that the operator allows, and ends \
            with `@sha256:` and the digest of the artifact. It returns the \
            domain, the digest, and how many files of each kind were added. Read the lists of \
            prompts, resources, and skills again afterwards.";
        const DESTRUCTIVE: bool = false;
        // Only a program that fetches reaches a registry.
        const OPEN_WORLD: bool = cfg!(feature = "content-oci-fetch");
        // A fetch from a registry takes longer than the half minute of a tool.
        #[cfg(feature = "content-oci-fetch")]
        const TIME_LIMIT: std::time::Duration =
            std::time::Duration::from_secs(super::fetching::CALL_SECONDS);
        type Input = MountRequest;
        type Output = Text;

        fn target(input: &MountRequest) -> String {
            let digest = input.source.rsplit_once('@');
            target(
                &input.domain,
                digest.and_then(|(_, digest)| digest.parse().ok()),
            )
        }

        fn stand_in() -> (Self, MountRequest) {
            (Self { is_real: false }, sample())
        }

        async fn run(&self, input: MountRequest, context: CallContext) -> Result<Text, ToolError> {
            if !self.is_real {
                return Ok(Text("a stand-in mounted nothing".to_owned()));
            }
            let work = work()?;
            // The artifact is read from disk, which must not hold up the other requests.
            let cancelled = context.cancelled.clone();
            let mounting = tokio::task::spawn_blocking(move || work.mount(&input, &cancelled));
            let stopped = |_| ToolError::new("the mount stopped early, and nothing was mounted");
            let mounted = mounting.await.map_err(stopped)?;
            mounted.map_err(|fault| ToolError::new(fault.to_string()))
        }
    }

    struct UnmountArtifact {
        /// Whether it unmounts. The stand-in of the safety tests does not.
        is_real: bool,
    }

    impl WriteTool for UnmountArtifact {
        const NAME: &'static str = "unmount_artifact";
        const DESCRIPTION: &'static str = "Removes a domain that `mount_artifact` added, with all its \
            prompts, resources, and skills. Use it when the work that needed them is done. It cannot \
            remove a domain that the operator gave when the server started. It returns the domain \
            and the digest of its artifact.";
        const OPEN_WORLD: bool = false;
        type Input = UnmountRequest;
        type Output = Text;

        fn target(input: &UnmountRequest) -> String {
            // The record is written before the change. The request keeps the digest that is named here, and
            // the change then removes that artifact or nothing.
            let work = WORK.get();
            target(
                &input.domain,
                work.and_then(|work| work.runtime.named(input)),
            )
        }

        fn stand_in() -> (Self, UnmountRequest) {
            let domain = sample().domain;
            (Self { is_real: false }, UnmountRequest::new(domain))
        }

        async fn run(&self, input: UnmountRequest, _: CallContext) -> Result<Text, ToolError> {
            if !self.is_real {
                return Ok(Text("a stand-in unmounted nothing".to_owned()));
            }
            let removed = work()?.runtime.unmount(&input);
            let digest = removed.map_err(|fault| ToolError::new(fault.to_string()))?;
            Ok(Text(format!(
                "removed the domain '{}', which held {digest}. Read the lists again.",
                input.domain
            )))
        }
    }
}
// end: tools

impl MountOptions {
    /// The mounts of every form: those of the arguments or of the variable, and then those of the file.
    fn read(&self, options: &ArgMatches) -> Result<Mounts, StartError> {
        let mut mounts = Mounts::default();
        // `clap` reads the variable only when the option is absent.
        let is_variable = options.value_source("mount") == Some(ValueSource::EnvVariable);
        for text in &self.mount {
            if is_variable {
                mounts.variable(text);
            } else {
                mounts.text(text);
            }
        }
        if let Some(path) = &self.mounts {
            let text = fs::read_to_string(path).map_err(|error| {
                let fault = format!(
                    "the file of mounts '{}' cannot be read: {error}",
                    path.display()
                );
                StartError::Mounts {
                    faults: vec![fault],
                }
            })?;
            mounts.file(&text);
        }
        Ok(mounts)
    }
}

/// What the log says about a mount that was loaded: nothing that its files hold.
struct Loaded {
    domain: String,
    digest: String,
    /// How many files it holds of each kind, in the order of [`Kind::ALL`].
    counts: [u64; 3],
}

impl Loaded {
    fn new(name: &str, domain: &Domain) -> Self {
        let count = |kind| u64::try_from(domain.count(kind)).unwrap_or(u64::MAX);
        Self {
            domain: name.to_owned(),
            digest: domain.digest().to_string(),
            counts: Kind::ALL.map(count),
        }
    }

    /// The event of the core has no place for a domain or a digest, so this one is written here. The log takes
    /// only texts and numbers from it, as from every event.
    fn log(&self) {
        let [prompts, resources, skills] = self.counts;
        tracing::event!(
            target: EVENTS,
            Level::INFO,
            event = "mount_loaded",
            domain = self.domain.as_str(),
            digest = self.digest.as_str(),
            prompts,
            resources,
            skills,
        );
    }
}

/// What stops the server, from every mount.
#[derive(Default)]
struct Faults {
    /// What the operator wrote is wrong.
    mounts: Vec<String>,
    /// An artifact is not what its digest names, or cannot be read.
    artifacts: Vec<String>,
    /// Content that cannot be served.
    files: Vec<BadFile>,
}

impl Faults {
    fn add(&mut self, domain: &str, fault: &OciError) {
        match fault {
            OciError::NoSuchPath { .. } | OciError::KindNotBuilt { .. } => {
                self.mounts.push(fault.to_string());
            },
            _ => self
                .artifacts
                .push(format!("the domain '{domain}': {fault}")),
        }
    }

    /// Keeps what a mount cannot serve, with its domain.
    fn refuse(&mut self, domain: &str, refused: Vec<Refused>) {
        self.files.extend(refused.into_iter().map(|file| BadFile {
            path: format!("mount '{domain}': {}", file.path),
            reason: file.reason,
        }));
    }

    /// Stops for a wrong mount first: the operator can correct it without a new artifact. Only content that
    /// cannot be served is passed over when the operator asks for that: a wrong mount, manifest, or digest
    /// always stops the server.
    fn settle(self, skip_bad_content: bool) -> Result<(), StartError> {
        if !self.mounts.is_empty() {
            return Err(StartError::Mounts {
                faults: self.mounts,
            });
        }
        if !self.artifacts.is_empty() {
            return Err(StartError::Artifacts {
                faults: self.artifacts,
            });
        }
        if self.files.is_empty() {
            return Ok(());
        }
        if skip_bad_content {
            let count = u64::try_from(self.files.len()).unwrap_or(u64::MAX);
            Event::new("content_skipped")
                .subject("mounts")
                .count(count)
                .warn();
            return Ok(());
        }
        Err(StartError::MountContent { files: self.files })
    }
}
