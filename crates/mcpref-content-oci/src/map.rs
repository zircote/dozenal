//! Decides what each file of a mount becomes. Only the mount decides: nothing in the artifact does.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use mcpref_content::{File, Refused};
use toml::Table;

use crate::tree::leaves;
use crate::{Kind, Mount, OciError, Tree};

/// The file in a folder of resources that describes the others.
const NOTES: &str = "resources.toml";

/// The file that makes a folder a skill.
const SKILL: &str = "SKILL.md";

/// The files of a mount that are of one kind, as the crate of that kind takes them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Part {
    /// What the files are.
    pub kind: Kind,
    /// The folder in the artifact that holds them, without `/` at its ends. Empty for the top.
    pub folder: String,
    /// The files. A resource and a file of a skill have the domain before their path, so that their
    /// URI carries it. A prompt has not, because its name gets the domain when it is served.
    pub files: Vec<File>,
    /// What could not be read in that folder, with a path in the form of [`Part::files`] after a `/`.
    /// A skill that lost a file is not served. A refused entry that leaves the artifact is in no
    /// folder, so every skill of the mount loses it.
    pub lost: Vec<Refused>,
}

/// What a mount becomes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mapped {
    /// The files of each kind that the mount holds, in the order of [`Kind::ALL`].
    pub parts: Vec<Part>,
    /// What cannot be served, with its path in the artifact. A path that leaves the artifact is as
    /// the artifact writes it.
    pub refused: Vec<Refused>,
}

/// Maps the files of a mount, which [`crate::Limits::tree`] gave, to the kinds of content.
///
/// With a `kind`, every file is of that kind. Without one, the files have to be in the folders
/// `prompts`, `resources`, and `skills`, as in a content folder, and anything else is refused.
/// `built` names the kinds that the program can serve.
///
/// # Errors
///
/// [`OciError::KindNotBuilt`] when the mount holds a kind that is not in `built`.
pub fn map(tree: &Tree, mount: &Mount, built: &[Kind]) -> Result<Mapped, OciError> {
    let mut found = Found {
        mount,
        parts: BTreeMap::new(),
        refused: Vec::new(),
    };
    if let Some(kind) = mount.kind {
        let part = found.part(kind);
        for file in &tree.files {
            part.files.push(file.clone());
        }
        let inside = tree.refused.iter().filter(|file| !leaves(&file.path));
        part.lost.extend(inside.cloned());
    } else {
        found.folders(tree, built);
    }
    let outside = tree.refused.iter().filter(|file| leaves(&file.path));
    let outside: Vec<&Refused> = outside.collect();
    if let Some(skills) = found.parts.get_mut(&Kind::Skills) {
        lose(skills, &outside);
    }
    found
        .refused
        .extend(tree.refused.iter().map(|file| Refused {
            path: placed(&mount.path, &file.path),
            reason: file.reason.clone(),
        }));
    if let Some(kind) = found.parts.keys().find(|kind| !built.contains(kind)) {
        return Err(OciError::KindNotBuilt {
            domain: mount.domain.clone(),
            kind: kind.name(),
        });
    }
    let parts = found.parts.into_values();
    let parts = parts.map(|part| named(part, &mount.domain, &mut found.refused));
    Ok(Mapped {
        parts: parts.collect(),
        refused: found.refused,
    })
}

impl Part {
    /// The path in the artifact of something that the crate of this kind refused, when it was given
    /// an empty name for its folder.
    pub fn place(&self, domain: &str, refused: &str) -> String {
        let path = refused.strip_prefix('/').unwrap_or(refused);
        let own = path
            .strip_prefix(domain)
            .and_then(|rest| rest.strip_prefix('/'));
        let path = match self.kind {
            Kind::Prompts => path,
            Kind::Resources | Kind::Skills => own.unwrap_or(path),
        };
        join(&self.folder, path)
    }
}

/// What was found so far.
struct Found<'a> {
    mount: &'a Mount,
    parts: BTreeMap<Kind, Part>,
    refused: Vec<Refused>,
}

