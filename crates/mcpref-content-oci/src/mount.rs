//! What an operator writes to name an artifact, in each of its three forms, and the one check of it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::digest::shown;
use crate::{Digest, Limits, OciError};

/// The most characters of a wrong word that a fault repeats.
const SHOWN: usize = 40;

/// The most characters in the name of a domain.
const LONGEST_DOMAIN: usize = 63;

/// The longest registry with its repository that is read.
#[cfg(feature = "fetch")]
const LONGEST_REFERENCE: usize = 255;
/// The keys of a mount, in the order of the reference page.
const KEYS: [&str; 6] = ["type", "source", "domain", "path", "kind", "key"];

/// A kind of content that a mount can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Markdown files that become prompts.
    Prompts,
    /// Files that become resources.
    Resources,
    /// Folders that become skills.
    Skills,
}

impl Kind {
    /// Every kind, in the order of their names.
    pub const ALL: [Self; 3] = [Self::Prompts, Self::Resources, Self::Skills];

    /// The name of the kind, which is also the name of its folder and of its Cargo feature.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Prompts => "prompts",
            Self::Resources => "resources",
            Self::Skills => "skills",
        }
    }

    /// The kind with this name.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// A mount as the operator wrote it, before the check. Every form of a mount fills this.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Written {
    /// The type of the source. Only `oci` is known.
    pub r#type: Option<String>,
    /// A layout folder, with `@sha256:` and the digest of the manifest.
    pub source: Option<String>,
    /// The name of the plugin domain.
    pub domain: Option<String>,
    /// A folder inside the artifact.
    pub path: Option<String>,
    /// What everything under `path` is.
    pub kind: Option<String>,
    /// A file with the public key that the signature must match.
    pub key: Option<String>,
}

/// The file of mounts: one `[[mount]]` table for each.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tables {
    #[serde(default)]
    mount: Vec<Written>,
}

impl Written {
    /// Reads the text of one mount: `key=value` pairs with commas between them, as Docker writes
    /// `--mount`.
    ///
    /// # Errors
    ///
    /// What is wrong with the text: a part that is no pair, an unknown key, or a key given twice.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut written = Self::default();
        for pair in text.split(',').map(str::trim) {
            let (key, value) = pair.split_once('=').ok_or_else(|| {
                let pair = shown(pair, SHOWN);
                format!("'{pair}' is not a pair such as domain=handbook")
            })?;
            let place = written.place(key.trim()).ok_or_else(|| {
                let key = shown(key.trim(), SHOWN);
                format!("it has the unknown key '{key}'; use {}", KEYS.join(", "))
            })?;
            if place.is_some() {
                return Err(format!("it has the key '{}' twice", key.trim()));
            }
            *place = Some(value.trim().to_owned());
        }
        Ok(written)
    }

    /// Where the value of a key is kept.
    fn place(&mut self, key: &str) -> Option<&mut Option<String>> {
        match key {
            "type" => Some(&mut self.r#type),
            "source" => Some(&mut self.source),
            "domain" => Some(&mut self.domain),
            "path" => Some(&mut self.path),
            "kind" => Some(&mut self.kind),
            "key" => Some(&mut self.key),
            _ => None,
        }
    }
}

/// What is wrong with the file of mounts, in words that this crate wrote.
///
/// The file may hold a path or a name that is private, and the message of the TOML reader repeats
/// words of the file: a value of the wrong type in full, and the name of an unknown key. Its
/// printed form adds the whole line. So nothing of the message is passed on. Only its first words
/// are read, which say what kind of fault it is, and the line says where it is.
fn fault(message: &str) -> &'static str {
    const KINDS: [(&str, &str); 4] = [
        (
            "unknown field",
            "a table or a key there is not known; a [[mount]] table has type, source, domain, path, kind, and key",
        ),
        (
            "invalid type",
            "a value there is not of the right type; write each value as a text between quotation marks",
        ),
        ("duplicate key", "a key is there twice in one table"),
        ("duplicate field", "a key is there twice in one table"),
    ];
    let known = KINDS.iter().find(|(start, _)| message.starts_with(start));
    known.map_or("the text there is not TOML that can be read", |kind| kind.1)
}

