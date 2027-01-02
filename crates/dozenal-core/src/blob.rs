//! Context-aware whole string-blob translator from base 10 into duodecimal.
//!
//! Scans arbitrary text blobs and converts embedded base-10 numerals (`35` -> `2Ɛ`),
//! ordinals (`35th` -> `2Ɛth`), fractions (`3/4` -> `0;9`), decimals (`19.95` -> `17;Ɛ4972497`),
//! percentages, and written English number words (`thirty-five` -> `twenty-elv`,
//! `forty-seven` -> `thirty-elv`) while protecting URLs, code spans, hex colors, semantic
//! versions, `IPv4` addresses, and identifiers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::bigint::Rational;
use crate::convert::{
    format_dozenal_exact, format_dozenal_rounded, parse_decimal, terminates_in_base12,
};
use crate::dialect::FormatOptions;
use crate::lexical::{
    CasePattern, LexicalStyle, NumberForm, format_dozenal_words, is_number_word_token,
    parse_word_tokens,
};

/// How converted spans should be rendered in a string blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum FormMode {
    /// Digits remain digits (`35` -> `2Ɛ`) and written words remain words (`thirty-five` -> `twenty-elv`).
    #[default]
    PreserveForm,
    /// Convert both digits and written number words into base-12 digits.
    ToDigits,
    /// Convert both digits and written number words into spoken/written dozenal words.
    ToWords,
}

/// How percentages (`50%`) are handled during blob conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum PercentageMode {
    /// Convert only the numeral (`50%` -> `42%`).
    #[default]
    NumeralOnly,
    /// Convert into dozenal parts per gross (`perbiqua`, out of `100₁₂ = 144`): `50%` -> `60 perbiqua`.
    Perbiqua,
}

/// Configuration for [`translate_blob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlobOptions {
    /// Digit dialect, Humphrey point, precision, and rounding options.
    #[serde(default)]
    pub format: FormatOptions,
    /// Nomenclature profile for written number words.
    #[serde(default)]
    pub lexical_style: LexicalStyle,
    /// Whether digits stay digits and words stay words, or unify to one form.
    #[serde(default)]
    pub form_mode: FormMode,
    /// How percentages are converted.
    #[serde(default)]
    pub percentage_mode: PercentageMode,
    /// Emit exact `(cycle)` notation instead of rounded digits for repeating fractions.
    #[serde(default)]
    pub exact_repetend: bool,
    /// Protect URLs, inline/fenced code, hex colors, semver strings, and `IPv4` addresses.
    #[serde(default = "default_true")]
    pub protect_technical_spans: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for BlobOptions {
    fn default() -> Self {
        Self {
            format: FormatOptions::default(),
            lexical_style: LexicalStyle::default(),
            form_mode: FormMode::default(),
            percentage_mode: PercentageMode::default(),
            exact_repetend: false,
            protect_technical_spans: true,
        }
    }
}

/// Category of a span detected while translating a string blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum SpanKind {
    /// Base-10 integer or decimal digits.
    DigitNumber,
    /// Base-10 digit ordinal (`35th`, `21st`).
    DigitOrdinal,
    /// Base-10 vulgar fraction (`3/4`).
    DigitFraction,
    /// Base-10 percentage (`50%`).
    DigitPercentage,
    /// Written English cardinal phrase (`thirty-five`).
    WordCardinal,
    /// Written English ordinal phrase (`thirty-fifth`).
    WordOrdinal,
    /// Protected technical span left untouched (URL, code, semver, hex color, `IPv4`).
    Protected,
}

/// Audit record for one matched span inside a translated string blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TranslatedSpan {
    /// Inclusive UTF-8 byte start in the original input.
    pub start: usize,
    /// Exclusive UTF-8 byte end in the original input.
    pub end: usize,
    /// Original substring from the input blob.
    pub original: String,
    /// Replacement substring emitted in the translated blob.
    pub converted: String,
    /// Parsed exact decimal representation (empty for protected spans).
    pub decimal_value: String,
    /// Span classification.
    pub kind: SpanKind,
    /// `true` when the conversion was exact (no rounding loss).
    pub exact: bool,
    /// `true` when the span was intentionally skipped as protected.
    pub skipped: bool,
}

