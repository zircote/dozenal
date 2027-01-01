//! The SHA-256 digest that names a manifest or a blob.

use std::fmt::{self, Display, Formatter, Write as _};
use std::str::FromStr;

use sha2::{Digest as _, Sha256};

use crate::OciError;

/// The start of every digest that this crate accepts.
const START: &str = "sha256:";

/// The most characters of a wrong digest that an error repeats.
const SHOWN: usize = 80;

/// A SHA-256 digest, as OCI writes it: `sha256:` and 64 hexadecimal digits in lower case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest([u8; 32]);

impl Digest {
    /// The digest of these bytes.
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Checks that these bytes are what the digest names.
    ///
    /// # Errors
    ///
    /// [`OciError::WrongDigest`] when they are not. Use no byte of them then.
    pub fn check(&self, bytes: &[u8]) -> Result<(), OciError> {
        let found = Self::of(bytes);
        if found == *self {
            return Ok(());
        }
        Err(OciError::WrongDigest {
            expected: *self,
            found,
        })
    }

    /// The 64 digits, without `sha256:`. A layout names the file of a blob so.
    pub fn hex(&self) -> String {
        let mut text = String::with_capacity(64);
        for byte in self.0 {
            // Writing to a `String` cannot fail.
            let _ = write!(text, "{byte:02x}");
        }
        text
    }
}

impl FromStr for Digest {
    type Err = OciError;

    fn from_str(text: &str) -> Result<Self, OciError> {
        let bad = || OciError::BadDigest {
            // With control characters escaped, because the text may come from an artifact.
            text: shown(text, SHOWN),
        };
        let digits = text.strip_prefix(START).ok_or_else(bad)?.as_bytes();
        let mut bytes = [0; 32];
        let (pairs, rest) = digits.as_chunks::<2>();
        if pairs.len() != bytes.len() || !rest.is_empty() {
            return Err(bad());
        }
        for (byte, pair) in bytes.iter_mut().zip(pairs) {
            let (high, low) = (digit(pair[0]), digit(pair[1]));
            *byte = high
                .zip(low)
                .map(|(high, low)| high << 4 | low)
                .ok_or_else(bad)?;
        }
        Ok(Self(bytes))
    }
}

impl Display for Digest {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{START}{}", self.hex())
    }
}

/// The value of a hexadecimal digit in lower case. An upper-case digit is refused, so that one
/// digest has one spelling.
const fn digit(character: u8) -> Option<u8> {
    match character {
        b'0'..=b'9' => Some(character - b'0'),
        b'a'..=b'f' => Some(character - b'a' + 10),
        _ => None,
    }
}

/// Text from outside as an error shows it: at most `most` bytes, with control characters
/// escaped, and no escape cut in two.
pub(crate) fn shown(text: &str, most: usize) -> String {
    let mut short = String::new();
    for character in text.chars() {
        let escaped: String = character.escape_debug().collect();
        if short.len() + escaped.len() > most {
            break;
        }
        short.push_str(&escaped);
    }
    short
}