/// A mount that [`Mounts::check`] accepted. Nothing else makes one, so each one follows the rules.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mount {
    /// The layout folder that holds the artifact. Empty when the artifact is at a registry.
    pub folder: PathBuf,
    /// The registry and the repository, such as `registry.example/team/pack`, when the artifact
    /// has to be fetched. `None` for a layout folder.
    pub registry: Option<String>,
    /// The digest of the manifest.
    pub digest: Digest,
    /// The name of the plugin domain.
    pub domain: String,
    /// The folder inside the artifact, with `/` between its names and none at its ends. Empty for
    /// the top.
    pub path: String,
    /// What everything under `path` is. `None` for the layout of a content folder.
    pub kind: Option<Kind>,
    /// The file with the public key that signed the artifact. `None` when no signature is asked for.
    pub key: Option<PathBuf>,
}

/// Every mount that the operator wrote, in all three forms, before the check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mounts {
    /// Each mount, or why its text could not be read.
    written: Vec<Result<Written, String>>,
    /// Why the file could not be read.
    file: Option<String>,
}

impl Mounts {
    /// Adds the mount of one argument.
    pub fn text(&mut self, text: &str) {
        self.written.push(Written::parse(text));
    }

    /// Adds the mounts of the variable, which have `;` between them.
    pub fn variable(&mut self, text: &str) {
        let mounts = text.split(';').filter(|mount| !mount.trim().is_empty());
        mounts.for_each(|mount| self.text(mount));
    }

    /// Adds the mounts of a TOML file, which has one `[[mount]]` table for each.
    pub fn file(&mut self, toml: &str) {
        match toml::from_str::<Tables>(toml) {
            Ok(tables) => self.written.extend(tables.mount.into_iter().map(Ok)),
            Err(error) => {
                let before = error.span().and_then(|span| toml.get(..span.start));
                let line = before.map_or(1, |text| text.matches('\n').count() + 1);
                self.file = Some(format!("line {line}: {}", fault(error.message())));
            },
        }
    }

    /// Adds a mount that is already taken apart.
    pub fn written(&mut self, written: Written) {
        self.written.push(Ok(written));
    }

    /// Checks every mount, whichever form it came in, and gives all that is wrong at once. A mount
    /// is counted from 1: first those of the arguments or of the variable, and then those of the file.
    ///
    /// # Errors
    ///
    /// One [`OciError`] for each fault: [`OciError::BadMountsFile`], [`OciError::BadMount`],
    /// [`OciError::SameDomain`], and [`OciError::TooManyMounts`].
    pub fn check(self, limits: &Limits) -> Result<Vec<Mount>, Vec<OciError>> {
        let mut faults = Vec::new();
        if let Some(reason) = self.file {
            faults.push(OciError::BadMountsFile { reason });
        }
        if let Err(fault) = limits.check_mounts(self.written.len()) {
            faults.push(fault);
        }
        let mut mounts = Vec::new();
        let mut domains = BTreeMap::new();
        for (at, written) in self.written.into_iter().enumerate() {
            let mount = at + 1;
            let found = match written.and_then(|written| checked(&written)) {
                Ok(found) => found,
                Err(reason) => {
                    faults.push(OciError::BadMount { mount, reason });
                    continue;
                },
            };
            if let Some(first) = domains.insert(found.domain.clone(), mount) {
                faults.push(OciError::SameDomain {
                    domain: found.domain.clone(),
                    first,
                    second: mount,
                });
            }
            mounts.push(found);
        }
        if faults.is_empty() {
            Ok(mounts)
        } else {
            Err(faults)
        }
    }
}