/// Output of [`translate_blob`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlobTranslation {
    /// Fully rewritten text blob.
    pub translated: String,
    /// Ordered audit trail of converted and protected spans.
    pub spans: Vec<TranslatedSpan>,
}

/// Translates all eligible base-10 numbers and written English number words inside `text`
/// into duodecimal according to `options`.
pub fn translate_blob(text: &str, options: &BlobOptions) -> BlobTranslation {
    let protected = if options.protect_technical_spans {
        find_protected_ranges(text)
    } else {
        Vec::new()
    };

    let mut out = String::with_capacity(text.len());
    let mut spans = Vec::new();
    let mut cursor = 0_usize;
    let mut prot_idx = 0_usize;
    let bytes = text.as_bytes();

    while cursor < text.len() {
        while prot_idx < protected.len() && protected[prot_idx].1 <= cursor {
            prot_idx += 1;
        }
        if let Some(&(start, end)) = protected.get(prot_idx)
            && start == cursor
        {
            let original = &text[cursor..end];
            out.push_str(original);
            spans.push(TranslatedSpan {
                start: cursor,
                end,
                original: original.to_owned(),
                converted: original.to_owned(),
                decimal_value: String::new(),
                kind: SpanKind::Protected,
                exact: true,
                skipped: true,
            });
            cursor = end;
            prot_idx += 1;
            continue;
        }

        let boundary = protected
            .get(prot_idx)
            .map_or(text.len(), |&(start, _)| start);
        let ch = text[cursor..].chars().next().unwrap_or('\0');

        if ch.is_ascii_digit()
            && is_number_start(bytes, cursor)
            && let Some(span) = try_consume_digit_span(text, cursor, boundary, options)
        {
            out.push_str(&span.converted);
            cursor = span.end;
            spans.push(span);
            continue;
        }

        if ch.is_ascii_alphabetic()
            && is_word_start(bytes, cursor)
            && let Some(span) = try_consume_word_span(text, cursor, boundary, options)
        {
            out.push_str(&span.converted);
            cursor = span.end;
            spans.push(span);
            continue;
        }

        out.push(ch);
        cursor += ch.len_utf8();
    }

    BlobTranslation {
        translated: out,
        spans,
    }
}

const fn is_number_start(bytes: &[u8], pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let prev = bytes[pos - 1];
    !prev.is_ascii_alphanumeric() && prev != b'_'
}

const fn is_word_start(bytes: &[u8], pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let prev = bytes[pos - 1];
    !prev.is_ascii_alphabetic() && prev != b'_' && prev != b'\''
}

fn find_protected_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let bytes = text.as_bytes();
    let mut pos = 0_usize;

    while pos < bytes.len() {
        if let Some(end) = match_code_span(text, pos)
            .or_else(|| match_url(text, pos))
            .or_else(|| match_email(text, pos))
            .or_else(|| match_hex_color(text, pos))
            .or_else(|| match_semver_or_ipv4(text, pos))
        {
            ranges.push((pos, end));
            pos = end;
            continue;
        }
        let ch = text[pos..].chars().next().unwrap_or('\0');
        pos += ch.len_utf8();
    }
    ranges
}

fn match_code_span(text: &str, pos: usize) -> Option<usize> {
    let rest = &text[pos..];
    if let Some(after_fence) = rest.strip_prefix("```") {
        let end = after_fence
            .find("```")
            .map_or(text.len(), |idx| pos + 3 + idx + 3);
        return Some(end);
    }
    let ticks = rest.bytes().take_while(|&byte| byte == b'`').count();
    if ticks == 0 {
        return None;
    }
    let delimiter = &rest[..ticks];
    let idx = rest[ticks..].find(delimiter)?;
    Some(pos + ticks + idx + ticks)
}

fn match_url(text: &str, pos: usize) -> Option<usize> {
    let rest = &text[pos..];
    if !(rest.starts_with("http://") || rest.starts_with("https://")) {
        return None;
    }
    let len = rest
        .find(|ch: char| ch.is_whitespace() || matches!(ch, ')' | ']' | '>' | '"' | '\''))
        .unwrap_or(rest.len());
    let mut end = pos + len;
    while end > pos && matches!(text.as_bytes()[end - 1], b'.' | b',' | b';' | b':' | b'!') {
        end -= 1;
    }
    Some(end)
}

