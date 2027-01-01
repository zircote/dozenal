//! Reads an OCI layout folder: its index, one manifest, and the blobs that the manifest names.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;

use flate2::read::MultiGzDecoder;
use serde::Deserialize;

use crate::digest::shown;
use crate::{Digest, OciError};

/// The annotation that gives a blob which is one plain file its path.
const TITLE: &str = "org.opencontainers.image.title";

/// The annotations with which ORAS says that a blob with a title is a packed folder, and no file.
const UNPACK: [&str; 2] = ["land.oras.content.unpack", "io.deis.oras.content.unpack"];

/// The annotation that Docker gives an entry of an index which attests to another entry.
const ATTESTATION: &str = "vnd.docker.reference.type";

/// The media types of a tar layer: plain, packed with gzip by OCI and by Docker, and packed with zstd.
const TAR: &str = "application/vnd.oci.image.layer.v1.tar";
const GZIP: &str = "application/vnd.oci.image.layer.v1.tar+gzip";
const DOCKER_GZIP: &str = "application/vnd.docker.image.rootfs.diff.tar.gzip";
const ZSTD: &str = "application/vnd.oci.image.layer.v1.tar+zstd";

/// One layer of an artifact, after its digest was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Layer {
    /// A tar archive, unpacked from gzip where it was packed.
    Archive(Vec<u8>),
    /// One file.
    File {
        /// Its path, as the title annotation of the layer gives it. It is not checked yet.
        path: String,
        /// All of its content.
        bytes: Vec<u8>,
    },
}

/// The annotation with which `cosign save` says what an entry of `index.json` is.
const SIGNATURE_KIND: &str = "kind";
/// Its value for the manifest that holds the signatures.
const SIGNATURES: &str = "dev.cosignproject.cosign/sigs";
/// The media type of a layer that is the payload of a signature.
const SIGNED_PAYLOAD: &str = "application/vnd.dev.cosign.simplesigning.v1+json";
/// The annotation of such a layer that holds the signature, in base64.
const SIGNATURE: &str = "dev.cosignproject.cosign/signature";
/// The most signatures that are read from one layout.
const MOST_SIGNATURES: usize = 64;

/// What a manifest names, with every blob checked against its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Artifact {
    /// The digest of the manifest.
    pub digest: Digest,
    /// The layers, in the order of the manifest.
    pub layers: Vec<Layer>,
}

/// Reads the artifact that `digest` names from the layout in `folder`.
///
/// It reads at most `most` bytes: of each file in the layout, and of all layers together after
/// they are unpacked. All blobs together, manifests included, may hold twice as much as they are
/// stored. It never writes, and it ignores the platform of an entry in the index.
///
/// The digest may name an index of manifests, as a build for several platforms makes one. All of
/// its manifests then have to hold the same layers.
///
/// # Errors
///
/// An [`OciError`] that names what is wrong. No byte of a blob is used before its digest is checked.
pub fn read(folder: &Path, digest: &Digest, most: u64) -> Result<Artifact, OciError> {
    // The folder may be reached through a link. Below it, no name may be one.
    let folder = &fs::canonicalize(folder).map_err(|error| OciError::BadLayout {
        file: "oci-layout".to_owned(),
        reason: unreadable(&error),
    })?;
    let version: Version = parse(&file(&folder.join("oci-layout"), most)?, "oci-layout")?;
    if version.image_layout_version != "1.0.0" {
        return Err(OciError::BadLayout {
            file: "oci-layout".to_owned(),
            reason: format!(
                "the layout has the version '{}', and only 1.0.0 is read",
                shown(&version.image_layout_version, 20)
            ),
        });
    }
    let index: Index = parse(&file(&folder.join("index.json"), most)?, "index.json")?;
    let wanted = digest.to_string();
    if !index.manifests.iter().any(|entry| entry.digest == wanted) {
        return Err(OciError::NoManifest { digest: *digest });
    }
    let mut blobs = Blobs {
        folder,
        most,
        // The manifests come on top of the content, so twice the limit may be read as stored.
        left: most.saturating_mul(2),
    };
    let named = layers(&mut blobs, digest)?;
    let mut left = most;
    let mut layers = Vec::with_capacity(named.len());
    for layer in named {
        let bytes = blobs.read(&layer.digest.parse()?)?;
        // The error names the limit of the artifact, not what is left of it.
        let layer = unpack(&layer, bytes, left).map_err(|error| match error {
            OciError::TooLarge { .. } => OciError::TooLarge { most },
            other => other,
        })?;
        left = left.saturating_sub(layer.size());
        layers.push(layer);
    }
    Ok(Artifact {
        digest: *digest,
        layers,
    })
}

impl Artifact {
    /// An artifact with these layers, for a caller that has checked them itself, and for a test.
    pub const fn new(digest: Digest, layers: Vec<Layer>) -> Self {
        Self { digest, layers }
    }
}

impl Layer {
    /// How many bytes it holds.
    fn size(&self) -> u64 {
        let (Self::Archive(bytes) | Self::File { bytes, .. }) = self;
        u64::try_from(bytes.len()).unwrap_or(u64::MAX)
    }
}

