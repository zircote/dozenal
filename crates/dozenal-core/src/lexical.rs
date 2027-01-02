//! English number-word parsing and dozenal number-word verbalization.
//!
//! Converts written English numbers such as `"thirty-five"`, `"forty-seventh"`, or
//! `"two thousand four hundred and thirty-five"` into exact [`Rational`] values and formats
//! them into spoken/written dozenal nomenclature.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::bigint::{BigUint, Rational};
use crate::convert::{format_dozenal_rounded, terminates_in_base12};
use crate::dialect::FormatOptions;
use crate::error::DozenalError;

/// Spoken/written nomenclature profile for rendering base-12 numbers as words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum LexicalStyle {
    /// English-adapted dozenal prose (`dek`, `elv`, `dozen`, `twenty`, `thirty`, ..., `dekty`,
    /// `elvty`, `gross`, `great-gross`). Example: `35₁₀` (`2Ɛ₁₂`) -> `"twenty-elv"`,
    /// `47₁₀` (`3Ɛ₁₂`) -> `"thirty-elv"`.
    #[default]
    Colloquial,
    /// Tom Pendlebury's DSGB system (`ten`, `elv`, `zen`, `twozen`, `gro`, `mo`).
    /// Example: `35₁₀` (`2Ɛ₁₂`) -> `"twozen-elv"`.
    Pendlebury,
    /// Traditional DSA / F. Emerson Andrews system (`dek`, `el`, `do`, `two-do`, `gro`, `mo`).
    /// Example: `35₁₀` (`2Ɛ₁₂`) -> `"two-do el"`.
    Dsa,
    /// John Volan's Systematic Dozenal Nomenclature (`nil..lev` + `-qua`/`-cia`).
    /// Example: `35₁₀` (`2Ɛ₁₂`) -> `"bi-unqua lev"`.
    Sdn,
}

/// Grammatical form of a parsed English number phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum NumberForm {
    /// Cardinal number (`thirty-five`, `two point five`).
    Cardinal,
    /// Ordinal number (`thirty-fifth`, `first`).
    Ordinal,
}

/// Parsed English number phrase along with its exact numeric value and grammatical form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedWordNumber {
    /// Exact numeric value.
    pub value: Rational,
    /// Whether the phrase was cardinal or ordinal.
    pub form: NumberForm,
}

/// Letter-casing pattern captured from source text to preserve formatting on replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CasePattern {
    /// All lowercase (`thirty-five`).
    Lower,
    /// All uppercase (`THIRTY-FIVE`).
    Upper,
    /// Title case across words (`Thirty-Five`).
    Title,
    /// Sentence case (`Thirty-five`).
    Sentence,
}

impl CasePattern {
    /// Detects the dominant casing pattern of `source`.
    pub fn detect(source: &str) -> Self {
        let mut saw_alpha = false;
        let mut all_upper = true;
        let mut all_lower = true;
        for ch in source.chars().filter(|ch| ch.is_alphabetic()) {
            saw_alpha = true;
            if !ch.is_uppercase() {
                all_upper = false;
            }
            if !ch.is_lowercase() {
                all_lower = false;
            }
        }
        if !saw_alpha || all_lower {
            return Self::Lower;
        }
        if all_upper {
            return Self::Upper;
        }
        let words: Vec<&str> = source
            .split(|ch: char| ch.is_whitespace() || ch == '-')
            .filter(|part| !part.is_empty())
            .collect();
        let all_titled = words.len() > 1
            && words
                .iter()
                .all(|word| word.chars().next().is_some_and(char::is_uppercase));
        if all_titled {
            Self::Title
        } else {
            Self::Sentence
        }
    }

    /// Applies this casing pattern to a lowercase `text`.
    pub fn apply(self, text: &str) -> String {
        match self {
            Self::Lower => text.to_owned(),
            Self::Upper => text.to_uppercase(),
            Self::Sentence => capitalize_first(text),
            Self::Title => title_case(text),
        }
    }
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(text.len());
    for upper in first.to_uppercase() {
        out.push(upper);
    }
    out.push_str(chars.as_str());
    out
}

fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start_of_word = true;
    for ch in text.chars() {
        if ch.is_alphabetic() && start_of_word {
            out.extend(ch.to_uppercase());
            start_of_word = false;
        } else {
            start_of_word = !ch.is_alphabetic() && (ch.is_whitespace() || ch == '-');
            out.push(ch);
        }
    }
    out
}

/// Maximum input length in bytes accepted by [`parse_english_number_words`].
pub const MAX_WORD_INPUT_LEN: usize = 1_024;

/// Maximum token count accepted by English number-word parsing.
const MAX_WORD_TOKENS: usize = 64;

/// Parses an English written number phrase into an exact [`ParsedWordNumber`].
///
/// Supports cardinals, ordinals, negatives, spoken decimals (`two point five`), spoken
/// fractions (`three quarters`, `one and a half`), and traditional counts (`two dozen`,
/// `four score and seven`).
pub fn parse_english_number_words(input: &str) -> Result<ParsedWordNumber, DozenalError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(DozenalError::EmptyInput);
    }
    if trimmed.len() > MAX_WORD_INPUT_LEN {
        return Err(DozenalError::LimitExceeded("number phrase too long"));
    }
    let tokens = tokenize_words(trimmed);
    if tokens.is_empty() {
        return Err(DozenalError::InvalidWordNumber(trimmed.to_owned()));
    }
    if tokens.len() > MAX_WORD_TOKENS {
        return Err(DozenalError::LimitExceeded(
            "number phrase has too many words",
        ));
    }
    parse_word_tokens(&tokens)
}

/// Translates an English written number phrase directly into dozenal number words,
/// preserving the original casing and ordinal/cardinal grammatical form.
pub fn translate_number_words(
    input: &str,
    style: LexicalStyle,
    precision: usize,
) -> Result<String, DozenalError> {
    let parsed = parse_english_number_words(input)?;
    let case = CasePattern::detect(input);
    let raw = format_dozenal_words(&parsed.value, style, parsed.form, precision);
    Ok(case.apply(&raw))
}

/// Formats an exact [`Rational`] as dozenal number words in the requested [`LexicalStyle`].
pub fn format_dozenal_words(
    value: &Rational,
    style: LexicalStyle,
    form: NumberForm,
    precision: usize,
) -> String {
    if value.is_zero() {
        return match (style, form) {
            (LexicalStyle::Sdn, NumberForm::Cardinal) => "nil".to_owned(),
            (LexicalStyle::Sdn, NumberForm::Ordinal) => "nilth".to_owned(),
            (_, NumberForm::Cardinal) => "zero".to_owned(),
            (_, NumberForm::Ordinal) => "zeroth".to_owned(),
        };
    }

    let prefix = if value.is_negative() { "minus " } else { "" };
    if value.is_integer() {
        let words = format_integer_words(value.numer(), style, form);
        return format!("{prefix}{words}");
    }

    let opts = FormatOptions {
        precision,
        ..FormatOptions::default()
    };
    let abs_val = if value.is_negative() {
        value.negate()
    } else {
        value.clone()
    };
    let formatted = format_dozenal_rounded(&abs_val, &opts);
    let (int_str, frac_str) = formatted.split_once(';').unwrap_or((&formatted, ""));
    let rounded_is_zero = int_str == "0" && frac_str.is_empty();
    let effective_prefix = if value.is_negative() && !rounded_is_zero {
        "minus "
    } else {
        ""
    };
    let int_words = if int_str == "0" {
        if style == LexicalStyle::Sdn {
            "nil".to_owned()
        } else {
            "zero".to_owned()
        }
    } else {
        let int_part = BigUint::from_digits(int_str, 12, crate::dialect::decode_dozenal_digit)
            .unwrap_or_else(|_| BigUint::zero());
        format_integer_words(&int_part, style, NumberForm::Cardinal)
    };
    if frac_str.is_empty() {
        return format!("{effective_prefix}{int_words}");
    }
    let frac_words: Vec<&str> = frac_str
        .chars()
        .map(|ch| {
            let digit = crate::dialect::decode_dozenal_digit(ch).unwrap_or(0);
            digit_word(digit, style)
        })
        .collect();
    let suffix = if terminates_in_base12(&abs_val) {
        ""
    } else {
        " (approx)"
    };
    format!(
        "{effective_prefix}{int_words} dit {}{suffix}",
        frac_words.join(" ")
    )
}