const fn is_email_start(bytes: &[u8], pos: usize) -> bool {
    if pos >= bytes.len() || !bytes[pos].is_ascii_alphanumeric() {
        return false;
    }
    if pos == 0 {
        return true;
    }
    let prev = bytes[pos - 1];
    prev.is_ascii_whitespace() || matches!(prev, b'(' | b'[' | b'<' | b'"' | b'\'' | b',' | b';')
}

fn match_email(text: &str, pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if !is_email_start(bytes, pos) {
        return None;
    }
    let rest = &text[pos..];
    let len = rest
        .find(|ch: char| ch.is_whitespace() || matches!(ch, ')' | ']' | '>' | ',' | ';'))
        .unwrap_or(rest.len());
    let mut end = pos + len;
    while end > pos && matches!(bytes[end - 1], b'.' | b':' | b'!' | b'?') {
        end -= 1;
    }
    let token = &text[pos..end];
    let (local, domain) = token.split_once('@')?;
    if local.is_empty() || !domain.contains('.') || domain.ends_with('.') {
        return None;
    }
    Some(end)
}

fn match_hex_color(text: &str, pos: usize) -> Option<usize> {
    let rest = &text[pos..];
    let after = rest.strip_prefix('#')?;
    let hex_len = after.bytes().take_while(u8::is_ascii_hexdigit).count();
    if matches!(hex_len, 3 | 6 | 8) {
        let end = pos + 1 + hex_len;
        if end == text.len() || !text.as_bytes()[end].is_ascii_alphanumeric() {
            return Some(end);
        }
    }
    None
}

fn match_semver_or_ipv4(text: &str, pos: usize) -> Option<usize> {
    if !is_number_start(text.as_bytes(), pos) {
        return None;
    }
    let rest = &text[pos..];
    let has_v = rest.starts_with('v') || rest.starts_with('V');
    let body = if has_v { &rest[1..] } else { rest };
    if !body.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let len = body
        .bytes()
        .take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
        .count();
    let candidate = &body[..len];
    let parts: Vec<&str> = candidate.split('.').collect();
    let all_digits = parts.iter().all(|part| !part.is_empty());
    if !all_digits || !(parts.len() == 3 || parts.len() == 4) {
        return None;
    }
    let mut end = pos + usize::from(has_v) + len;
    let tail = &text[end..];
    if parts.len() == 3 && (tail.starts_with('-') || tail.starts_with('+')) {
        let extra = tail
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'+' | b'.'))
            .count();
        end += extra;
    } else if parts.len() == 4 && (tail.starts_with(':') || tail.starts_with('/')) {
        let extra = tail[1..].bytes().take_while(u8::is_ascii_digit).count();
        if extra > 0 {
            end += 1 + extra;
        }
    }
    Some(end)
}

fn try_consume_digit_span(
    text: &str,
    start: usize,
    boundary: usize,
    options: &BlobOptions,
) -> Option<TranslatedSpan> {
    let slice = &text[start..boundary];
    let mut end = scan_numeric_core(slice);
    if end == 0 {
        return None;
    }

    // Check vulgar fraction `a/b` when both sides are integers without decimals,
    // excluding date-like triples `MM/DD/YYYY`.
    let core = &slice[..end];
    if !core.contains('.')
        && slice[end..].starts_with('/')
        && let Some(den_len) = scan_digits_only(&slice[end + 1..])
    {
        let frac_end = end + 1 + den_len;
        if slice[frac_end..].starts_with('/') {
            let year_len = scan_digits_only(&slice[frac_end + 1..]).unwrap_or(0);
            if year_len > 0 {
                let date_end = start + frac_end + 1 + year_len;
                let original = &text[start..date_end];
                return Some(TranslatedSpan {
                    start,
                    end: date_end,
                    original: original.to_owned(),
                    converted: original.to_owned(),
                    decimal_value: String::new(),
                    kind: SpanKind::Protected,
                    exact: true,
                    skipped: true,
                });
            }
        }
        if ends_cleanly(slice, frac_end) {
            return build_digit_span(
                text,
                start,
                start + frac_end,
                SpanKind::DigitFraction,
                options,
            );
        }
    }

    // Check percentage `50%`.
    if slice[end..].starts_with('%') {
        return build_percentage_span(text, start, start + end, options);
    }

    // Check ordinal suffix `st`, `nd`, `rd`, `th`.
    if !core.contains('.')
        && let Some(ord_len) = match_ordinal_suffix(&slice[end..])
    {
        end += ord_len;
        return build_digit_ordinal_span(text, start, start + end, options);
    }

    if !ends_cleanly(slice, end) {
        return None;
    }
    build_digit_span(text, start, start + end, SpanKind::DigitNumber, options)
}

