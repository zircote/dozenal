//! Foundational Rust crate for exact duodecimal (base-12 / dozenal) conversion, written
//! number-word translation, whole string-blob rewriting, rational arithmetic, and dozenal
//! domain utilities.
//!
//! By default, `dozenal-core` uses [`Dialect::Syllabics`] (`ᘔ` for ten, `Ɛ` for eleven)
//! and the Humphrey point (`;`) for fractional separation, while supporting Unicode 8.0
//! Pitman (`↊`/`↋`), DSA ASCII (`X`/`E`), Forte (`T`/`E`), and Hex (`A`/`B`) dialects.
//!
//! # Examples
//!
//! Convert base-10 numbers and fractions losslessly:
//!
//! ```
//! use dozenal_core::{FormatOptions, decimal_to_dozenal};
//!
//! let opts = FormatOptions::default();
//! assert_eq!(decimal_to_dozenal("35", &opts).unwrap().exact, "2Ɛ");
//! assert_eq!(decimal_to_dozenal("47", &opts).unwrap().exact, "3Ɛ");
//! assert_eq!(decimal_to_dozenal("1/3", &opts).unwrap().exact, "0;4");
//! assert_eq!(decimal_to_dozenal("19.95", &opts).unwrap().exact, "17;Ɛ(4972)");
//! ```
//!
//! Translate written English number words and mixed string blobs:
//!
//! ```
//! use dozenal_core::{BlobOptions, LexicalStyle, translate_blob, translate_number_words};
//!
//! assert_eq!(
//!     translate_number_words("thirty-five", LexicalStyle::Colloquial, 8).unwrap(),
//!     "twenty-elv"
//! );
//! assert_eq!(
//!     translate_number_words("forty-seven", LexicalStyle::Colloquial, 8).unwrap(),
//!     "thirty-elv"
//! );
//!
//! let blob = translate_blob(
//!     "Order 35 bolts and forty-seven nuts (see https://ex.org/v2/35).",
//!     &BlobOptions::default(),
//! );
//! assert_eq!(
//!     blob.translated,
//!     "Order 2Ɛ bolts and thirty-elv nuts (see https://ex.org/v2/35)."
//! );
//! ```

pub mod bigint;
pub mod blob;
pub mod calc;
pub mod convert;
pub mod dialect;
pub mod error;
pub mod lexical;
pub mod units;

pub use bigint::{BigUint, Rational};
pub use blob::{
    BlobOptions, BlobTranslation, FormMode, PercentageMode, SpanKind, TranslatedSpan,
    translate_blob,
};
pub use calc::{evaluate_dozenal, evaluate_dozenal_rational};
pub use convert::{
    ConversionResult, Repetend, decimal_to_dozenal, dozenal_to_decimal, format_dozenal_exact,
    format_dozenal_result, format_dozenal_rounded, parse_decimal, parse_dozenal,
    terminates_in_base12,
};
pub use dialect::{Dialect, FormatOptions, RoundingMode, decode_dozenal_digit};
pub use error::DozenalError;
pub use lexical::{
    CasePattern, LexicalStyle, NumberForm, ParsedWordNumber, format_dozenal_words,
    parse_english_number_words, translate_number_words,
};
pub use units::{
    Dimension, FeetInchesConversion, PitchClassAnalysis, TgmGravity, UnitConversionResult,
    analyze_pitch_classes, convert_unit, dozenal_feet_to_feet_inches, feet_inches_to_dozenal,
};
