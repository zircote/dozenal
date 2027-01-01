//! Why an artifact could not be loaded.

/// Why an artifact could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum OciError {
    /// The text is not a digest that this crate can check.
    #[error("'{text}' is not a digest: write 'sha256:' and 64 hexadecimal digits in lower case")]
    BadDigest {
        /// What was given, shortened.
        text: String,
    },
    /// A file of the layout is missing, or is not what OCI describes.
    #[error("the layout is not usable: '{file}': {reason}")]
    BadLayout {
        /// The name of the file, without its folder.
        file: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The index of the layout does not name the manifest.
    #[error(
        "the layout has no manifest with the digest '{digest}': name a digest that 'index.json' lists"
    )]
    NoManifest {
        /// The digest that was asked for.
        digest: Digest,
    },
    /// A layer cannot be read.
    #[error("the layer '{digest}' cannot be read: {reason}")]
    BadLayer {
        /// The digest of the layer, as the manifest writes it.
        digest: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A layer is not a tar archive that can be read to its end.
    #[error(
        "layer {layer} of the artifact is not a tar archive that can be read to its end: build the artifact again"
    )]
    BadArchive {
        /// Which layer of the manifest, counted from 0.
        layer: usize,
    },
    /// The artifact holds more files than the limit allows.
    #[error("the artifact holds more than {most} files: make it smaller, or raise the limit")]
    TooManyFiles {
        /// The limit.
        most: usize,
    },
    /// The operator named more artifacts than the limit allows.
    #[error(
        "{found} artifacts were named, and the limit is {most}: name fewer, or raise the limit"
    )]
    TooManyMounts {
        /// The limit.
        most: usize,
        /// How many were named.
        found: usize,
    },
    /// The file of mounts is not TOML with one `[[mount]]` table for each mount.
    #[error(
        "the file of mounts cannot be used: {reason}: write one [[mount]] table for each mount"
    )]
    BadMountsFile {
        /// What is wrong with it, with the line.
        reason: String,
    },
    /// A mount breaks a rule.
    #[error("mount {mount} cannot be used: {reason}")]
    BadMount {
        /// Which mount, counted from 1: first those of the arguments or of the variable, and then
        /// those of the file.
        mount: usize,
        /// What is wrong with it, and what to do.
        reason: String,
    },
    /// Two mounts have one domain.
    #[error(
        "mounts {first} and {second} both have the domain '{domain}': give each mount a domain of its own"
    )]
    SameDomain {
        /// The domain.
        domain: String,
        /// The first mount with it, counted from 1.
        first: usize,
        /// The second mount with it.
        second: usize,
    },
    /// The artifact has nothing at the path of the mount.
    #[error(
        "the artifact of the domain '{domain}' has nothing at the path '{path}': name a folder that it holds"
    )]
    NoSuchPath {
        /// The domain of the mount.
        domain: String,
        /// The path, as the mount gives it.
        path: String,
    },
    /// A domain with this name is loaded already.
    #[error("there is a domain '{domain}' already: give the mount a domain of its own")]
    DomainTaken {
        /// The domain.
        domain: String,
    },
    /// A mount holds a kind of content that the program cannot serve.
    #[error(
        "the mount of the domain '{domain}' holds {kind}, and this program was built without the Cargo feature '{kind}': build the program with it, or leave that content out of the mount"
    )]
    KindNotBuilt {
        /// The domain of the mount.
        domain: String,
        /// The name of the kind, which is the name of its Cargo feature.
        kind: &'static str,
    },
    /// The artifact holds more than the limit allows.
    #[error("the artifact holds more than {most} bytes: make it smaller, or raise the limit")]
    TooLarge {
        /// The limit, in bytes.
        most: u64,
    },
    /// Mounting at run time is on, and no source is allowed.
    #[error(
        "mounting at run time allows no source: name at least one folder of layouts that a client may mount from"
    )]
    NoRuntimeSource,
    /// A source that the operator allows for run time cannot be used.
    #[error("the source '{text}' cannot be allowed for run time: {reason}")]
    BadRuntimeSource {
        /// What the operator wrote, shortened.
        text: String,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A request names a source that the operator does not allow.
    #[error(
        "the source '{place}' is not under a source that the operator allows for run time: name a source that is, or ask the operator to allow this one"
    )]
    SourceNotAllowed {
        /// The source of the request without its digest, shortened.
        place: String,
    },
    /// A mount at run time would give a name or a URI that another source gives too.
    #[error(
        "the mount and another source of the server both give {what}: give the mount another domain"
    )]
    Clash {
        /// What both give, such as a resource with its URI.
        what: String,
    },
    /// Some content of an artifact cannot be served, so a request for it is refused.
    #[error(
        "{count} files of the artifact for the domain '{domain}' cannot be served, so nothing was mounted:{files}"
    )]
    NotServed {
        /// The domain of the request.
        domain: String,
        /// How many files cannot be served.
        count: usize,
        /// The first of them, each on a line with its reason.
        files: String,
    },
    /// The source of a mount is a registry, and nothing fetched it.
    #[error("the source is a registry, and not a folder: fetch it first")]
    NotFetched,
    /// A request names a registry, and neither a key nor a signature policy of the operator says what
    /// may be fetched from it.
    #[error(
        "a mount from a registry at run time needs a signature policy, and the operator gave none: the operator names a key with --runtime-key, or a policy with --mount-policy"
    )]
    NoRuntimePolicy,
    /// A fetch was asked for a mount whose source is a folder.
    #[error("the source is a folder, and only a registry is fetched")]
    NotARegistry,
    /// The registry of a mount is not one that the operator allows.
    #[error(
        "the registry '{host}' is not allowed: name it with --mount-registry, with its port if it has one"
    )]
    RegistryNotAllowed {
        /// The host of the source, with its port.
        host: String,
    },
    /// The folder for the fetches cannot be used.
    #[error("the folder of --mount-scratch cannot be used: {reason}")]
    NoScratch {
        /// What is wrong with it.
        reason: &'static str,
    },
    /// skopeo cannot be started.
    #[error(
        "skopeo cannot be started, and it fetches from a registry: install skopeo, and put its folder in the PATH"
    )]
    NoSkopeo,
    /// A fetch took longer than the operator allows.
    #[error(
        "the fetch took longer than {seconds} seconds and was stopped: raise --mount-fetch-seconds, or check the registry"
    )]
    FetchTooSlow {
        /// The limit.
        seconds: u64,
    },
    /// A fetch wrote more than the limit on an artifact allows.
    #[error("the fetch wrote more than {most} bytes and was stopped: raise --max-mount-bytes")]
    FetchTooLarge {
        /// The most bytes that a fetched layout may hold.
        most: u64,
    },
    /// skopeo ended with an error. What it printed is not kept.
    #[error(
        "skopeo could not fetch the artifact{}: run the same 'skopeo copy' by hand to see why; the server keeps nothing that skopeo prints",
        status.map_or_else(String::new, |status| format!(" (exit status {status})"))
    )]
    FetchFailed {
        /// The exit status, if skopeo ended by itself.
        status: Option<i32>,
    },
    /// The key of a mount cannot be used.
    #[error("the key of a mount cannot be used: {reason}")]
    BadKey {
        /// What is wrong with it. It repeats nothing of the file.
        reason: &'static str,
    },
    /// The operator asked for a signature, and the artifact has none that counts.
    #[error("the artifact {digest} has no valid signature: {reason}")]
    NotSigned {
        /// The digest of the manifest.
        digest: Digest,
        /// Why no signature counts.
        reason: &'static str,
    },
    /// The caller gave the request up before the mount was made.
    #[error("the request was given up, and nothing was mounted")]
    GivenUp,
    /// No domain has this name.
    #[error("there is no domain '{domain}': name a domain that was mounted at run time")]
    NoSuchDomain {
        /// The domain, shortened.
        domain: String,
    },
    /// The domain holds another artifact than when the request was recorded.
    #[error(
        "the domain '{domain}' changed while the call waited, so nothing was removed: read the lists and call again"
    )]
    DomainChanged {
        /// The domain, shortened.
        domain: String,
    },
    /// The domain was mounted when the server started, so no request can remove it.
    #[error(
        "the domain '{domain}' was mounted when the server started: only the operator can remove it"
    )]
    StartUpDomain {
        /// The domain.
        domain: String,
    },
    /// The bytes are not what the digest names.
    #[error(
        "the content has the digest '{found}', not '{expected}': fetch the artifact again, or correct the digest"
    )]
    WrongDigest {
        /// The digest that was asked for.
        expected: Digest,
        /// The digest of the bytes that were read.
        found: Digest,
    },
}

use crate::Digest;