const fn scan_numeric_core(slice: &str) -> usize {
    let bytes = slice.as_bytes();
    let mut idx = 0_usize;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    // Optional comma-grouped thousands: `1,000`
    while idx + 3 < bytes.len()
        && bytes[idx] == b','
        && bytes[idx + 1].is_ascii_digit()
        && bytes[idx + 2].is_ascii_digit()
        && bytes[idx + 3].is_ascii_digit()
    {
        idx += 4;
    }
    // Optional decimal part `.95`
    if idx + 1 < bytes.len() && bytes[idx] == b'.' && bytes[idx + 1].is_ascii_digit() {
        idx += 1;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
    }
    idx
}

fn scan_digits_only(slice: &str) -> Option<usize> {
    let len = slice.bytes().take_while(u8::is_ascii_digit).count();
    (len > 0).then_some(len)
}

const fn match_ordinal_suffix(tail: &str) -> Option<usize> {
    let bytes = tail.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || !bytes[1].is_ascii_alphabetic() {
        return None;
    }
    let pair = [bytes[0].to_ascii_lowercase(), bytes[1].to_ascii_lowercase()];
    if matches!(&pair, b"st" | b"nd" | b"rd" | b"th") && ends_cleanly(tail, 2) {
        Some(2)
    } else {
        None
    }
}

const fn ends_cleanly(slice: &str, end: usize) -> bool {
    if end >= slice.len() {
        return true;
    }
    let next = slice.as_bytes()[end];
    !next.is_ascii_alphanumeric() && next != b'_'
}

fn build_digit_span(
    text: &str,
    start: usize,
    end: usize,
    kind: SpanKind,
    options: &BlobOptions,
) -> Option<TranslatedSpan> {
    let original = &text[start..end];
    let rational = parse_decimal(original).ok()?;
    let converted = render_rational_for_blob(&rational, NumberForm::Cardinal, false, options);
    let exact =
        terminates_in_base12(&rational) || (options.exact_repetend && !converted.ends_with("..."));
    Some(TranslatedSpan {
        start,
        end,
        original: original.to_owned(),
        converted,
        decimal_value: original.to_owned(),
        kind,
        exact,
        skipped: false,
    })
}

fn build_digit_ordinal_span(
    text: &str,
    start: usize,
    end: usize,
    options: &BlobOptions,
) -> Option<TranslatedSpan> {
    let original = &text[start..end];
    let num_part = &original[..original.len() - 2];
    let rational = parse_decimal(num_part).ok()?;
    let converted = match options.form_mode {
        FormMode::ToWords => format_dozenal_words(
            &rational,
            options.lexical_style,
            NumberForm::Ordinal,
            options.format.precision,
        ),
        FormMode::PreserveForm | FormMode::ToDigits => {
            let digits = format_dozenal_exact(&rational, &options.format);
            let suffix = dozenal_ordinal_suffix(&digits);
            format!("{digits}{suffix}")
        },
    };
    Some(TranslatedSpan {
        start,
        end,
        original: original.to_owned(),
        converted,
        decimal_value: num_part.to_owned(),
        kind: SpanKind::DigitOrdinal,
        exact: true,
        skipped: false,
    })
}

fn dozenal_ordinal_suffix(dozenal_digits: &str) -> &'static str {
    let chars: Vec<char> = dozenal_digits.chars().collect();
    let last = chars.last().copied().unwrap_or('0');
    let prev = chars
        .len()
        .checked_sub(2)
        .and_then(|idx| chars.get(idx))
        .copied();
    if prev == Some('1') {
        return "th";
    }
    match last {
        '1' => "st",
        '2' => "nd",
        '3' => "rd",
        _ => "th",
    }
}

