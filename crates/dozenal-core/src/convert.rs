//! Exact base-10 ↔ base-12 parsing, formatting, repetend detection, and divisibility analysis.

use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::bigint::{BigUint, MAX_EXPONENT, Rational};
use crate::dialect::{Dialect, FormatOptions, RoundingMode, decode_dozenal_digit};
use crate::error::DozenalError;

/// Maximum length of a repeating fractional cycle detected explicitly before truncating.
pub const MAX_CYCLE_DIGITS: usize = 128;

/// Maximum fractional precision formatted by [`format_dozenal_rounded`] and [`format_dozenal_result`].
pub const MAX_PRECISION: usize = 256;

/// Maximum input string length accepted by number parsers.
pub const MAX_INPUT_LEN: usize = 512;

/// Describes a repeating fractional tail in a positional expansion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repetend {
    /// Non-repeating fractional digits preceding the cycle.
    pub pre_period: String,
    /// Repeating cycle of digits.
    pub cycle: String,
    /// Length of the repeating cycle in digits.
    pub period_length: usize,
}

/// Complete result of converting a value to base 12 (or base 10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConversionResult {
    /// Exact representation using `(cycle)` notation when repeating (e.g., `17;Ɛ(4972)`).
    pub exact: String,
    /// Rounded representation capped at the requested fractional precision.
    pub rounded: String,
    /// Decimal (`base-10`) representation of the same value.
    pub decimal: String,
    /// Exact rational numerator in base 10 (signed).
    pub numerator: String,
    /// Exact rational denominator in base 10 (positive).
    pub denominator: String,
    /// `true` when the expansion terminates cleanly in the target base.
    pub terminates: bool,
    /// Repeating cycle metadata when the expansion repeats within [`MAX_CYCLE_DIGITS`].
    pub repetend: Option<Repetend>,
    /// Base-12 divisors (from `2..=13`) when the value is an integer.
    pub integer_divisors: Vec<u8>,
}

/// Parses a decimal (base-10) number string into an exact [`Rational`].
///
/// Accepts integers (`35`), decimals (`19.95`), repeating notation (`0.(3)`, `0.1(6)`),
/// vulgar fractions (`3/4`, `-5/12`), and scientific notation (`1.25e6`, `2.5E-3`).
pub fn parse_decimal(input: &str) -> Result<Rational, DozenalError> {
    parse_number_in_base(input, 10)
}

/// Parses a duodecimal (base-12) number string into an exact [`Rational`].
///
/// Accepts any transdecimal dialect (`ᘔ`/`Ɛ`, `↊`/`↋`, `X`/`E`, `T`/`E`, `A`/`B`),
/// Humphrey points (`;`) or periods (`.`), repeating notation (`0;1(2497)`), vulgar
/// fractions (`3/4`, `ᘔ/Ɛ`), and explicit scientific notation (`1;23*10^4`, `1;23*12^4`).
pub fn parse_dozenal(input: &str) -> Result<Rational, DozenalError> {
    parse_number_in_base(input, 12)
}

/// Converts a base-10 string into base 12 using default options (`ᘔ`/`Ɛ`, Humphrey point `;`).
pub fn decimal_to_dozenal(
    input: &str,
    options: &FormatOptions,
) -> Result<ConversionResult, DozenalError> {
    let rational = parse_decimal(input)?;
    Ok(format_dozenal_result(&rational, options))
}

/// Converts a base-12 string into base 10 (and canonical base-12 forms).
pub fn dozenal_to_decimal(
    input: &str,
    options: &FormatOptions,
) -> Result<ConversionResult, DozenalError> {
    let rational = parse_dozenal(input)?;
    Ok(format_dozenal_result(&rational, options))
}

/// Formats an exact [`Rational`] into a full [`ConversionResult`].
pub fn format_dozenal_result(rational: &Rational, options: &FormatOptions) -> ConversionResult {
    let base12 = format_in_radix(rational, 12, options);
    let dec_opts = FormatOptions {
        dialect: Dialect::Syllabics,
        radix_point: '.',
        precision: options.precision,
        rounding: options.rounding,
        group_size: None,
        group_separator: ',',
    };
    let base10 = format_in_radix(rational, 10, &dec_opts);
    let numerator = if rational.is_negative() {
        format!("-{}", rational.numer().to_decimal_string())
    } else {
        rational.numer().to_decimal_string()
    };
    let denominator = rational.denom().to_decimal_string();
    let integer_divisors = if rational.is_integer() {
        compute_small_divisors(rational.numer())
    } else {
        Vec::new()
    };

    ConversionResult {
        exact: base12.exact,
        rounded: base12.rounded,
        decimal: if base10.terminates || base10.repetend.is_some() {
            base10.exact
        } else {
            base10.rounded
        },
        numerator,
        denominator,
        terminates: base12.terminates,
        repetend: base12.repetend,
        integer_divisors,
    }
}

