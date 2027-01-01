//! Transdecimal digit dialects and formatting options for base-12 notation.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Transdecimal glyph dialect used to render the digits ten (`10₁₀`) and eleven (`11₁₀`).
///
/// The default dialect is [`Dialect::Syllabics`], which renders ten as `ᘔ` (`U+1614`) and
/// eleven as `Ɛ` (`U+0190`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Dialect {
    /// Syllabics / Open-E glyphs: `ᘔ` (`U+1614`) for ten and `Ɛ` (`U+0190`) for eleven.
    #[default]
    Syllabics,
    /// Unicode 8.0 Pitman turned digits: `↊` (`U+218A`) for ten and `↋` (`U+218B`) for eleven.
    Pitman,
    /// Dozenal Society of America ASCII letters: `X` for ten and `E` for eleven.
    DsaAscii,
    /// Post-tonal music / Forte letters: `T` for ten and `E` for eleven.
    Forte,
    /// Hex-compatible ASCII letters: `A` for ten and `B` for eleven.
    Hex,
}

impl Dialect {
    /// Returns the character used for ten (`10₁₀`).
    pub const fn ten(self) -> char {
        match self {
            Self::Syllabics => 'ᘔ',
            Self::Pitman => '↊',
            Self::DsaAscii => 'X',
            Self::Forte => 'T',
            Self::Hex => 'A',
        }
    }

    /// Returns the character used for eleven (`11₁₀`).
    pub const fn eleven(self) -> char {
        match self {
            Self::Syllabics => 'Ɛ',
            Self::Pitman => '↋',
            Self::DsaAscii | Self::Forte => 'E',
            Self::Hex => 'B',
        }
    }

    /// Encodes a digit value in `0..=11` into its glyph in this dialect.
    pub const fn encode_digit(self, value: u8) -> Option<char> {
        match value {
            0..=9 => Some((b'0' + value) as char),
            10 => Some(self.ten()),
            11 => Some(self.eleven()),
            _ => None,
        }
    }
}

/// Decodes any recognized base-12 digit glyph into its value in `0..=11`.
///
/// Accepts ASCII `0`–`9` plus all standard transdecimal conventions:
/// - Ten: `ᘔ`, `↊`, `X`, `x`, `T`, `t`, `A`, `a`
/// - Eleven: `Ɛ`, `ɛ`, `↋`, `E`, `e`, `B`, `b`
pub const fn decode_dozenal_digit(ch: char) -> Option<u8> {
    match ch {
        '0'..='9' => Some((ch as u8) - b'0'),
        'ᘔ' | '↊' | 'X' | 'x' | 'T' | 't' | 'A' | 'a' => Some(10),
        'Ɛ' | 'ɛ' | '↋' | 'E' | 'e' | 'B' | 'b' => Some(11),
        _ => None,
    }
}

/// Rounding mode used when truncating repeating or long fractional expansions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum RoundingMode {
    /// Round ties to the nearest even digit (banker's rounding).
    #[default]
    HalfEven,
    /// Round ties away from zero (`>= 6` in base 12, `>= 5` in base 10).
    HalfUp,
    /// Truncate toward zero without rounding.
    Truncate,
}

/// Formatting options for base-12 number rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormatOptions {
    /// Glyph dialect for ten and eleven (defaults to `ᘔ`/`Ɛ`).
    #[serde(default)]
    pub dialect: Dialect,
    /// Radix point character (defaults to `;`, the Humphrey point).
    #[serde(default = "default_radix_point")]
    pub radix_point: char,
    /// Maximum fractional digits for rounded output (defaults to `8`).
    #[serde(default = "default_precision")]
    pub precision: usize,
    /// Rounding mode for rounded output.
    #[serde(default)]
    pub rounding: RoundingMode,
    /// Optional integer digit grouping width (e.g., `3` for mo-blocks, `4` for quadqua).
    #[serde(default)]
    pub group_size: Option<usize>,
    /// Separator inserted between integer digit groups when `group_size` is set.
    #[serde(default = "default_group_separator")]
    pub group_separator: char,
}

const fn default_radix_point() -> char {
    ';'
}

const fn default_precision() -> usize {
    8
}

const fn default_group_separator() -> char {
    ','
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            dialect: Dialect::default(),
            radix_point: default_radix_point(),
            precision: default_precision(),
            rounding: RoundingMode::default(),
            group_size: None,
            group_separator: default_group_separator(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dialect_is_syllabics() {
        assert_eq!(Dialect::default(), Dialect::Syllabics);
        assert_eq!(Dialect::default().ten(), 'ᘔ');
        assert_eq!(Dialect::default().eleven(), 'Ɛ');
    }

    #[test]
    fn dialect_encodes_all_digits() {
        for dialect in [
            Dialect::Syllabics,
            Dialect::Pitman,
            Dialect::DsaAscii,
            Dialect::Forte,
            Dialect::Hex,
        ] {
            for d in 0..=11 {
                let ch = dialect.encode_digit(d).unwrap();
                assert_eq!(decode_dozenal_digit(ch), Some(d));
            }
            assert_eq!(dialect.encode_digit(12), None);
        }
        assert_eq!(decode_dozenal_digit('z'), None);
    }
}