impl Found<'_> {
    fn part(&mut self, kind: Kind) -> &mut Part {
        let folder = match self.mount.kind {
            Some(_) => self.mount.path.clone(),
            None => join(&self.mount.path, kind.name()),
        };
        self.parts.entry(kind).or_insert_with(|| Part {
            kind,
            folder,
            files: Vec::new(),
            lost: Vec::new(),
        })
    }

    /// Sorts the files by the folder at the top, as a content folder has them.
    fn folders(&mut self, tree: &Tree, built: &[Kind]) {
        let mut others = BTreeSet::new();
        for file in &tree.files {
            let (top, rest) = file.path.split_once('/').unwrap_or((&file.path, ""));
            match Kind::named(top) {
                Some(kind) if rest.is_empty() => {
                    self.part(kind);
                    self.refuse(top, "it has to be a folder".to_owned());
                },
                Some(kind) => {
                    let file = File::new(rest, file.bytes.clone());
                    self.part(kind).files.push(file);
                },
                None => {
                    others.insert(top);
                },
            }
        }
        for file in tree.refused.iter().filter(|file| !leaves(&file.path)) {
            let (top, rest) = file.path.split_once('/').unwrap_or((&file.path, ""));
            if let Some(kind) = Kind::named(top).filter(|_| !rest.is_empty()) {
                let lost = Refused {
                    path: rest.to_owned(),
                    reason: file.reason.clone(),
                };
                self.part(kind).lost.push(lost);
            }
        }
        let names: Vec<&str> = built.iter().map(|kind| kind.name()).collect();
        let reason = format!("this server serves only: {}", names.join(", "));
        for name in others {
            self.refuse(name, reason.clone());
        }
    }

    fn refuse(&mut self, path: &str, reason: String) {
        let path = join(&self.mount.path, path);
        self.refused.push(Refused::new(path, reason));
    }
}

/// The path in the artifact of a refused entry of a mount. One that leaves the artifact is in no
/// folder, and keeps its path as the artifact writes it.
fn placed(folder: &str, path: &str) -> String {
    if leaves(path) {
        path.to_owned()
    } else {
        join(folder, path)
    }
}

/// Takes from every skill the refused entries that leave the artifact. Nobody can say which folder
/// such an entry is in, and a skill is served whole, or not at all.
fn lose(skills: &mut Part, outside: &[&Refused]) {
    let main = format!("/{SKILL}");
    let folders = skills.files.iter();
    let folders: BTreeSet<&str> = folders
        .filter_map(|file| file.path.strip_suffix(&main))
        .collect();
    for folder in folders {
        skills.lost.extend(outside.iter().map(|file| Refused {
            path: format!("{folder}/{}", file.path.trim_start_matches('/')),
            reason: file.reason.clone(),
        }));
    }
}

/// Puts the domain where the crate of the kind will take it into a URI.
fn named(mut part: Part, domain: &str, refused: &mut Vec<Refused>) -> Part {
    for file in &mut part.lost {
        file.path = format!("/{domain}/{}", file.path);
    }
    if part.kind == Kind::Prompts {
        return part;
    }
    if part.kind == Kind::Skills && part.files.iter().any(|file| file.path == SKILL) {
        // With the domain before it, this file would make one skill of the whole mount.
        part.files.retain(|file| file.path != SKILL);
        refused.push(Refused::new(
            join(&part.folder, SKILL),
            "a skill needs a folder of its own",
        ));
    }
    for file in &mut part.files {
        if part.kind == Kind::Resources && file.path == NOTES {
            file.bytes = notes(&file.bytes, domain).unwrap_or_else(|| file.bytes.clone());
        } else {
            file.path = format!("{domain}/{}", file.path);
        }
    }
    part
}

/// The notes on the resources, with the domain before each path, as the files have it. `None` if
/// they are not in the form that the crate of the resources reads. That crate then says why.
fn notes(bytes: &[u8], domain: &str) -> Option<Vec<u8>> {
    let table: Table = toml::from_str(std::str::from_utf8(bytes).ok()?).ok()?;
    let mut text = String::new();
    for (section, paths) in &table {
        for (path, about) in paths.as_table()? {
            // Writing to a `String` cannot fail.
            let _ = writeln!(text, "[{section}.{}]", quoted(&format!("{domain}/{path}")));
            for (name, value) in about.as_table()? {
                let _ = writeln!(text, "{} = {}", quoted(name), quoted(value.as_str()?));
            }
        }
    }
    Some(text.into_bytes())
}

/// A text as TOML writes it between quotation marks.
fn quoted(text: &str) -> String {
    let mut quoted = String::from('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => quoted.extend(['\\', character]),
            _ if character.is_control() => {
                // Writing to a `String` cannot fail.
                let _ = write!(quoted, "\\u{:04X}", u32::from(character));
            },
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// A path below a folder. An empty folder is the top.
fn join(folder: &str, path: &str) -> String {
    if folder.is_empty() {
        path.to_owned()
    } else if path.is_empty() {
        folder.to_owned()
    } else {
        format!("{folder}/{path}")
    }
}