fn format_integer_words(value: &BigUint, style: LexicalStyle, form: NumberForm) -> String {
    let digits = to_base12_digits(value);
    let base_words = match style {
        LexicalStyle::Colloquial => format_colloquial_digits(&digits),
        LexicalStyle::Pendlebury => format_pendlebury_digits(&digits),
        LexicalStyle::Dsa => format_dsa_digits(&digits),
        LexicalStyle::Sdn => format_sdn_digits(&digits),
    };
    match form {
        NumberForm::Cardinal => base_words,
        NumberForm::Ordinal => ordinalize(&base_words),
    }
}

fn to_base12_digits(value: &BigUint) -> Vec<u8> {
    if value.is_zero() {
        return vec![0];
    }
    let mut cur = value.clone();
    let mut out = Vec::new();
    while !cur.is_zero() {
        let Ok((next, rem)) = cur.div_rem_u32(12) else {
            break;
        };
        out.push(u8::try_from(rem).unwrap_or(0));
        cur = next;
    }
    out.reverse();
    out
}

const fn digit_word(digit: u8, style: LexicalStyle) -> &'static str {
    match style {
        LexicalStyle::Colloquial => match digit {
            1 => "one",
            2 => "two",
            3 => "three",
            4 => "four",
            5 => "five",
            6 => "six",
            7 => "seven",
            8 => "eight",
            9 => "nine",
            10 => "dek",
            11 => "elv",
            _ => "zero",
        },
        LexicalStyle::Pendlebury => match digit {
            1 => "one",
            2 => "two",
            3 => "three",
            4 => "four",
            5 => "five",
            6 => "six",
            7 => "seven",
            8 => "eight",
            9 => "nine",
            10 => "ten",
            11 => "elv",
            _ => "zero",
        },
        LexicalStyle::Dsa => match digit {
            1 => "one",
            2 => "two",
            3 => "three",
            4 => "four",
            5 => "five",
            6 => "six",
            7 => "seven",
            8 => "eight",
            9 => "nine",
            10 => "dek",
            11 => "el",
            _ => "zero",
        },
        LexicalStyle::Sdn => match digit {
            1 => "un",
            2 => "bi",
            3 => "tri",
            4 => "quad",
            5 => "pent",
            6 => "hex",
            7 => "sept",
            8 => "oct",
            9 => "enna",
            10 => "dec",
            11 => "lev",
            _ => "nil",
        },
    }
}

fn format_colloquial_digits(digits: &[u8]) -> String {
    format_grouped_base12(
        digits,
        &["", "great-gross", "bi-mo", "tri-mo", "quad-mo"],
        format_colloquial_block,
    )
}

fn format_colloquial_block(gross: u8, dozen: u8, unit: u8) -> String {
    let mut parts = Vec::new();
    if gross > 0 {
        parts.push(format!(
            "{} gross",
            digit_word(gross, LexicalStyle::Colloquial)
        ));
    }
    let tail = format_colloquial_two(dozen, unit);
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts.join(" ")
}

fn format_colloquial_two(dozen: u8, unit: u8) -> String {
    let tens_word = match dozen {
        0 => {
            return if unit == 0 {
                String::new()
            } else {
                digit_word(unit, LexicalStyle::Colloquial).to_owned()
            };
        },
        1 => "dozen",
        2 => "twenty",
        3 => "thirty",
        4 => "forty",
        5 => "fifty",
        6 => "sixty",
        7 => "seventy",
        8 => "eighty",
        9 => "ninety",
        10 => "dekty",
        11 => "elvty",
        _ => "",
    };
    if unit == 0 {
        tens_word.to_owned()
    } else {
        format!("{tens_word}-{}", digit_word(unit, LexicalStyle::Colloquial))
    }
}

