//! Walks through a folder without following links.

use std::ffi::OsStr;
use std::fs::{self, DirEntry, FileType, Metadata};
use std::io::{self, ErrorKind, Read};
use std::path::Path;

/// A file that was read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct File {
    /// Where it is in its folder, with `/` between the names.
    pub path: String,
    /// All of its content.
    pub bytes: Vec<u8>,
}

impl File {
    /// A file with this content, for a provider or a test that has no folder.
    pub fn new(path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            bytes: bytes.into(),
        }
    }
}

/// Something that cannot be served, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// Where it is in the content folder, with `/` between the names. An unusual character is
    /// escaped.
    pub path: String,
    /// What is wrong with it.
    pub reason: String,
}

impl Refused {
    /// Refuses a file.
    pub fn new(path: impl AsRef<str>, reason: impl Into<String>) -> Self {
        // A quotation mark is harmless, and the operator has to find the file by this name.
        let mut path = path.as_ref().escape_debug().to_string();
        path = path.replace("\\'", "'").replace("\\\"", "\"");
        Self {
            path,
            reason: reason.into(),
        }
    }
}

/// What a folder holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Reading {
    /// The files, sorted by path.
    pub files: Vec<File>,
    /// What was refused, sorted by path.
    pub refused: Vec<Refused>,
}

/// Reads one kind of content, such as `prompts`, with everything below it. No folder means no
/// content of that kind.
pub fn read(content: &Path, kind: &str) -> Reading {
    let mut reading = Reading::default();
    // From here on, a path that leads elsewhere has a link in it.
    let content = fs::canonicalize(content).unwrap_or_else(|_| content.to_owned());
    let top = content.join(kind);
    match fs::symlink_metadata(&top) {
        Err(error) if error.kind() == ErrorKind::NotFound => {},
        Err(error) => reading.refused.push(Refused::new(kind, unreadable(&error))),
        Ok(about) if about.is_dir() => reading.folder(&top, kind),
        Ok(about) => reading
            .refused
            .push(Refused::new(kind, not_a_folder(about.file_type()))),
    }
    let start = kind.len() + 1;
    for file in &mut reading.files {
        file.path.drain(..start);
    }
    reading.files.sort_by(|a, b| a.path.cmp(&b.path));
    reading.refused.sort_by(|a, b| a.path.cmp(&b.path));
    reading
}

/// Refuses everything at the top of the content folder that is not one of the kinds the server can
/// serve. This finds a misspelled folder, and content for a feature that is not built in.
pub fn check(content: &Path, kinds: &[&str]) -> Vec<Refused> {
    let names = fs::read_dir(content).and_then(|entries| {
        entries
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()
    });
    let mut names = match names {
        Ok(names) => names,
        Err(error) => return vec![Refused::new(".", unreadable(&error))],
    };
    names.retain(|name| !kinds.contains(&name.as_str()));
    names.sort();
    let reason = format!("this server serves only: {}", kinds.join(", "));
    names
        .iter()
        .map(|name| Refused::new(name, &reason))
        .collect()
}

impl Reading {
    fn folder(&mut self, folder: &Path, path: &str) {
        match fs::read_dir(folder).and_then(Iterator::collect::<io::Result<Vec<_>>>) {
            Ok(entries) => entries.iter().for_each(|entry| self.entry(entry, path)),
            Err(error) => self.refused.push(Refused::new(path, unreadable(&error))),
        }
    }

    fn entry(&mut self, entry: &DirEntry, folder: &str) {
        let name = entry.file_name();
        let path = format!("{folder}/{}", name.to_string_lossy());
        if let Err(reason) = self.serve(entry, &name, &path) {
            self.refused.push(Refused::new(path, reason));
        }
    }

    fn serve(&mut self, entry: &DirEntry, name: &OsStr, path: &str) -> Result<(), String> {
        check_name(name)?;
        // This looks at the entry itself, and not at what a link leads to.
        let kind = entry.file_type().map_err(|error| unreadable(&error))?;
        if kind.is_dir() {
            self.folder(&entry.path(), path);
        } else if kind.is_file() {
            let bytes = bytes(&entry.path())?;
            let path = path.to_owned();
            self.files.push(File { path, bytes });
        } else {
            return Err(not_a_file(kind).to_owned());
        }
        Ok(())
    }
}

/// Reads a file, and refuses it if a link took the place of the file, or of a folder above it, since its entry
/// was looked at. The path has no link in it otherwise.
fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    let failed = |error| unreadable(&error);
    let mut file = fs::File::open(path).map_err(failed)?;
    let opened = file.metadata().map_err(failed)?;
    let there = fs::symlink_metadata(path).map_err(failed)?;
    let is_direct = fs::canonicalize(path).map_err(failed)? == path;
    if !is_direct || !opened.is_file() || !is_same(&opened, &there) {
        return Err("it was replaced while the server read it".to_owned());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(failed)?;
    Ok(bytes)
}

#[cfg(unix)]
fn is_same(one: &Metadata, other: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}

/// Other systems give no number for a file.
#[cfg(not(unix))]
fn is_same(_: &Metadata, other: &Metadata) -> bool {
    other.is_file()
}

/// A hidden file is refused, because it is seldom meant to be shared: `.env` and `.git` are two.
fn check_name(name: &OsStr) -> Result<(), &'static str> {
    let name = name.to_str().ok_or("its name is not UTF-8")?;
    if name.starts_with('.') {
        return Err("it is hidden, because its name starts with a dot");
    }
    if name.contains(char::is_control) {
        return Err("its name has a control character");
    }
    Ok(())
}

fn not_a_file(kind: FileType) -> &'static str {
    if kind.is_symlink() {
        "it is a symbolic link; put the file itself here"
    } else {
        "it is a special file"
    }
}

fn not_a_folder(kind: FileType) -> &'static str {
    if kind.is_file() {
        "it has to be a folder"
    } else {
        not_a_file(kind)
    }
}

fn unreadable(error: &io::Error) -> String {
    format!("it cannot be read: {error}")
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use super::*;

    /// The walk refuses links before it gets here. This is for one that takes the place of a file after that.
    #[test]
    fn a_link_that_replaced_a_file_or_its_folder_is_refused() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = fs::canonicalize(root).unwrap();
        let name = format!("mcpref-replaced-{}", std::process::id());
        let folder = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
        fs::create_dir_all(&folder).unwrap();
        symlink(root.join("Cargo.toml"), folder.join("file")).unwrap();
        symlink(&root, folder.join("folder")).unwrap();
        fs::write(folder.join("real"), "text").unwrap();
        let file = bytes(&folder.join("file"));
        let below = bytes(&folder.join("folder/Cargo.toml"));
        let real = bytes(&folder.join("real"));
        fs::remove_dir_all(&folder).unwrap();
        assert!(file.unwrap_err().contains("replaced"));
        assert!(below.unwrap_err().contains("replaced"));
        assert_eq!(real.unwrap(), b"text");
    }
}