/// Formats an exact [`Rational`] as a base-12 string (exact with `(cycle)` if repeating).
pub fn format_dozenal_exact(rational: &Rational, options: &FormatOptions) -> String {
    format_in_radix(rational, 12, options).exact
}

/// Formats an exact [`Rational`] rounded to `options.precision` base-12 fractional digits.
pub fn format_dozenal_rounded(rational: &Rational, options: &FormatOptions) -> String {
    format_in_radix(rational, 12, options).rounded
}

/// Checks whether a reduced rational terminates in base 12 (denominator has only prime factors `2` and `3`).
pub fn terminates_in_base12(rational: &Rational) -> bool {
    let mut den = rational.denom().clone();
    while let Ok((next, 0)) = den.div_rem_u32(2) {
        den = next;
    }
    while let Ok((next, 0)) = den.div_rem_u32(3) {
        den = next;
    }
    den.is_one()
}

fn compute_small_divisors(value: &BigUint) -> Vec<u8> {
    if value.is_zero() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for divisor in 2_u8..=13 {
        if let Ok((_, 0)) = value.div_rem_u32(u32::from(divisor)) {
            out.push(divisor);
        }
    }
    out
}

fn parse_number_in_base(raw: &str, radix: u8) -> Result<Rational, DozenalError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DozenalError::EmptyInput);
    }
    if trimmed.len() > MAX_INPUT_LEN {
        return Err(DozenalError::LimitExceeded("number string too long"));
    }
    // Strip optional base-12 trailing tags like `₁₂` or `_z` or `_12`.
    let cleaned = if radix == 12 {
        trimmed
            .strip_suffix("₁₂")
            .or_else(|| trimmed.strip_suffix("_12"))
            .or_else(|| trimmed.strip_suffix("_z"))
            .unwrap_or(trimmed)
    } else {
        trimmed.strip_suffix("₁₀").unwrap_or(trimmed)
    };
    if cleaned.is_empty() {
        return Err(DozenalError::InvalidNumber {
            radix,
            detail: "missing digits".to_owned(),
        });
    }

    if let Some((left, right)) = cleaned.split_once('/') {
        let numer = parse_scalar_in_base(left.trim(), radix)?;
        let denom = parse_scalar_in_base(right.trim(), radix)?;
        return numer.div(&denom);
    }
    parse_scalar_in_base(cleaned, radix)
}

fn parse_scalar_in_base(text: &str, radix: u8) -> Result<Rational, DozenalError> {
    let (neg, body) = match text.chars().next() {
        Some('-') => (true, &text[1..]),
        Some('+') => (false, &text[1..]),
        _ => (false, text),
    };
    let body = body.trim();
    if body.is_empty() {
        return Err(DozenalError::InvalidNumber {
            radix,
            detail: "missing digits after sign".to_owned(),
        });
    }

    let (mantissa, exponent) = split_exponent(body, radix)?;
    let value = parse_mantissa(mantissa, radix)?;
    let scaled = if exponent == 0 {
        value
    } else {
        let scale = Rational::from_i128(i128::from(radix)).pow_i32(exponent)?;
        value.mul(&scale)?
    };
    Ok(if neg { scaled.negate() } else { scaled })
}

fn split_exponent(body: &str, radix: u8) -> Result<(&str, i32), DozenalError> {
    if radix == 12 {
        for marker in ["*10^", "*12^", "×10^", "×12^", "p", "P"] {
            if let Some((left, right)) = body.split_once(marker) {
                let exp = parse_signed_exp(right, radix)?;
                return Ok((left.trim(), exp));
            }
        }
        return Ok((body, 0));
    }
    if let Some(pos) = body.find(['e', 'E']) {
        let (left, right) = body.split_at(pos);
        let exp = parse_signed_exp(&right[1..], 10)?;
        return Ok((left.trim(), exp));
    }
    Ok((body, 0))
}