/// The file `oci-layout`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    image_layout_version: String,
}

/// The file `index.json`. Only the digests are read: content has no platform.
#[derive(Deserialize)]
struct Index {
    manifests: Vec<Descriptor>,
}

/// An image manifest, or an index that names manifests. The configuration of a manifest is not
/// read, because nothing in it is served.
#[derive(Deserialize)]
struct Manifest {
    layers: Option<Vec<Descriptor>>,
    manifests: Option<Vec<Descriptor>>,
}

/// The layers that the digest names: those of one manifest, or those of an index.
///
/// A build for several platforms makes an index with one manifest for each. Content has no
/// platform, so such an index is read only when all its manifests hold the same layers. A manifest
/// that only attests to another is passed over.
fn layers(blobs: &mut Blobs<'_>, digest: &Digest) -> Result<Vec<Descriptor>, OciError> {
    let bad = |file: &str, reason: &str| OciError::BadLayout {
        file: file.to_owned(),
        reason: reason.to_owned(),
    };
    let no_layers = || bad("the manifest", "it names no layers");
    let named: Manifest = parse(&blobs.read(digest)?, "the manifest")?;
    let Some(entries) = named.manifests else {
        return named.layers.ok_or_else(no_layers);
    };
    let mut found: Option<Vec<Descriptor>> = None;
    for entry in &entries {
        if entry.annotations.contains_key(ATTESTATION) {
            continue;
        }
        let manifest: Manifest = parse(&blobs.read(&entry.digest.parse()?)?, "the manifest")?;
        let layers = manifest.layers.ok_or_else(no_layers)?;
        let Some(first) = &found else {
            found = Some(layers);
            continue;
        };
        // What decides what a blob becomes has to be the same. Other annotations may differ.
        if !first
            .iter()
            .map(Descriptor::meaning)
            .eq(layers.iter().map(Descriptor::meaning))
        {
            return Err(bad(
                "the index",
                "its manifests hold different layers: name the digest of one manifest",
            ));
        }
    }
    found.ok_or_else(|| bad("the index", "it names no manifest with content"))
}

/// What names a blob.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Descriptor {
    #[serde(default)]
    media_type: String,
    digest: String,
    #[serde(default)]
    annotations: BTreeMap<String, String>,
}

impl Descriptor {
    /// Whether ORAS marks the blob as a folder that it packed.
    fn is_folder(&self) -> bool {
        UNPACK.iter().any(|key| {
            self.annotations
                .get(*key)
                .is_some_and(|value| value == "true")
        })
    }

    /// All that decides what the blob becomes.
    fn meaning(&self) -> (&str, &str, Option<&String>, bool) {
        (
            &self.digest,
            &self.media_type,
            self.annotations.get(TITLE),
            self.is_folder(),
        )
    }
}

/// Turns the bytes of a layer into what they hold.
///
/// A layer with a title is one file, whatever its media type: ORAS gives a file the media type of
/// a tar layer unless it is told another one. Only a title that ORAS marks as a packed folder
/// belongs to an archive. Any other layer is known by its media type.
fn unpack(layer: &Descriptor, bytes: Vec<u8>, most: u64) -> Result<Layer, OciError> {
    let kind = layer.media_type.as_str();
    let too_large = || OciError::TooLarge { most };
    let is_folder = layer.is_folder();
    if let Some(path) = layer.annotations.get(TITLE).filter(|_| !is_folder) {
        if size(&bytes) > most {
            return Err(too_large());
        }
        return Ok(Layer::File {
            path: path.clone(),
            bytes,
        });
    }
    // ORAS packs a folder with gzip, whatever media type it is told to write.
    let is_packed = is_folder && bytes.starts_with(&[0x1f, 0x8b]);
    if is_packed || matches!(kind, GZIP | DOCKER_GZIP) {
        // One more byte than is allowed shows that there is more, without unpacking the rest.
        let mut unpacked = Vec::new();
        // A gzip file may hold several members, and all of them are the layer.
        let read = MultiGzDecoder::new(bytes.as_slice())
            .take(most.saturating_add(1))
            .read_to_end(&mut unpacked);
        read.map_err(|_| OciError::BadLayer {
            digest: layer.digest.clone(),
            reason: "it is not gzip that can be read to its end".to_owned(),
        })?;
        if size(&unpacked) > most {
            return Err(too_large());
        }
        return Ok(Layer::Archive(unpacked));
    }
    if size(&bytes) > most {
        return Err(too_large());
    }
    if kind == TAR || (is_folder && kind != ZSTD) {
        return Ok(Layer::Archive(bytes));
    }
    if kind == ZSTD {
        return Err(OciError::BadLayer {
            digest: layer.digest.clone(),
            reason: "it is packed with zstd: pack it with gzip, or not at all".to_owned(),
        });
    }
    Err(OciError::BadLayer {
        digest: layer.digest.clone(),
        reason: format!("it is not a tar layer, and has no annotation '{TITLE}' for its path"),
    })
}

/// A signature that cosign saved into a layout: the payload, and the signature over it in base64.
pub(crate) struct Signature {
    pub(crate) payload: Vec<u8>,
    pub(crate) signature: String,
}

