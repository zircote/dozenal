//! How much the server loads, so that an artifact cannot use up its memory.

use std::path::Path;

use mcpref_content::Refused;

use crate::tree::leaves;
use crate::{Digest, Key, Mount, OciError, Tree, read, signature, tree};

/// The most that the server loads. All content is held in memory, so each number is a limit on that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The most artifacts at once.
    pub mounts: usize,
    /// The most files in one artifact.
    pub files: usize,
    /// The most bytes in one artifact: of each file in its layout, and of all its layers together
    /// after they are unpacked. All blobs together may hold twice as much as they are stored.
    pub bytes: u64,
}

impl Limits {
    /// The limits that hold unless the operator raises them: 16 artifacts, each with 10,000 files and
    /// 64 mebibytes.
    pub const DEFAULT: Self = Self::new(16, 10_000, 64 << 20);

    /// These limits.
    pub const fn new(mounts: usize, files: usize, bytes: u64) -> Self {
        Self {
            mounts,
            files,
            bytes,
        }
    }

    /// Checks how many artifacts the operator named, before any of them is read.
    ///
    /// # Errors
    ///
    /// [`OciError::TooManyMounts`] when there are more than the limit.
    pub const fn check_mounts(&self, found: usize) -> Result<(), OciError> {
        if found > self.mounts {
            return Err(OciError::TooManyMounts {
                most: self.mounts,
                found,
            });
        }
        Ok(())
    }

    /// Reads the artifact that `digest` names from the layout in `folder`, and makes its files,
    /// within these limits.
    ///
    /// # Errors
    ///
    /// What [`read`] and [`tree`] return.
    pub fn load(&self, folder: &Path, digest: &Digest) -> Result<Tree, OciError> {
        tree(&read(folder, digest, self.bytes)?, self.files)
    }

    /// Gives the checked files of a mount: reads its artifact as [`Self::load`] does, within these
    /// limits, and keeps what is under the path of the mount. This is the one way from a mount to
    /// its files, for the server and for any other crate.
    ///
    /// A path in the result starts below the path of the mount. The result does not say what a
    /// file becomes: the mapping to a URI or a name is not applied.
    ///
    /// A refused entry whose path leaves the artifact is in no folder, so it is kept whatever the
    /// path of the mount is, with its path as the artifact writes it.
    ///
    /// # Errors
    ///
    /// What [`Self::load`] returns, and [`OciError::NoSuchPath`] when the artifact has nothing at
    /// the path of the mount, and [`OciError::NotFetched`] for a mount of a registry, which has to
    /// be fetched first. For a mount with a key, also [`OciError::BadKey`], and
    /// [`OciError::NotSigned`] when the layout holds no signature of the artifact by that key.
    pub fn tree(&self, mount: &Mount) -> Result<Tree, OciError> {
        if mount.registry.is_some() {
            // Only a fetch turns a registry into a folder that can be read.
            return Err(OciError::NotFetched);
        }
        if let Some(key) = &mount.key {
            // Before the artifact is read: nothing of an unsigned artifact is unpacked.
            let key = Key::read(key)?;
            signature::check(&mount.folder, &mount.digest, &key, self.bytes)?;
        }
        let mut tree = self.load(&mount.folder, &mount.digest)?;
        if mount.path.is_empty() {
            return Ok(tree);
        }
        let start = format!("{}/", mount.path);
        // A refusal has its path escaped already.
        let refused_start = Refused::new(&start, "").path;
        tree.files.retain_mut(|file| below(&mut file.path, &start));
        tree.refused
            .retain_mut(|file| leaves(&file.path) || below(&mut file.path, &refused_start));
        if tree.files.is_empty() && tree.refused.is_empty() {
            return Err(OciError::NoSuchPath {
                domain: mount.domain.clone(),
                path: mount.path.clone(),
            });
        }
        Ok(tree)
    }
}

/// Whether a path is below a folder. If so, it loses the folder.
fn below(path: &mut String, start: &str) -> bool {
    let is_below = path.starts_with(start);
    if is_below {
        path.drain(..start.len());
    }
    is_below
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}
