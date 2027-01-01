//! Error types for duodecimal parsing, evaluation, and conversion.

use thiserror::Error;

/// Errors returned by `dozenal-core` operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DozenalError {
    /// Input text was empty where a value or expression was required.
    #[error("input is empty")]
    EmptyInput,

    /// Input exceeded a configured safety limit (digit count, exponent, or length).
    #[error("input exceeds safety limit: {0}")]
    LimitExceeded(&'static str),

    /// Input could not be parsed as a valid number in the expected radix.
    #[error("invalid {radix}-base number: {detail}")]
    InvalidNumber {
        /// Expected numeric base (`10` or `12`).
        radix: u8,
        /// Human-readable reason parsing failed.
        detail: String,
    },

    /// Input could not be parsed as an English number phrase.
    #[error("invalid number phrase: {0}")]
    InvalidWordNumber(String),

    /// Division or modulo by zero was attempted.
    #[error("division by zero")]
    DivisionByZero,

    /// Arithmetic expression contained invalid syntax or an unsupported operation.
    #[error("invalid expression: {0}")]
    InvalidExpression(String),

    /// Unit conversion received an unknown or dimensionally incompatible unit.
    #[error("unit conversion error: {0}")]
    UnitError(String),

    /// Music pitch-class input was invalid.
    #[error("invalid pitch class: {0}")]
    InvalidPitchClass(String),
}