fn format_pendlebury_digits(digits: &[u8]) -> String {
    format_grouped_base12(
        digits,
        &["", "mo", "bi-mo", "tri-mo", "quad-mo"],
        format_pendlebury_block,
    )
}

fn format_pendlebury_block(gross: u8, dozen: u8, unit: u8) -> String {
    let mut parts = Vec::new();
    if gross > 0 {
        parts.push(format!(
            "{} gro",
            digit_word(gross, LexicalStyle::Pendlebury)
        ));
    }
    let dozen_str = match dozen {
        0 => String::new(),
        1 => "zen".to_owned(),
        _ => format!("{}zen", digit_word(dozen, LexicalStyle::Pendlebury)),
    };
    match (dozen_str.is_empty(), unit == 0) {
        (true, true) => {},
        (true, false) => parts.push(digit_word(unit, LexicalStyle::Pendlebury).to_owned()),
        (false, true) => parts.push(dozen_str),
        (false, false) => parts.push(format!(
            "{dozen_str}-{}",
            digit_word(unit, LexicalStyle::Pendlebury)
        )),
    }
    parts.join(" ")
}

fn format_dsa_digits(digits: &[u8]) -> String {
    format_grouped_base12(
        digits,
        &["", "mo", "bi-mo", "tri-mo", "quad-mo"],
        format_dsa_block,
    )
}

fn format_dsa_block(gross: u8, dozen: u8, unit: u8) -> String {
    let mut parts = Vec::new();
    if gross > 0 {
        parts.push(format!("{} gro", digit_word(gross, LexicalStyle::Dsa)));
    }
    match dozen {
        0 => {},
        1 => parts.push("do".to_owned()),
        _ => parts.push(format!("{}-do", digit_word(dozen, LexicalStyle::Dsa))),
    }
    if unit > 0 {
        parts.push(digit_word(unit, LexicalStyle::Dsa).to_owned());
    }
    parts.join(" ")
}

fn format_sdn_digits(digits: &[u8]) -> String {
    let len = digits.len();
    let mut parts = Vec::new();
    for (idx, &digit) in digits.iter().enumerate() {
        if digit == 0 {
            continue;
        }
        let power = len - 1 - idx;
        let root = digit_word(digit, LexicalStyle::Sdn);
        if power == 0 {
            parts.push(root.to_owned());
        } else {
            let scale = sdn_power_word(power);
            if digit == 1 {
                parts.push(scale);
            } else {
                parts.push(format!("{root}-{scale}"));
            }
        }
    }
    if parts.is_empty() {
        "nil".to_owned()
    } else {
        parts.join(" ")
    }
}

fn sdn_power_word(power: usize) -> String {
    let power_digits = to_base12_digits(&BigUint::from_u64(power as u64));
    let stem: String = power_digits
        .into_iter()
        .map(|digit| digit_word(digit, LexicalStyle::Sdn))
        .collect();
    format!("{stem}qua")
}

fn format_grouped_base12<F>(digits: &[u8], scales: &[&str], format_block: F) -> String
where
    F: Fn(u8, u8, u8) -> String,
{
    let mut groups = Vec::new();
    let mut end = digits.len();
    let mut scale_idx = 0_usize;
    while end > 0 {
        let start = end.saturating_sub(3);
        let slice = &digits[start..end];
        let (gross, dozen, unit) = match slice {
            [u] => (0, 0, *u),
            [d, u] => (0, *d, *u),
            [g, d, u] => (*g, *d, *u),
            _ => (0, 0, 0),
        };
        let block = format_block(gross, dozen, unit);
        if !block.is_empty() {
            let group = match scales.get(scale_idx).copied() {
                Some("") => block,
                Some(scale) => format!("{block} {scale}"),
                None => format!("{block} {}-mo", sdn_count_stem(scale_idx)),
            };
            groups.push(group);
        }
        end = start;
        scale_idx += 1;
    }
    groups.reverse();
    groups.join(" ")
}

