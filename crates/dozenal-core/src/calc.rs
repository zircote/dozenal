//! Exact rational arithmetic evaluator for base-12 (duodecimal) expressions.
//!
//! Supports `+`, `-`, `*`, `/`, `^` (integer powers), unary negation, parentheses,
//! Humphrey points (`;`), and all recognized base-12 digit dialects (`ᘔ`/`Ɛ`, `↊`/`↋`,
//! `X`/`E`, `T`/`E`, `A`/`B`).

use crate::bigint::Rational;
use crate::convert::{ConversionResult, format_dozenal_result, parse_dozenal};
use crate::dialect::{FormatOptions, decode_dozenal_digit};
use crate::error::DozenalError;

/// Maximum input length in bytes accepted by [`evaluate_dozenal`] and [`evaluate_dozenal_rational`].
pub const MAX_EXPRESSION_LEN: usize = 2_048;

/// Maximum token count permitted in a single arithmetic expression.
const MAX_TOKENS: usize = 512;

/// Maximum recursion depth for parenthesized, unary, and exponentiation expressions.
const MAX_DEPTH: usize = 64;

/// Evaluates a base-12 arithmetic expression and returns its exact [`ConversionResult`].
pub fn evaluate_dozenal(
    expression: &str,
    options: &FormatOptions,
) -> Result<ConversionResult, DozenalError> {
    let rational = evaluate_dozenal_rational(expression)?;
    Ok(format_dozenal_result(&rational, options))
}