fn parse_signed_exp(raw: &str, radix: u8) -> Result<i32, DozenalError> {
    let text = raw.trim();
    let (neg, digits) = match text.chars().next() {
        Some('-') => (true, &text[1..]),
        Some('+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mag = parse_digits(digits, radix)?;
    let Some(val) = mag.to_u64() else {
        return Err(DozenalError::LimitExceeded("exponent exceeds maximum"));
    };
    if val > u64::from(MAX_EXPONENT) {
        return Err(DozenalError::LimitExceeded("exponent exceeds maximum"));
    }
    let signed =
        i32::try_from(val).map_err(|_| DozenalError::LimitExceeded("exponent exceeds maximum"))?;
    Ok(if neg { -signed } else { signed })
}

fn parse_mantissa(raw: &str, radix: u8) -> Result<Rational, DozenalError> {
    let compact: String = raw.chars().filter(|&ch| ch != '_' && ch != ',').collect();
    let point_idx = if radix == 12 {
        compact.find([';', '.'])
    } else {
        compact.find('.')
    };

    let (int_part, frac_part) = point_idx.map_or((compact.as_str(), ""), |idx| {
        (&compact[..idx], &compact[idx + 1..])
    });

    if int_part.is_empty() && frac_part.is_empty() {
        return Err(DozenalError::InvalidNumber {
            radix,
            detail: "no digits found".to_owned(),
        });
    }

    let integer = if int_part.is_empty() {
        Rational::zero()
    } else {
        let int_val = parse_digits(int_part, radix)?;
        Rational::new(false, &int_val, &BigUint::one())?
    };

    if frac_part.is_empty() {
        return Ok(integer);
    }

    let frac = parse_fractional_part(frac_part, radix)?;
    integer.add(&frac)
}

fn parse_fractional_part(frac: &str, radix: u8) -> Result<Rational, DozenalError> {
    let (non_rep, rep, has_parens) = if let Some(open) = frac.find('(') {
        let Some(close) = frac.strip_suffix(')') else {
            return Err(DozenalError::InvalidNumber {
                radix,
                detail: "unclosed repeating cycle '('".to_owned(),
            });
        };
        (&close[..open], &close[open + 1..], true)
    } else {
        (frac, "", false)
    };

    if has_parens && rep.is_empty() {
        return Err(DozenalError::InvalidNumber {
            radix,
            detail: "empty repeating cycle '()'".to_owned(),
        });
    }

    let base = BigUint::from_u64(u64::from(radix));
    let non_rep_len = u32::try_from(non_rep.chars().count())
        .map_err(|_| DozenalError::LimitExceeded("fraction too long"))?;
    let non_rep_val = if non_rep.is_empty() {
        Rational::zero()
    } else {
        let num = parse_digits(non_rep, radix)?;
        let den = base.pow_u32(non_rep_len)?;
        Rational::new(false, &num, &den)?
    };

    if rep.is_empty() {
        return Ok(non_rep_val);
    }

    let cycle_width = u32::try_from(rep.chars().count())
        .map_err(|_| DozenalError::LimitExceeded("repeating cycle too long"))?;
    let cycle_num = parse_digits(rep, radix)?;
    let cycle_denom_base = base
        .pow_u32(cycle_width)?
        .checked_sub(&BigUint::one())
        .unwrap_or_else(BigUint::one);
    let cycle_denom = cycle_denom_base.mul(&base.pow_u32(non_rep_len)?);
    let rep_val = Rational::new(false, &cycle_num, &cycle_denom)?;
    non_rep_val.add(&rep_val)
}

fn parse_digits(text: &str, radix: u8) -> Result<BigUint, DozenalError> {
    if radix == 12 {
        BigUint::from_digits(text, 12, decode_dozenal_digit)
    } else {
        BigUint::from_digits(text, 10, |ch| {
            ch.to_digit(10).and_then(|digit| u8::try_from(digit).ok())
        })
    }
}

struct FormattedRadix {
    exact: String,
    rounded: String,
    terminates: bool,
    repetend: Option<Repetend>,
}

fn format_in_radix(rational: &Rational, radix: u8, options: &FormatOptions) -> FormattedRadix {
    let encode = |digit: u8| -> char {
        if radix == 12 {
            options.dialect.encode_digit(digit).unwrap_or('?')
        } else {
            (b'0' + digit) as char
        }
    };
    let sign = if rational.is_negative() { "-" } else { "" };
    let Ok((int_part, rem)) = rational.numer().div_rem(rational.denom()) else {
        return FormattedRadix {
            exact: "0".to_owned(),
            rounded: "0".to_owned(),
            terminates: true,
            repetend: None,
        };
    };

    let int_str = apply_grouping(
        &int_part.to_radix_string(radix, encode),
        options.group_size,
        options.group_separator,
    );

    if rem.is_zero() {
        let plain = format!("{sign}{int_str}");
        return FormattedRadix {
            exact: plain.clone(),
            rounded: plain,
            terminates: true,
            repetend: None,
        };
    }

    let (exact_frac, terminates, repetend) =
        expand_exact_fraction(&rem, rational.denom(), radix, encode);
    let exact = format!("{sign}{int_str}{}{exact_frac}", options.radix_point);
    let rounded = format_rounded_fraction(rational, radix, options, encode);

    FormattedRadix {
        exact,
        rounded,
        terminates,
        repetend,
    }
}

fn expand_exact_fraction<F>(
    initial_rem: &BigUint,
    denom: &BigUint,
    radix: u8,
    mut encode: F,
) -> (String, bool, Option<Repetend>)
where
    F: FnMut(u8) -> char,
{
    let mut rem = initial_rem.clone();
    let mut seen: HashMap<BigUint, usize> = HashMap::new();
    let mut digits = Vec::new();

    while !rem.is_zero() {
        if let Some(&start) = seen.get(&rem) {
            let pre: String = digits[..start].iter().copied().collect();
            let cyc: String = digits[start..].iter().copied().collect();
            let period_length = digits.len() - start;
            let formatted = format!("{pre}({cyc})");
            return (
                formatted,
                false,
                Some(Repetend {
                    pre_period: pre,
                    cycle: cyc,
                    period_length,
                }),
            );
        }
        if digits.len() >= MAX_CYCLE_DIGITS {
            break;
        }
        seen.insert(rem.clone(), digits.len());
        rem.mul_u32_assign(u32::from(radix));
        let Ok((quot, next_rem)) = rem.div_rem(denom) else {
            break;
        };
        let digit = u8::try_from(quot.to_u64().unwrap_or(0)).unwrap_or(0);
        digits.push(encode(digit));
        rem = next_rem;
    }

    let raw: String = digits.into_iter().collect();
    if rem.is_zero() {
        (raw, true, None)
    } else {
        (format!("{raw}..."), false, None)
    }
}

fn format_rounded_fraction<F>(
    rational: &Rational,
    radix: u8,
    options: &FormatOptions,
    mut encode: F,
) -> String
where
    F: FnMut(u8) -> char,
{
    let precision = options.precision.min(MAX_PRECISION);
    let Ok((mut int_part, mut rem)) = rational.numer().div_rem(rational.denom()) else {
        return "0".to_owned();
    };
    let mut frac_digits = Vec::with_capacity(precision);

    for _ in 0..precision {
        if rem.is_zero() {
            break;
        }
        rem.mul_u32_assign(u32::from(radix));
        let Ok((quot, next_rem)) = rem.div_rem(rational.denom()) else {
            break;
        };
        frac_digits.push(u8::try_from(quot.to_u64().unwrap_or(0)).unwrap_or(0));
        rem = next_rem;
    }

    let round_up = should_round_up(&rem, rational.denom(), &int_part, &frac_digits, options);
    if round_up {
        propagate_round_carry(&mut int_part, &mut frac_digits, radix);
    }

    while frac_digits.last() == Some(&0) {
        frac_digits.pop();
    }

    let sign = if rational.is_negative() && (!int_part.is_zero() || !frac_digits.is_empty()) {
        "-"
    } else {
        ""
    };
    let int_str = apply_grouping(
        &int_part.to_radix_string(radix, &mut encode),
        options.group_size,
        options.group_separator,
    );

    if frac_digits.is_empty() {
        format!("{sign}{int_str}")
    } else {
        let frac_str: String = frac_digits.into_iter().map(encode).collect();
        format!("{sign}{int_str}{}{frac_str}", options.radix_point)
    }
}

fn should_round_up(
    rem: &BigUint,
    denom: &BigUint,
    int_part: &BigUint,
    frac_digits: &[u8],
    options: &FormatOptions,
) -> bool {
    if rem.is_zero() || options.rounding == RoundingMode::Truncate {
        return false;
    }
    let mut doubled = rem.clone();
    doubled.mul_u32_assign(2);
    match doubled.cmp(denom) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match options.rounding {
            RoundingMode::HalfUp => true,
            RoundingMode::HalfEven => frac_digits
                .last()
                .map_or_else(|| !int_part.is_even(), |&last| last % 2 == 1),
            RoundingMode::Truncate => false,
        },
    }
}

fn propagate_round_carry(int_part: &mut BigUint, frac_digits: &mut [u8], radix: u8) {
    for digit in frac_digits.iter_mut().rev() {
        if *digit + 1 < radix {
            *digit += 1;
            return;
        }
        *digit = 0;
    }
    int_part.add_u32_assign(1);
}

fn apply_grouping(digits: &str, group_size: Option<usize>, separator: char) -> String {
    let Some(size) = group_size.filter(|&size| size > 0) else {
        return digits.to_owned();
    };
    let chars: Vec<char> = digits.chars().collect();
    if chars.len() <= size {
        return digits.to_owned();
    }
    let mut out = String::with_capacity(digits.len() + chars.len() / size);
    for (idx, ch) in chars.iter().enumerate() {
        let remaining = chars.len() - idx;
        if idx > 0 && remaining.is_multiple_of(size) {
            out.push(separator);
        }
        out.push(*ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_integers_with_default_syllabics_dialect() {
        let opts = FormatOptions::default();
        assert_eq!(decimal_to_dozenal("35", &opts).unwrap().exact, "2Ɛ");
        assert_eq!(decimal_to_dozenal("47", &opts).unwrap().exact, "3Ɛ");
        assert_eq!(decimal_to_dozenal("10", &opts).unwrap().exact, "ᘔ");
        assert_eq!(decimal_to_dozenal("11", &opts).unwrap().exact, "Ɛ");
        assert_eq!(decimal_to_dozenal("144", &opts).unwrap().exact, "100");
        assert_eq!(decimal_to_dozenal("2027", &opts).unwrap().exact, "120Ɛ");
        assert_eq!(decimal_to_dozenal("-35", &opts).unwrap().exact, "-2Ɛ");
    }

    #[test]
    fn detects_exact_terminating_and_repeating_fractions() {
        let opts = FormatOptions::default();
        let third = decimal_to_dozenal("1/3", &opts).unwrap();
        assert_eq!(third.exact, "0;4");
        assert!(third.terminates);

        let fifth = decimal_to_dozenal("0.2", &opts).unwrap();
        assert_eq!(fifth.exact, "0;(2497)");
        assert!(!fifth.terminates);
        assert_eq!(fifth.repetend.as_ref().unwrap().period_length, 4);

        let price = decimal_to_dozenal("19.95", &opts).unwrap();
        assert_eq!(price.exact, "17;Ɛ(4972)");
        assert_eq!(price.rounded, "17;Ɛ4972497");
        assert_eq!(price.numerator, "399");
        assert_eq!(price.denominator, "20");

        let seventh = decimal_to_dozenal("1/7", &opts).unwrap();
        assert_eq!(seventh.exact, "0;(186ᘔ35)");
    }

    #[test]
    fn roundtrips_repeating_and_pitman_inputs() {
        let pitman = FormatOptions {
            dialect: Dialect::Pitman,
            ..FormatOptions::default()
        };
        let back = dozenal_to_decimal("17;↋(4972)", &pitman).unwrap();
        assert_eq!(back.decimal, "19.95");
        assert_eq!(back.exact, "17;↋(4972)");

        let sci = dozenal_to_decimal("1;6*10^2", &FormatOptions::default()).unwrap();
        assert_eq!(sci.decimal, "216");
    }

    #[test]
    fn grouping_and_divisibility_work() {
        let opts = FormatOptions {
            group_size: Some(3),
            group_separator: ',',
            ..FormatOptions::default()
        };
        let res = decimal_to_dozenal("20736", &opts).unwrap();
        assert_eq!(res.exact, "10,000");
        assert!(res.integer_divisors.contains(&12));
        assert!(res.integer_divisors.contains(&9));
    }
}
