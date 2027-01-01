//! The check of a cosign signature that lies in a layout beside its artifact.
//!
//! Only the format with a simple signing payload is read, which `cosign save` writes into a layout
//! and which skopeo checks at a registry. The signature covers the payload, and the payload names
//! the digest of the artifact, so the check does both.

use std::fs;
use std::io::Read as _;
use std::path::Path;

use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;

use crate::layout::{Signature, signatures};
use crate::{Digest, OciError};

/// What cosign writes as the type of its payload.
const TYPE: &str = "cosign container image signature";
/// What every public key on the curve P-256 starts with, as a `SubjectPublicKeyInfo` in DER: the
/// two object identifiers of ECDSA and of the curve. The point of the key follows.
const P256: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
/// How long the point of such a key is, with the byte that says that it is not compressed.
const POINT: usize = 65;
/// The most bytes of a key file that are read. A key of this kind has less than 200.
const LONGEST_KEY: u64 = 16 * 1024;
const BEGIN: &str = "-----BEGIN PUBLIC KEY-----";
const END: &str = "-----END PUBLIC KEY-----";

/// A public key that a signature has to match: ECDSA on the curve P-256, as
/// `cosign generate-key-pair` makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key(Vec<u8>);

impl Key {
    /// Reads a key from the text of a PEM file.
    ///
    /// # Errors
    ///
    /// [`OciError::BadKey`] when the text is not a public key in PEM, or is a key of another kind.
    /// The error repeats nothing of the text.
    pub fn pem(text: &str) -> Result<Self, OciError> {
        let bad = |reason| OciError::BadKey { reason };
        let lines = text.trim().strip_prefix(BEGIN);
        let body = lines
            .and_then(|rest| rest.strip_suffix(END))
            .ok_or_else(|| {
                bad("it is not a public key in PEM, which starts with '-----BEGIN PUBLIC KEY-----'")
            })?;
        let body: String = body.split_whitespace().collect();
        let der = STANDARD
            .decode(body)
            .map_err(|_| bad("the text between its two lines is not base64"))?;
        let point = der.strip_prefix(&P256);
        let point = point.filter(|point| point.len() == POINT && point.first() == Some(&4));
        let point = point.ok_or_else(|| {
            bad("it is not an ECDSA key on the curve P-256, which is the only kind that is checked")
        })?;
        Ok(Self(point.to_vec()))
    }

    /// Reads a key from a PEM file.
    ///
    /// # Errors
    ///
    /// [`OciError::BadKey`] when the file cannot be read, and what [`Self::pem`] returns.
    pub fn read(path: &Path) -> Result<Self, OciError> {
        let unreadable = |_| OciError::BadKey {
            reason: "its file cannot be read as text",
        };
        let file = fs::File::open(path).map_err(unreadable)?;
        let mut text = String::new();
        let mut start = file.take(LONGEST_KEY);
        start.read_to_string(&mut text).map_err(unreadable)?;
        Self::pem(&text)
    }

    /// The key as the text of a PEM file, made from the key that was checked and from nothing else
    /// of its file.
    #[cfg(feature = "fetch")]
    pub(crate) fn text(&self) -> String {
        let der = [P256.as_slice(), self.0.as_slice()].concat();
        format!("{BEGIN}\n{}\n{END}\n", STANDARD.encode(der))
    }

    /// Whether this key signed the message.
    fn signed(&self, message: &[u8], signature: &[u8]) -> bool {
        let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &self.0);
        key.verify(message, signature).is_ok()
    }
}

/// Why a signature does not count, from the least to the most telling.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fault {
    /// There is no signature.
    Missing,
    /// The key did not sign it.
    OtherKey,
    /// The key signed it, and it is for something else.
    OtherArtifact,
}

impl Fault {
    const fn reason(self) -> &'static str {
        match self {
            Self::Missing => {
                "its layout holds no cosign signature with a simple signing payload; sign with 'cosign sign --new-bundle-format=false --use-signing-config=false', and save with 'cosign save'"
            },
            Self::OtherKey => "no signature in its layout was made with the key of the mount",
            Self::OtherArtifact => {
                "the key of the mount signed something else, and not this digest"
            },
        }
    }
}

/// The payload of a signature, as far as it is checked. The name of the repository is not read: a
/// layout has none.
#[derive(Deserialize)]
struct Payload {
    critical: Critical,
}

#[derive(Deserialize)]
struct Critical {
    image: Image,
    r#type: String,
}

#[derive(Deserialize)]
struct Image {
    #[serde(rename = "docker-manifest-digest")]
    digest: String,
}

/// What is wrong with one signature, if anything.
fn fault(found: &Signature, digest: &Digest, key: &Key) -> Option<Fault> {
    let Ok(signature) = STANDARD.decode(found.signature.trim()) else {
        return Some(Fault::OtherKey);
    };
    if !key.signed(&found.payload, &signature) {
        return Some(Fault::OtherKey);
    }
    // Only bytes that the key signed are taken apart.
    let payload = serde_json::from_slice::<Payload>(&found.payload).ok();
    let payload = payload.filter(|payload| payload.critical.r#type == TYPE);
    let named = payload.map(|payload| payload.critical.image.digest);
    if named == Some(digest.to_string()) {
        None
    } else {
        Some(Fault::OtherArtifact)
    }
}

/// Makes sure that the layout in `folder` holds a signature that the key made for the artifact
/// with this digest. It reads at most `most` bytes of each file.
///
/// # Errors
///
/// [`OciError::NotSigned`] when there is no such signature, and an error of the layout when it
/// cannot be read.
pub(crate) fn check(folder: &Path, digest: &Digest, key: &Key, most: u64) -> Result<(), OciError> {
    let mut worst = Fault::Missing;
    for found in signatures(folder, most)? {
        let Some(fault) = fault(&found, digest, key) else {
            return Ok(());
        };
        worst = worst.max(fault);
    }
    Err(OciError::NotSigned {
        digest: *digest,
        reason: worst.reason(),
    })
}