/// Evaluates a base-12 arithmetic expression into an exact [`Rational`].
pub fn evaluate_dozenal_rational(expression: &str) -> Result<Rational, DozenalError> {
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return Err(DozenalError::EmptyInput);
    }
    if trimmed.len() > MAX_EXPRESSION_LEN {
        return Err(DozenalError::LimitExceeded("expression too long"));
    }
    let tokens = tokenize(trimmed)?;
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        depth: 0,
    };
    let result = parser.parse_add_sub()?;
    if parser.pos < parser.tokens.len() {
        return Err(DozenalError::InvalidExpression(
            "unexpected trailing tokens".to_owned(),
        ));
    }
    Ok(result)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Number(Rational),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Result<Vec<Token>, DozenalError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut idx = 0_usize;

    while idx < chars.len() {
        let ch = chars[idx];
        if ch.is_whitespace() {
            idx += 1;
            continue;
        }
        let simple = match ch {
            '+' => Some(Token::Plus),
            '-' | '−' => Some(Token::Minus),
            '*' | '×' => Some(Token::Star),
            '/' | '÷' => Some(Token::Slash),
            '^' => Some(Token::Caret),
            '(' => Some(Token::LParen),
            ')' => Some(Token::RParen),
            _ => None,
        };
        if let Some(tok) = simple {
            if tokens.len() >= MAX_TOKENS {
                return Err(DozenalError::LimitExceeded(
                    "expression has too many tokens",
                ));
            }
            tokens.push(tok);
            idx += 1;
            continue;
        }
        if decode_dozenal_digit(ch).is_some() || matches!(ch, ';' | '.') {
            if tokens.len() >= MAX_TOKENS {
                return Err(DozenalError::LimitExceeded(
                    "expression has too many tokens",
                ));
            }
            let start = idx;
            while idx < chars.len()
                && (decode_dozenal_digit(chars[idx]).is_some()
                    || matches!(chars[idx], ';' | '.' | '_'))
            {
                idx += 1;
            }
            let literal: String = chars[start..idx].iter().collect();
            let value = parse_dozenal(&literal)?;
            tokens.push(Token::Number(value));
            continue;
        }
        return Err(DozenalError::InvalidExpression(format!(
            "unexpected character '{ch}'"
        )));
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next_token(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn parse_add_sub(&mut self) -> Result<Rational, DozenalError> {
        let mut lhs = self.parse_mul_div()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Plus => {
                    self.pos += 1;
                    let rhs = self.parse_mul_div()?;
                    lhs = lhs.add(&rhs)?;
                },
                Token::Minus => {
                    self.pos += 1;
                    let rhs = self.parse_mul_div()?;
                    lhs = lhs.sub(&rhs)?;
                },
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<Rational, DozenalError> {
        let mut lhs = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Star => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    lhs = lhs.mul(&rhs)?;
                },
                Token::Slash => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    lhs = lhs.div(&rhs)?;
                },
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Rational, DozenalError> {
        match self.peek() {
            Some(Token::Plus) => {
                self.pos += 1;
                self.with_depth(Self::parse_unary)
            },
            Some(Token::Minus) => {
                self.pos += 1;
                Ok(self.with_depth(Self::parse_unary)?.negate())
            },
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<Rational, DozenalError> {
        let base = self.parse_primary()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.pos += 1;
            let exp_val = self.with_depth(Self::parse_unary)?;
            if !exp_val.is_integer() {
                return Err(DozenalError::InvalidExpression(
                    "exponent must be an exact integer".to_owned(),
                ));
            }
            let Some(mag) = exp_val.numer().to_u64() else {
                return Err(DozenalError::LimitExceeded("exponent exceeds maximum"));
            };
            let exp_i32 = i32::try_from(mag)
                .map_err(|_| DozenalError::LimitExceeded("exponent exceeds maximum"))?;
            let signed = if exp_val.is_negative() {
                -exp_i32
            } else {
                exp_i32
            };
            return base.pow_i32(signed);
        }
        Ok(base)
    }

    fn with_depth(
        &mut self,
        f: fn(&mut Self) -> Result<Rational, DozenalError>,
    ) -> Result<Rational, DozenalError> {
        if self.depth >= MAX_DEPTH {
            return Err(DozenalError::LimitExceeded("expression nested too deeply"));
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }

    fn parse_primary(&mut self) -> Result<Rational, DozenalError> {
        match self.next_token().cloned() {
            Some(Token::Number(val)) => Ok(val),
            Some(Token::LParen) => {
                let inner = self.with_depth(Self::parse_add_sub)?;
                if !matches!(self.next_token(), Some(Token::RParen)) {
                    return Err(DozenalError::InvalidExpression(
                        "missing closing ')'".to_owned(),
                    ));
                }
                Ok(inner)
            },
            _ => Err(DozenalError::InvalidExpression(
                "expected base-12 number or '('".to_owned(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_exact_base12_expressions() {
        let opts = FormatOptions::default();
        // 2Ɛ₁₂ (35) + 1 = 30₁₂ (36)
        assert_eq!(evaluate_dozenal("2Ɛ + 1", &opts).unwrap().exact, "30");
        // (1/3) + (1/6) = 0;6
        assert_eq!(
            evaluate_dozenal("(1 / 3) + (1 / 6)", &opts).unwrap().exact,
            "0;6"
        );
        // ᘔ * Ɛ = 10 * 11 = 110₁₀ = 92₁₂
        assert_eq!(evaluate_dozenal("ᘔ * Ɛ", &opts).unwrap().exact, "92");
        // 10^2 = 100₁₂ = 144₁₀
        assert_eq!(evaluate_dozenal("10 ^ 2", &opts).unwrap().decimal, "144");
        // Negative exponent: 2^-2 = 1/4 = 0;3₁₂
        assert_eq!(evaluate_dozenal("2 ^ -2", &opts).unwrap().exact, "0;3");
    }

    #[test]
    fn rejects_invalid_expressions() {
        let opts = FormatOptions::default();
        assert!(evaluate_dozenal("", &opts).is_err());
        assert!(evaluate_dozenal("1 / 0", &opts).is_err());
        assert!(evaluate_dozenal("(1 + 2", &opts).is_err());
        assert!(evaluate_dozenal("2 ^ 0;6", &opts).is_err());
    }
}
