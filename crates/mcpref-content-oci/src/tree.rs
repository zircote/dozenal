//! Turns the layers of an artifact into files, and refuses what a content folder would refuse.

use std::collections::BTreeMap;
use std::io::Read;
use std::ops::Bound;

use mcpref_content::{File, Refused};
use tar::{Archive, Entry, EntryType};

use crate::{Artifact, Layer, OciError};

/// What an artifact holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Tree {
    /// The files, sorted by path. A path has `/` between its names, and none at its start.
    pub files: Vec<File>,
    /// What was refused, in the order of the layers. A path is written as the path of a file is,
    /// so that it is known which folder lost it. Only a path that leaves the artifact is not: it
    /// starts with `/`, has `..` in it, or is `.` for an entry without a name.
    pub refused: Vec<Refused>,
}

/// Makes the tree of an artifact, in which a later layer decides.
///
/// A file of a later layer takes the place of one with the same path in an earlier layer, and
/// what a later layer removes or refuses is not served from an earlier one. No path is a file and
/// a folder at once.
///
/// An entry that is a link, a special file, or a hidden file is refused and never served, and so is
/// one whose path leaves the artifact. The caller gets every refusal and decides whether to stop.
///
/// # Errors
///
/// [`OciError::BadArchive`] when a layer is not a tar archive that can be read to its end.
/// [`OciError::TooManyFiles`] when the artifact holds more than `most` files. It stops there, and
/// reads no more.
pub fn tree(artifact: &Artifact, most: usize) -> Result<Tree, OciError> {
    let mut files = Files {
        found: BTreeMap::new(),
        most,
        layer: 0,
    };
    let mut refused = Vec::new();
    for (at, layer) in artifact.layers.iter().enumerate() {
        files.layer = at;
        match layer {
            Layer::Archive(bytes) => archive(bytes, at, &mut files, &mut refused)?,
            Layer::File { path, bytes } => match clean(path.as_bytes()) {
                Ok(path) => files.add(path, bytes.clone())?,
                Err(reason) => {
                    files.displace(path.as_bytes(), false);
                    refused.push(Refused::new(shown(path.as_bytes()), reason));
                },
            },
        }
    }
    let files = files
        .found
        .into_iter()
        .map(|(path, (_, bytes))| File::new(path, bytes));
    Ok(Tree {
        files: files.collect(),
        refused,
    })
}

/// The files so far, by path, each with the number of the layer that gave it.
struct Files {
    found: BTreeMap<String, (usize, Vec<u8>)>,
    most: usize,
    layer: usize,
}

impl Files {
    /// Adds a file. It takes the place of an earlier file with the same path, of the files below
    /// that path, and of a file that stands where its path has a folder.
    fn add(&mut self, path: String, bytes: Vec<u8>) -> Result<(), OciError> {
        self.remove(&path, false);
        self.folder(&path);
        if self.found.len() >= self.most {
            return Err(OciError::TooManyFiles { most: self.most });
        }
        self.found.insert(path, (self.layer, bytes));
        Ok(())
    }

    /// Takes away the file at this path, and every file below it. An empty path is the top. With
    /// `lower_only`, a file that this layer gave stays.
    fn remove(&mut self, path: &str, lower_only: bool) {
        let layer = self.layer;
        let goes = |at: usize| !lower_only || at < layer;
        if path.is_empty() {
            self.found.retain(|_, (at, _)| !goes(*at));
            return;
        }
        let below = format!("{path}/");
        let from = (Bound::Included(below.as_str()), Bound::Unbounded);
        let under = self.found.range::<str, _>(from);
        let mut gone: Vec<String> = under
            .take_while(|(name, _)| name.starts_with(&below))
            .filter(|(_, (at, _))| goes(*at))
            .map(|(name, _)| name.clone())
            .collect();
        if self.found.get(path).is_some_and(|(at, _)| goes(*at)) {
            gone.push(path.to_owned());
        }
        for name in gone {
            self.found.remove(&name);
        }
    }

    /// Takes away each file that stands where this path has a folder.
    fn folder(&mut self, path: &str) {
        for (at, _) in path.match_indices('/') {
            self.found.remove(&path[..at]);
        }
    }

    /// Takes away what an entry that is refused stood for, so that nothing an earlier layer had
    /// in its place is served.
    ///
    /// A whiteout stands for what it removes from the layers below its own: `.wh.NAME` for
    /// `NAME`, and `.wh..wh..opq` for all that its folder held.
    ///
    /// Any other entry stands for its own path, as it would if it were served: the names above
    /// it are folders, and a folder takes away only a file at its own path.
    fn displace(&mut self, name: &[u8], is_folder: bool) {
        let Ok(name) = std::str::from_utf8(name) else {
            return;
        };
        // Every way to write a path counts here, also one that is refused as a path: an empty
        // name and `.` are passed over wherever they stand.
        let mut names: Vec<&str> = name
            .split('/')
            .filter(|name| !name.is_empty() && *name != ".")
            .collect();
        let Some(last) = names.pop() else {
            return;
        };
        let is_whiteout = match last.strip_prefix(".wh.") {
            // A whiteout without a name removes nothing.
            Some("") => return,
            Some(".wh..opq") => true,
            Some(removed) => {
                names.push(removed);
                true
            },
            None => {
                names.push(last);
                false
            },
        };
        let path = names.join("/");
        if is_whiteout {
            self.remove(&path, true);
            return;
        }
        self.folder(&path);
        if is_folder {
            self.found.remove(&path);
        } else {
            self.remove(&path, false);
        }
    }
}