fn build_percentage_span(
    text: &str,
    start: usize,
    num_end: usize,
    options: &BlobOptions,
) -> Option<TranslatedSpan> {
    let num_str = &text[start..num_end];
    let end = num_end + 1;
    let original = &text[start..end];
    let base_val = parse_decimal(num_str).ok()?;
    let (converted, exact) = match options.percentage_mode {
        PercentageMode::NumeralOnly => {
            let digits = if options.exact_repetend {
                format_dozenal_exact(&base_val, &options.format)
            } else {
                format_dozenal_rounded(&base_val, &options.format)
            };
            let exact = terminates_in_base12(&base_val)
                || (options.exact_repetend && !digits.ends_with("..."));
            (format!("{digits}%"), exact)
        },
        PercentageMode::Perbiqua => {
            // `p%` = `p / 100`, in perbiqua (parts per 144) = `p * 144 / 100`.
            let scaled = base_val.mul(&Rational::from_ratio(144, 100).ok()?).ok()?;
            let digits = if options.exact_repetend {
                format_dozenal_exact(&scaled, &options.format)
            } else {
                format_dozenal_rounded(&scaled, &options.format)
            };
            let exact = terminates_in_base12(&scaled)
                || (options.exact_repetend && !digits.ends_with("..."));
            (format!("{digits} perbiqua"), exact)
        },
    };
    Some(TranslatedSpan {
        start,
        end,
        original: original.to_owned(),
        converted,
        decimal_value: original.to_owned(),
        kind: SpanKind::DigitPercentage,
        exact,
        skipped: false,
    })
}

fn try_consume_word_span(
    text: &str,
    start: usize,
    boundary: usize,
    options: &BlobOptions,
) -> Option<TranslatedSpan> {
    let words = collect_word_candidates(&text[start..boundary]);
    if words.is_empty() {
        return None;
    }

    // Try the longest valid number phrase first, shrinking back on non-numeric trailing words.
    for count in (1..=words.len()).rev() {
        let candidate = &words[..count];
        if should_skip_ambiguous_word(text, start, candidate) {
            continue;
        }
        let tokens: Vec<String> = candidate.iter().map(|tok| tok.lower.clone()).collect();
        let Ok(parsed) = parse_word_tokens(&tokens) else {
            continue;
        };
        let end = start + candidate[count - 1].end;
        let original = &text[start..end];
        let case = CasePattern::detect(original);
        let raw_converted = render_rational_for_blob(&parsed.value, parsed.form, true, options);
        let converted = if options.form_mode == FormMode::ToDigits {
            raw_converted
        } else {
            case.apply(&raw_converted)
        };
        let kind = match parsed.form {
            NumberForm::Cardinal => SpanKind::WordCardinal,
            NumberForm::Ordinal => SpanKind::WordOrdinal,
        };
        let sign = if parsed.value.is_negative() { "-" } else { "" };
        let decimal_value = if parsed.value.is_integer() {
            format!("{sign}{}", parsed.value.numer().to_decimal_string())
        } else {
            format!(
                "{sign}{}/{}",
                parsed.value.numer().to_decimal_string(),
                parsed.value.denom().to_decimal_string()
            )
        };
        let exact = terminates_in_base12(&parsed.value)
            || (options.exact_repetend && !converted.ends_with("..."));
        return Some(TranslatedSpan {
            start,
            end,
            original: original.to_owned(),
            converted,
            decimal_value,
            kind,
            exact,
            skipped: false,
        });
    }
    None
}

struct WordToken {
    end: usize,
    lower: String,
}

fn collect_word_candidates(slice: &str) -> Vec<WordToken> {
    let mut out = Vec::new();
    let mut pos = 0_usize;
    let bytes = slice.as_bytes();

    while pos < bytes.len() && out.len() < 16 {
        let word_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_alphabetic() {
            pos += 1;
        }
        if pos == word_start {
            break;
        }
        let lower = slice[word_start..pos].to_ascii_lowercase();
        let is_leading_sign = out.is_empty() && matches!(lower.as_str(), "minus" | "negative");
        let is_leading_article = out.is_empty() && matches!(lower.as_str(), "a" | "an");
        let is_mid_connector =
            !out.is_empty() && matches!(lower.as_str(), "and" | "point" | "a" | "an");
        if !(is_number_word_token(&lower)
            || is_leading_sign
            || is_leading_article
            || is_mid_connector)
        {
            break;
        }
        out.push(WordToken { end: pos, lower });

        // Consume single space or hyphen separator between adjacent number words.
        if pos < bytes.len() && matches!(bytes[pos], b' ' | b'-') {
            pos += 1;
        } else {
            break;
        }
    }
    out
}