/// Every cosign signature with a simple signing payload in the layout in `folder`, whatever it
/// signs. `cosign save` marks the manifest of the signatures in `index.json`, and nothing there
/// says which artifact they are for: the payload does.
///
/// It reads at most `most` bytes of each file, and each blob is checked against its digest.
pub(crate) fn signatures(folder: &Path, most: u64) -> Result<Vec<Signature>, OciError> {
    let folder = &fs::canonicalize(folder).map_err(|error| OciError::BadLayout {
        file: "oci-layout".to_owned(),
        reason: unreadable(&error),
    })?;
    let index: Index = parse(&file(&folder.join("index.json"), most)?, "index.json")?;
    let mut blobs = Blobs {
        folder,
        most,
        left: most.saturating_mul(2),
    };
    let is_marked = |entry: &&Descriptor| {
        entry.annotations.get(SIGNATURE_KIND).map(String::as_str) == Some(SIGNATURES)
    };
    let mut found = Vec::new();
    for entry in index.manifests.iter().filter(is_marked) {
        let manifest: Manifest = parse(
            &blobs.read(&entry.digest.parse()?)?,
            "the manifest of the signatures",
        )?;
        for layer in manifest.layers.unwrap_or_default() {
            let Some(signature) = layer.annotations.get(SIGNATURE) else {
                continue;
            };
            if layer.media_type != SIGNED_PAYLOAD {
                continue;
            }
            // Each one costs a check of a signature, so a layout cannot ask for many.
            if found.len() == MOST_SIGNATURES {
                return Err(OciError::BadLayout {
                    file: "the manifest of the signatures".to_owned(),
                    reason: format!("the layout holds more than {MOST_SIGNATURES} signatures"),
                });
            }
            found.push(Signature {
                payload: blobs.read(&layer.digest.parse()?)?,
                signature: signature.clone(),
            });
        }
    }
    Ok(found)
}

/// The blobs of a layout, and how many bytes of them may still be read.
struct Blobs<'a> {
    folder: &'a Path,
    most: u64,
    left: u64,
}

impl Blobs<'_> {
    /// Reads a blob, and checks it against the digest that names it.
    ///
    /// All blobs together may hold twice `most` bytes as they are stored, so that a manifest
    /// cannot make the server read and hash one large blob many times.
    fn read(&mut self, digest: &Digest) -> Result<Vec<u8>, OciError> {
        let path = self.folder.join("blobs").join("sha256").join(digest.hex());
        let most = self.most;
        // The error names the limit of the artifact, not what is left of it.
        // No blob may hold more than the limit, whatever is left of the larger one for all.
        let bytes = file(&path, self.left.min(most)).map_err(|error| match error {
            OciError::TooLarge { .. } => OciError::TooLarge { most },
            other => other,
        })?;
        self.left = self.left.saturating_sub(size(&bytes));
        digest.check(&bytes)?;
        Ok(bytes)
    }
}

/// Reads a regular file of the layout, and at most `most` bytes of it.
///
/// A link or a special file is refused before it is opened. A file that took its place since, or
/// a link in a folder above it, is refused before a byte of it is used.
fn file(path: &Path, most: u64) -> Result<Vec<u8>, OciError> {
    let name = || {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let bad = |reason: String| OciError::BadLayout {
        file: name(),
        reason,
    };
    let failed = |error: std::io::Error| bad(unreadable(&error));
    let about = fs::symlink_metadata(path).map_err(failed)?;
    if !about.is_file() {
        return Err(bad("it is not a regular file".to_owned()));
    }
    if about.len() > most {
        return Err(OciError::TooLarge { most });
    }
    let file = fs::File::open(path).map_err(failed)?;
    let opened = file.metadata().map_err(failed)?;
    let is_direct = fs::canonicalize(path).map_err(failed)? == path;
    if !is_direct || !opened.is_file() || !is_same(&opened, &about) {
        return Err(bad(
            "a link is in its path, or it was replaced while the server read it".to_owned(),
        ));
    }
    // One more byte than is allowed shows that the file grew, without reading the rest.
    let mut bytes = Vec::new();
    file.take(most.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if size(&bytes) > most {
        return Err(OciError::TooLarge { most });
    }
    Ok(bytes)
}

#[cfg(unix)]
fn is_same(one: &fs::Metadata, other: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}

/// Other systems give no number for a file.
#[cfg(not(unix))]
fn is_same(_: &fs::Metadata, other: &fs::Metadata) -> bool {
    other.is_file()
}

fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8], file: &str) -> Result<T, OciError> {
    serde_json::from_slice(bytes).map_err(|error| OciError::BadLayout {
        file: file.to_owned(),
        // The category and the place, without the text of the file.
        reason: format!(
            "it is not the JSON that OCI describes, at line {} and column {}",
            error.line(),
            error.column()
        ),
    })
}

fn unreadable(error: &std::io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => "it does not exist".to_owned(),
        ErrorKind::PermissionDenied => "the server may not read it".to_owned(),
        _ => "it cannot be read".to_owned(),
    }
}

fn size(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}