/// Reads every entry of one tar layer.
fn archive(
    bytes: &[u8],
    at: usize,
    files: &mut Files,
    refused: &mut Vec<Refused>,
) -> Result<(), OciError> {
    let bad = |_| OciError::BadArchive { layer: at };
    let mut archive = Archive::new(bytes);
    for entry in archive.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let name = entry.path_bytes().into_owned();
        let is_folder = entry.header().entry_type().is_dir() || name.ends_with(b"/");
        match serve(&mut entry, &name) {
            Ok(Found::File(path, bytes)) => files.add(path, bytes)?,
            Ok(Found::Folder(path)) => {
                files.found.remove(&path);
                files.folder(&path);
            },
            Ok(Found::Nothing) => {},
            Err(Stop::Refuse(reason)) => {
                files.displace(&name, is_folder);
                refused.push(Refused::new(shown(&name), reason));
            },
            Err(Stop::Broken) => return Err(OciError::BadArchive { layer: at }),
        }
    }
    Ok(())
}

/// What an entry is.
enum Found {
    /// A file, with its path and its content.
    File(String, Vec<u8>),
    /// A folder, with its path.
    Folder(String),
    /// Nothing that has a path.
    Nothing,
}

/// Why an entry gives no file.
enum Stop {
    /// The entry is refused, and the rest of the layer is read.
    Refuse(&'static str),
    /// The archive ends too soon, so nothing in it can be trusted.
    Broken,
}

/// What an entry is, with its path as the server uses it.
fn serve(entry: &mut Entry<'_, &[u8]>, name: &[u8]) -> Result<Found, Stop> {
    let kind = entry.header().entry_type();
    // A header for the whole archive holds settings, and is no file. `git archive` writes one.
    if kind == EntryType::XGlobalHeader {
        return Ok(Found::Nothing);
    }
    let reason = match kind {
        EntryType::Regular | EntryType::Directory => None,
        EntryType::Symlink => Some("it is a symbolic link; put the file itself here"),
        EntryType::Link => Some("it is a hard link; put the file itself here"),
        _ => Some("it is a special file"),
    };
    if let Some(reason) = reason {
        return Err(Stop::Refuse(reason));
    }
    // An old archive writes a folder as a file whose name ends with `/`.
    let is_folder = kind == EntryType::Directory || name.ends_with(b"/");
    // Tar writes the top folder as `./`, which is no name at all.
    if is_folder && matches!(name, b"./" | b".") {
        return Ok(Found::Nothing);
    }
    let path = clean(name).map_err(Stop::Refuse)?;
    if is_folder {
        return Ok(Found::Folder(path));
    }
    // The archive is in memory, so an entry cannot hold more than the archive does.
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).map_err(|_| Stop::Broken)?;
    Ok(Found::File(path, bytes))
}

/// The path of an entry as the server uses it: names with `/` between them. `./` at the start and
/// `/` at the end are dropped, as tar writes them for the top folder and for folders.
fn clean(path: &[u8]) -> Result<String, &'static str> {
    let path = std::str::from_utf8(path).map_err(|_| "its name is not UTF-8")?;
    if path.starts_with('/') {
        return Err("its path starts with '/'; write it from the top of the artifact");
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let mut names = Vec::new();
    for name in path.split('/') {
        match name {
            "." if names.is_empty() => {},
            "" | "." => return Err("its path has an empty name or '.' in it"),
            ".." => return Err("its path has '..' in it, which would leave the artifact"),
            _ if name.starts_with('.') => {
                return Err("it is hidden, because its name starts with a dot");
            },
            _ if name.contains(char::is_control) => return Err("its name has a control character"),
            _ if name.contains('\\') => return Err("its name has a backslash"),
            _ => names.push(name),
        }
    }
    if names.is_empty() {
        return Err("it has no name");
    }
    Ok(names.join("/"))
}

/// The path of a refused entry: the path that it would have if it were served, so that its folder
/// is the folder of the files next to it. An empty name and `.` are passed over wherever they
/// stand, as tar writes `./` before every name, and bytes that are not UTF-8 are replaced.
///
/// A path that leaves the artifact has no such place. It keeps its `/` at the start and its `..`,
/// and an entry without a name is `.`, so that [`leaves`] knows each of them.
fn shown(name: &[u8]) -> String {
    let name = String::from_utf8_lossy(name);
    let names = name.split('/');
    let names: Vec<&str> = names.filter(|one| !matches!(*one, "" | ".")).collect();
    let path = names.join("/");
    if path.is_empty() {
        ".".to_owned()
    } else if name.starts_with('/') {
        format!("/{path}")
    } else {
        path
    }
}

/// Whether the path of a refused entry leaves the artifact, or names nothing. Such an entry is in no
/// folder of the artifact, so it belongs to every mount of the artifact, whatever its path.
pub(crate) fn leaves(path: &str) -> bool {
    path == "." || path.starts_with('/') || path.split('/').any(|name| name == "..")
}