fn should_skip_ambiguous_word(text: &str, start: usize, candidate: &[WordToken]) -> bool {
    if candidate.len() == 2
        && matches!(candidate[0].lower.as_str(), "a" | "an")
        && candidate[1].lower == "second"
    {
        return true;
    }
    if candidate.len() != 1 {
        return false;
    }
    let word = candidate[0].lower.as_str();
    // Skip standalone "second" when preceded by "a", "one", "per", or "every" (time unit).
    if word == "second" {
        let prefix = text[..start].trim_end();
        let prev = prefix
            .rsplit(|ch: char| !ch.is_ascii_alphabetic())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(prev.as_str(), "a" | "one" | "per" | "every" | "half") {
            return true;
        }
    }
    // Skip standalone "one" (identical in base-10/12 and frequently pronominal),
    // and standalone "score"/"gross" which are common non-numeric English nouns/adjectives.
    matches!(word, "one" | "score" | "gross")
}

fn render_rational_for_blob(
    rational: &Rational,
    form: NumberForm,
    was_word: bool,
    options: &BlobOptions,
) -> String {
    let as_words = match options.form_mode {
        FormMode::PreserveForm => was_word,
        FormMode::ToDigits => false,
        FormMode::ToWords => true,
    };
    if as_words {
        return format_dozenal_words(
            rational,
            options.lexical_style,
            form,
            options.format.precision,
        );
    }
    let digits = if options.exact_repetend {
        format_dozenal_exact(rational, &options.format)
    } else {
        format_dozenal_rounded(rational, &options.format)
    };
    if form == NumberForm::Ordinal {
        format!("{digits}{}", dozenal_ordinal_suffix(&digits))
    } else {
        digits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_mixed_string_blob_digits_and_words() {
        let opts = BlobOptions::default();
        let res = translate_blob(
            "She bought 35 apples and forty-seven pears, plus Thirty-Five plums.",
            &opts,
        );
        assert_eq!(
            res.translated,
            "She bought 2Ɛ apples and thirty-elv pears, plus Twenty-Elv plums."
        );
        assert_eq!(res.spans.len(), 3);
    }

    #[test]
    fn preserves_protected_technical_spans() {
        let opts = BlobOptions::default();
        let input = "Check https://example.com/v2/35 and `const x = 35;` and #ff3500 and v1.35.0 for 47 items.";
        let res = translate_blob(input, &opts);
        assert_eq!(
            res.translated,
            "Check https://example.com/v2/35 and `const x = 35;` and #ff3500 and v1.35.0 for 3Ɛ items."
        );
    }

    #[test]
    fn handles_ordinals_fractions_percentages_and_compounds() {
        let mut opts = BlobOptions::default();
        let res = translate_blob(
            "Her 35th and forty-seventh wins took 3/4 of a 35-foot board at 50%.",
            &opts,
        );
        assert_eq!(
            res.translated,
            "Her 2Ɛth and thirty-elvth wins took 0;9 of a 2Ɛ-foot board at 42%."
        );

        opts.percentage_mode = PercentageMode::Perbiqua;
        let perb = translate_blob("50% discount", &opts);
        assert_eq!(perb.translated, "60 perbiqua discount");
    }

    #[test]
    fn avoids_wait_a_second_false_positive_and_supports_to_digits_mode() {
        let opts = BlobOptions::default();
        let res = translate_blob("Wait a second for thirty-five guests.", &opts);
        assert_eq!(res.translated, "Wait a second for twenty-elv guests.");

        let digits_opts = BlobOptions {
            form_mode: FormMode::ToDigits,
            ..BlobOptions::default()
        };
        let as_digits = translate_blob("thirty-five and forty-seven", &digits_opts);
        assert_eq!(as_digits.translated, "2Ɛ and 3Ɛ");
    }
}