/// The mount that these words stand for, or the first thing that is wrong with them.
fn checked(written: &Written) -> Result<Mount, String> {
    match written.r#type.as_deref() {
        Some("oci") => {},
        Some(other) => {
            let other = shown(other, SHOWN);
            return Err(format!("its type is '{other}'; only 'oci' is known"));
        },
        None => return Err("it has no type; add type=oci".to_owned()),
    }
    let domain = domain(written.domain.as_deref())?;
    let (folder, registry, digest) = source(written.source.as_deref())?;
    let path = path(written.path.as_deref().unwrap_or_default())?;
    let kind = written.kind.as_deref().map(|name| {
        Kind::named(name).ok_or_else(|| {
            let name = shown(name, SHOWN);
            format!("its kind is '{name}'; use prompts, resources, or skills")
        })
    });
    let key = match written.key.as_deref().map(str::trim) {
        // Never serve an artifact unchecked when the operator asked for a check.
        Some("") => return Err("its key names no file; name the file of a public key".to_owned()),
        named => named.map(PathBuf::from),
    };
    Ok(Mount {
        folder,
        registry,
        digest,
        domain,
        path,
        kind: kind.transpose()?,
        key,
    })
}

/// A domain is made of lower-case letters, digits, and hyphens, so that it can stand in a URI and
/// before the `_` of a prompt's name.
fn domain(written: Option<&str>) -> Result<String, String> {
    let name = written.ok_or("it has no domain; add one, such as domain=handbook")?;
    let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if name.is_empty() || name.len() > LONGEST_DOMAIN || !name.chars().all(good) {
        let name = shown(name, SHOWN);
        return Err(format!(
            "its domain '{name}' must be 1 to {LONGEST_DOMAIN} lower-case letters, digits, and hyphens"
        ));
    }
    Ok(name.to_owned())
}

/// The folder or the registry of a source, and its digest. Without a digest, nobody could tell
/// what was approved.
fn source(written: Option<&str>) -> Result<(PathBuf, Option<String>, Digest), String> {
    const NO_DIGEST: &str =
        "its source has no sha256 digest; end it with '@sha256:' and the digest of the manifest";
    let source = written.ok_or("it has no source; add a layout folder and a digest")?;
    let (place, digest) = source.rsplit_once('@').ok_or(NO_DIGEST)?;
    let digest = digest.parse::<Digest>().map_err(|_| NO_DIGEST)?;
    if place.is_empty() {
        return Err("its source names no folder before the '@'".to_owned());
    }
    let folder = Path::new(place);
    let first = place.split(['/', '\\']).next();
    if !folder.is_absolute() && !matches!(first, Some("." | "..")) {
        let reference = registry(place)?;
        return Ok((PathBuf::new(), Some(reference), digest));
    }
    Ok((folder.to_owned(), None, digest))
}

/// The registry and the repository of a source that is not a folder. Only a plain host and plain
/// names are read, so that the reference can stand in one argument of skopeo as it is.
#[cfg(feature = "fetch")]
pub(crate) fn registry(place: &str) -> Result<String, String> {
    const BAD: &str = "its source is not a folder, and not a registry with a repository in lower case either, such as registry.example/team/pack; write a folder as a full path, or start it with './'";
    let starts_well = |name: &str| name.starts_with(|c: char| c.is_ascii_alphanumeric());
    let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let (host, repository) = place.split_once('/').ok_or(BAD)?;
    let is_host = starts_well(host)
        && host
            .chars()
            .all(|c| is_plain(c) || matches!(c, '.' | '-' | ':'))
        && (host.contains(['.', ':']) || host == "localhost");
    let is_name = |name: &str| {
        starts_well(name)
            && name
                .chars()
                .all(|c| is_plain(c) || matches!(c, '.' | '-' | '_'))
            && !name.contains("..")
    };
    if is_host && repository.split('/').all(is_name) && place.len() <= LONGEST_REFERENCE {
        Ok(place.to_owned())
    } else {
        Err(BAD.to_owned())
    }
}

/// Why a reference to a registry is refused in a program that cannot fetch.
#[cfg(not(feature = "fetch"))]
fn registry(_: &str) -> Result<String, String> {
    Err("its source is not a folder, and this program was built without the Cargo feature 'content-oci-fetch', which fetches from a registry; write a folder as a full path, or start it with './'".to_owned())
}

/// The folder inside the artifact, without `/` at its ends.
fn path(written: &str) -> Result<String, String> {
    let names = written.split('/').filter(|name| !matches!(*name, "" | "."));
    let names: Vec<&str> = names.collect();
    if names.contains(&"..") {
        return Err("its path has '..', which would leave the artifact".to_owned());
    }
    Ok(names.join("/"))
}
