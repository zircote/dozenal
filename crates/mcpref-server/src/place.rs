//! Where a log really goes. Two paths can lead to one file, and `/dev/stdout` leads to where standard output goes.

use std::io::{IsTerminal, stderr, stdout};
use std::path::Path;

/// How many links to follow. Links can form a circle.
const MOST_LINKS: usize = 40;

/// Where something is written.
#[derive(Clone, Copy)]
pub enum Place<'a> {
    /// A file, pipe, or device with a name.
    Path(&'a Path),
    /// Where the standard output of this program goes.
    Output,
    /// Where its standard error goes.
    Error,
}

impl Place<'_> {
    /// The stream, if the path is only another name for one.
    fn resolved(self) -> Self {
        let Place::Path(path) = self else {
            return self;
        };
        stream(path).unwrap_or(self)
    }

    fn numbers(self) -> system::Numbers {
        match self {
            Place::Path(path) => system::at(path),
            Place::Output => system::of(&stdout()),
            Place::Error => system::of(&stderr()),
        }
    }
}

/// Follows the links to a stream, such as `/dev/stdout`. The system does not do it reliably: on macOS it gives a
/// path that does not exist, and other numbers than those of the stream.
fn stream(path: &Path) -> Option<Place<'static>> {
    let streams = Path::new("/dev/fd").canonicalize().ok()?;
    let mut path = path.to_owned();
    for _ in 0..MOST_LINKS {
        let folder = path.parent()?.canonicalize().ok()?;
        let name = path.file_name()?;
        if folder == streams {
            return match name.to_str()? {
                "1" => Some(Place::Output),
                "2" => Some(Place::Error),
                _ => None,
            };
        }
        path = folder.join(folder.join(name).read_link().ok()?);
    }
    None
}

/// Whether two places are one. What goes to `/dev/null` is not mixed with anything.
pub fn is_same(one: Place<'_>, other: Place<'_>) -> bool {
    let (one, other) = (one.resolved(), other.resolved());
    if let (Place::Path(one), Place::Path(other)) = (one, other) {
        let real = |path: &Path| path.canonicalize().ok();
        let real = real(one).filter(|one| real(other).as_ref() == Some(one));
        if real.is_some_and(|path| path != Path::new("/dev/null")) {
            return true;
        }
    }
    let there = one.numbers();
    there.is_some() && there == other.numbers()
}

/// Whether what is written there lands between the messages on standard output.
pub fn is_between_messages(place: Place<'_>) -> bool {
    is_between(place, stdout().is_terminal())
}

/// In a terminal, a person reads both, and standard error is always on the same screen.
fn is_between(place: Place<'_>, in_terminal: bool) -> bool {
    let is_usual = in_terminal && matches!(place.resolved(), Place::Error);
    !is_usual && is_same(place, Place::Output)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_no_excuse_to_name_standard_output() {
        let named = Place::Path(Path::new("/dev/stdout"));
        // Nothing is mixed if somebody sends the output of this test to /dev/null.
        let is_somewhere = Place::Output.numbers().is_some();
        for in_terminal in [true, false] {
            assert_eq!(is_between(named, in_terminal), is_somewhere);
        }
        assert!(!is_between(Place::Error, true));
    }
}

#[cfg(unix)]
mod system {
    use std::fs::{File, Metadata, metadata};
    use std::os::fd::AsFd;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    /// The numbers of a file, pipe, or device. `None` for `/dev/null`.
    pub type Numbers = Option<(u64, u64)>;

    fn numbers(about: &Metadata) -> Numbers {
        let pair = |about: &Metadata| (about.dev(), about.ino());
        let null = metadata("/dev/null").ok().map(|null| pair(&null));
        (null != Some(pair(about))).then(|| pair(about))
    }

    pub fn at(path: &Path) -> Numbers {
        numbers(&metadata(path).ok()?)
    }

    pub fn of<S: AsFd>(stream: &S) -> Numbers {
        let copy = stream.as_fd().try_clone_to_owned().ok()?;
        numbers(&File::from(copy).metadata().ok()?)
    }
}

/// Other systems have no path for a stream.
#[cfg(not(unix))]
mod system {
    use std::path::Path;

    pub type Numbers = Option<()>;

    pub const fn at(_: &Path) -> Numbers {
        None
    }

    pub const fn of<S>(_: &S) -> Numbers {
        None
    }
}