fn sdn_count_stem(count: usize) -> String {
    to_base12_digits(&BigUint::from_u64(count as u64))
        .into_iter()
        .map(|digit| digit_word(digit, LexicalStyle::Sdn))
        .collect()
}

fn ordinalize(words: &str) -> String {
    let (prefix, last) = words
        .rfind([' ', '-'])
        .map_or(("", words), |pos| (&words[..=pos], &words[pos + 1..]));
    let ord = match last {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        _ if last.ends_with('y') => format!("{}ieth", &last[..last.len() - 1]),
        _ => format!("{last}th"),
    };
    format!("{prefix}{ord}")
}

fn tokenize_words(input: &str) -> Vec<String> {
    input
        .split(|ch: char| ch.is_whitespace() || ch == '-' || ch == ',')
        .filter(|tok| !tok.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub(crate) fn parse_word_tokens(tokens: &[String]) -> Result<ParsedWordNumber, DozenalError> {
    let mut idx = 0_usize;
    let mut neg = false;
    if let Some(first) = tokens.first()
        && matches!(first.as_str(), "minus" | "negative")
    {
        neg = true;
        idx = 1;
    }
    let slice = &tokens[idx..];
    if slice.is_empty() {
        return Err(DozenalError::InvalidWordNumber(
            "missing number words after sign".to_owned(),
        ));
    }

    if let Some(point_pos) = slice.iter().position(|tok| tok == "point") {
        let value = parse_spoken_decimal(slice, point_pos)?;
        return Ok(ParsedWordNumber {
            value: if neg { value.negate() } else { value },
            form: NumberForm::Cardinal,
        });
    }

    if let Some(frac) = try_parse_spoken_fraction(slice)? {
        return Ok(ParsedWordNumber {
            value: if neg { frac.negate() } else { frac },
            form: NumberForm::Cardinal,
        });
    }

    let (int_val, form) = parse_integer_word_tokens(slice)?;
    let rational = Rational::new(neg, &int_val, &BigUint::one())?;
    Ok(ParsedWordNumber {
        value: rational,
        form,
    })
}

fn parse_spoken_decimal(slice: &[String], point_pos: usize) -> Result<Rational, DozenalError> {
    let int_part = if point_pos == 0 {
        BigUint::zero()
    } else {
        let (val, form) = parse_integer_word_tokens(&slice[..point_pos])?;
        if form == NumberForm::Ordinal {
            return Err(DozenalError::InvalidWordNumber(
                "ordinal cannot precede 'point'".to_owned(),
            ));
        }
        val
    };
    let frac_tokens = &slice[point_pos + 1..];
    if frac_tokens.is_empty() {
        return Err(DozenalError::InvalidWordNumber(
            "missing digits after 'point'".to_owned(),
        ));
    }
    let mut frac_num = BigUint::zero();
    for tok in frac_tokens {
        let Some(digit) = single_digit_word(tok) else {
            return Err(DozenalError::InvalidWordNumber(format!(
                "expected single digit word after 'point', found '{tok}'"
            )));
        };
        frac_num.mul_u32_assign(10);
        frac_num.add_u32_assign(u32::from(digit));
    }
    let frac_len = u32::try_from(frac_tokens.len())
        .map_err(|_| DozenalError::LimitExceeded("decimal word phrase too long"))?;
    let den = BigUint::from_u64(10).pow_u32(frac_len)?;
    let whole = Rational::new(false, &int_part, &BigUint::one())?;
    let frac = Rational::new(false, &frac_num, &den)?;
    whole.add(&frac)
}

fn try_parse_spoken_fraction(slice: &[String]) -> Result<Option<Rational>, DozenalError> {
    let Some(last) = slice.last() else {
        return Ok(None);
    };
    let Some((den, is_plural)) = fraction_denom_word(last) else {
        return Ok(None);
    };
    if slice.len() == 1 {
        return Ok(None);
    }
    let before = &slice[..slice.len() - 1];
    if let Some(and_pos) = before.iter().rposition(|tok| tok == "and")
        && and_pos > 0
        && and_pos + 1 < before.len()
        && let Ok((whole_val, NumberForm::Cardinal)) = parse_integer_word_tokens(&before[..and_pos])
        && let Ok(num_val) = parse_fraction_numerator(&before[and_pos + 1..])
        && fraction_agrees_in_number(&num_val, is_plural)
    {
        let whole = Rational::new(false, &whole_val, &BigUint::one())?;
        let frac = Rational::new(false, &num_val, &BigUint::from_u64(den))?;
        return Ok(Some(whole.add(&frac)?));
    }
    if let Ok(num_val) = parse_fraction_numerator(before)
        && fraction_agrees_in_number(&num_val, is_plural)
    {
        let frac = Rational::new(false, &num_val, &BigUint::from_u64(den))?;
        return Ok(Some(frac));
    }
    Ok(None)
}

/// English singular fraction denominators (`third`, `fifth`, `quarter`, `half`) only pair with
/// a numerator of `1`; larger numerators require plural (`thirds`, `fifths`, `quarters`, `halves`).
/// This cleanly distinguishes ordinals (`thirty-fifth`, `twenty-third`) from fractions (`thirty fifths`).
fn fraction_agrees_in_number(numerator: &BigUint, is_plural: bool) -> bool {
    if numerator.is_one() {
        !is_plural
    } else {
        is_plural
    }
}

fn parse_fraction_numerator(tokens: &[String]) -> Result<BigUint, DozenalError> {
    if tokens.len() == 1 && matches!(tokens[0].as_str(), "a" | "an") {
        return Ok(BigUint::one());
    }
    let (val, form) = parse_integer_word_tokens(tokens)?;
    if form == NumberForm::Ordinal {
        return Err(DozenalError::InvalidWordNumber(
            "fraction numerator cannot be ordinal".to_owned(),
        ));
    }
    Ok(val)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockState {
    Empty,
    Tens,
    UnitOrTeen,
    Scale,
}

fn parse_integer_word_tokens(tokens: &[String]) -> Result<(BigUint, NumberForm), DozenalError> {
    let mut total = BigUint::zero();
    let mut current = BigUint::zero();
    let mut state = BlockState::Empty;
    let mut has_block_value = false;
    let mut saw_value = false;
    let mut saw_ordinal = false;

    for (idx, raw_tok) in tokens.iter().enumerate() {
        let tok = raw_tok.as_str();
        if tok == "and" {
            if state != BlockState::Scale || idx + 1 == tokens.len() {
                return Err(DozenalError::InvalidWordNumber(
                    "misplaced 'and' in number phrase".to_owned(),
                ));
            }
            state = BlockState::Empty;
            continue;
        }
        if matches!(tok, "a" | "an") && idx + 1 < tokens.len() {
            let next = tokens[idx + 1].as_str();
            if state == BlockState::Empty
                && (small_multiplier_word(next).is_some() || large_scale_word(next).is_some())
            {
                current.add_u32_assign(1);
                state = BlockState::UnitOrTeen;
                has_block_value = true;
                saw_value = true;
                continue;
            }
        }

        if saw_ordinal {
            return Err(DozenalError::InvalidWordNumber(
                "unexpected tokens after ordinal suffix".to_owned(),
            ));
        }

        if let Some((val, is_ord)) = cardinal_or_ordinal_small(tok) {
            state = validate_small_transition(state, val)?;
            current.add_u32_assign(val);
            has_block_value = true;
            saw_value = true;
            saw_ordinal = is_ord;
            continue;
        }
        if let Some((mult, is_ord)) = small_multiplier_word(tok) {
            if !has_block_value {
                current = BigUint::one();
            }
            current.mul_u32_assign(mult);
            state = BlockState::Scale;
            has_block_value = true;
            saw_value = true;
            saw_ordinal = is_ord;
            continue;
        }
        if let Some((exp10, is_ord)) = large_scale_word(tok) {
            if !has_block_value {
                current = BigUint::one();
            }
            let factor = BigUint::from_u64(10).pow_u32(exp10)?;
            total = total.add(&current.checked_mul(&factor)?);
            current = BigUint::zero();
            state = BlockState::Scale;
            has_block_value = false;
            saw_value = true;
            saw_ordinal = is_ord;
            continue;
        }
        return Err(DozenalError::InvalidWordNumber(format!(
            "unrecognized number word '{tok}'"
        )));
    }

    if !saw_value {
        return Err(DozenalError::InvalidWordNumber(
            "no number words recognized".to_owned(),
        ));
    }
    let final_val = total.add(&current);
    let form = if saw_ordinal {
        NumberForm::Ordinal
    } else {
        NumberForm::Cardinal
    };
    Ok((final_val, form))
}

fn validate_small_transition(state: BlockState, val: u32) -> Result<BlockState, DozenalError> {
    let is_tens = val >= 20 && val.is_multiple_of(10);
    let is_single_unit = (1..=9).contains(&val);
    match state {
        BlockState::Empty | BlockState::Scale => Ok(if is_tens {
            BlockState::Tens
        } else {
            BlockState::UnitOrTeen
        }),
        BlockState::Tens if is_single_unit => Ok(BlockState::UnitOrTeen),
        BlockState::Tens | BlockState::UnitOrTeen => Err(DozenalError::InvalidWordNumber(
            "unexpected consecutive number words".to_owned(),
        )),
    }
}

/// Returns `true` if `word` (lowercase) is a valid English number-phrase word token.
pub(crate) fn is_number_word_token(word: &str) -> bool {
    cardinal_or_ordinal_small(word).is_some()
        || small_multiplier_word(word).is_some()
        || large_scale_word(word).is_some()
        || fraction_denom_word(word).is_some()
}

fn single_digit_word(word: &str) -> Option<u8> {
    match word {
        "zero" | "oh" => Some(0),
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        _ => None,
    }
}

fn cardinal_or_ordinal_small(word: &str) -> Option<(u32, bool)> {
    match word {
        "zero" => Some((0, false)),
        "zeroth" => Some((0, true)),
        "one" => Some((1, false)),
        "first" => Some((1, true)),
        "two" => Some((2, false)),
        "second" => Some((2, true)),
        "three" => Some((3, false)),
        "third" => Some((3, true)),
        "four" => Some((4, false)),
        "fourth" => Some((4, true)),
        "five" => Some((5, false)),
        "fifth" => Some((5, true)),
        "six" => Some((6, false)),
        "sixth" => Some((6, true)),
        "seven" => Some((7, false)),
        "seventh" => Some((7, true)),
        "eight" => Some((8, false)),
        "eighth" => Some((8, true)),
        "nine" => Some((9, false)),
        "ninth" => Some((9, true)),
        "ten" => Some((10, false)),
        "tenth" => Some((10, true)),
        "eleven" => Some((11, false)),
        "eleventh" => Some((11, true)),
        "twelve" => Some((12, false)),
        "twelfth" => Some((12, true)),
        "thirteen" => Some((13, false)),
        "thirteenth" => Some((13, true)),
        "fourteen" => Some((14, false)),
        "fourteenth" => Some((14, true)),
        "fifteen" => Some((15, false)),
        "fifteenth" => Some((15, true)),
        "sixteen" => Some((16, false)),
        "sixteenth" => Some((16, true)),
        "seventeen" => Some((17, false)),
        "seventeenth" => Some((17, true)),
        "eighteen" => Some((18, false)),
        "eighteenth" => Some((18, true)),
        "nineteen" => Some((19, false)),
        "nineteenth" => Some((19, true)),
        "twenty" => Some((20, false)),
        "twentieth" => Some((20, true)),
        "thirty" => Some((30, false)),
        "thirtieth" => Some((30, true)),
        "forty" => Some((40, false)),
        "fortieth" => Some((40, true)),
        "fifty" => Some((50, false)),
        "fiftieth" => Some((50, true)),
        "sixty" => Some((60, false)),
        "sixtieth" => Some((60, true)),
        "seventy" => Some((70, false)),
        "seventieth" => Some((70, true)),
        "eighty" => Some((80, false)),
        "eightieth" => Some((80, true)),
        "ninety" => Some((90, false)),
        "ninetieth" => Some((90, true)),
        _ => None,
    }
}

fn small_multiplier_word(word: &str) -> Option<(u32, bool)> {
    match word {
        "dozen" => Some((12, false)),
        "dozenth" => Some((12, true)),
        "score" => Some((20, false)),
        "hundred" => Some((100, false)),
        "hundredth" => Some((100, true)),
        "gross" => Some((144, false)),
        _ => None,
    }
}

fn large_scale_word(word: &str) -> Option<(u32, bool)> {
    match word {
        "thousand" => Some((3, false)),
        "thousandth" => Some((3, true)),
        "million" => Some((6, false)),
        "millionth" => Some((6, true)),
        "billion" => Some((9, false)),
        "billionth" => Some((9, true)),
        "trillion" => Some((12, false)),
        "trillionth" => Some((12, true)),
        _ => None,
    }
}

fn fraction_denom_word(word: &str) -> Option<(u64, bool)> {
    match word {
        "half" => Some((2, false)),
        "halves" => Some((2, true)),
        "third" => Some((3, false)),
        "thirds" => Some((3, true)),
        "quarter" | "fourth" => Some((4, false)),
        "quarters" | "fourths" => Some((4, true)),
        "fifth" => Some((5, false)),
        "fifths" => Some((5, true)),
        "sixth" => Some((6, false)),
        "sixths" => Some((6, true)),
        "seventh" => Some((7, false)),
        "sevenths" => Some((7, true)),
        "eighth" => Some((8, false)),
        "eighths" => Some((8, true)),
        "ninth" => Some((9, false)),
        "ninths" => Some((9, true)),
        "tenth" => Some((10, false)),
        "tenths" => Some((10, true)),
        "twelfth" => Some((12, false)),
        "twelfths" => Some((12, true)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_colloquial_number_words_and_preserves_case() {
        assert_eq!(
            translate_number_words("thirty-five", LexicalStyle::Colloquial, 8).unwrap(),
            "twenty-elv"
        );
        assert_eq!(
            translate_number_words("Forty-Seven", LexicalStyle::Colloquial, 8).unwrap(),
            "Thirty-Elv"
        );
        assert_eq!(
            translate_number_words("FORTY-SEVEN", LexicalStyle::Colloquial, 8).unwrap(),
            "THIRTY-ELV"
        );
        assert_eq!(
            translate_number_words("thirty-fifth", LexicalStyle::Colloquial, 8).unwrap(),
            "twenty-elvth"
        );
        assert_eq!(
            translate_number_words("one hundred and forty-four", LexicalStyle::Colloquial, 8)
                .unwrap(),
            "one gross"
        );
    }

    #[test]
    fn supports_pendlebury_dsa_and_sdn_styles() {
        assert_eq!(
            translate_number_words("thirty-five", LexicalStyle::Pendlebury, 8).unwrap(),
            "twozen-elv"
        );
        assert_eq!(
            translate_number_words("forty-seven", LexicalStyle::Pendlebury, 8).unwrap(),
            "threezen-elv"
        );
        assert_eq!(
            translate_number_words("thirty-five", LexicalStyle::Dsa, 8).unwrap(),
            "two-do el"
        );
        assert_eq!(
            translate_number_words("thirty-five", LexicalStyle::Sdn, 8).unwrap(),
            "bi-unqua lev"
        );
    }

    #[test]
    fn parses_spoken_fractions_decimals_and_idioms() {
        assert_eq!(
            translate_number_words("two point five", LexicalStyle::Colloquial, 8).unwrap(),
            "two dit six"
        );
        assert_eq!(
            translate_number_words("one and three quarters", LexicalStyle::Colloquial, 8).unwrap(),
            "one dit nine"
        );
        assert_eq!(
            translate_number_words("four score and seven", LexicalStyle::Colloquial, 8).unwrap(),
            "seventy-three"
        );
    }
}
