//! Dozenal metrology (TGM ↔ SI ↔ Imperial), carpentry feet/inches, typography picas,
//! and mod-12 music theory pitch-class set utilities.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::bigint::Rational;
use crate::convert::{format_dozenal_exact, format_dozenal_rounded, parse_decimal, parse_dozenal};
use crate::dialect::{Dialect, FormatOptions};
use crate::error::DozenalError;

/// Gravity baseline used to define the TGM Grafut (`Gf = g * Tim^2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum TgmGravity {
    /// Tom Pendlebury's original `g = 9.81 m/s^2` (`1 Gf ≈ 0.295681 m`).
    #[default]
    Pendlebury,
    /// ISO 80000 standard gravity `g0 = 9.80665 m/s^2` (`1 Gf ≈ 0.295580 m`).
    IsoStandard,
}

impl TgmGravity {
    /// Gravity acceleration in meters per second squared.
    pub const fn m_per_s2(self) -> f64 {
        match self {
            Self::Pendlebury => 9.81,
            Self::IsoStandard => 9.80665,
        }
    }

    /// Length of one TGM Grafut in meters.
    pub fn grafut_meters(self) -> f64 {
        let tim = 25.0_f64 / 144.0_f64;
        self.m_per_s2() * tim * tim
    }
}

/// Physical dimension shared by compatible units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Dimension {
    /// Time (`s`, `min`, `hr`, `tim`).
    Time,
    /// Length (`m`, `cm`, `mm`, `in`, `ft`, `yd`, `pt`, `pica`, `grafut`).
    Length,
    /// Volume (`l`, `ml`, `gal`, `volm`).
    Volume,
    /// Mass (`kg`, `g`, `lb`, `oz`, `maz`, `emomaz`).
    Mass,
    /// Energy (`j`, `kj`, `werg`).
    Energy,
}

/// Result of converting a measurement across SI, Imperial, Typography, and TGM units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnitConversionResult {
    /// Physical dimension of the conversion.
    pub dimension: Dimension,
    /// Canonical source unit identifier.
    pub from_unit: String,
    /// Canonical target unit identifier.
    pub to_unit: String,
    /// Converted magnitude in decimal (`f64`).
    pub decimal_value: f64,
    /// Converted magnitude rendered in base 12 using the requested dialect.
    pub dozenal_value: String,
    /// TGM gravity profile applied (relevant when TGM units are involved).
    pub tgm_gravity: TgmGravity,
}

/// Converts `value` (decimal `f64`) from `from_unit` to `to_unit`, formatting the output in
/// both decimal and base 12.
pub fn convert_unit(
    value: f64,
    from_unit: &str,
    to_unit: &str,
    gravity: TgmGravity,
    options: &FormatOptions,
) -> Result<UnitConversionResult, DozenalError> {
    if !value.is_finite() {
        return Err(DozenalError::UnitError(
            "measurement value must be finite".to_owned(),
        ));
    }
    let (from_dim, from_canon, from_to_si) = resolve_unit(from_unit, gravity)?;
    let (to_dim, to_canon, to_to_si) = resolve_unit(to_unit, gravity)?;
    if from_dim != to_dim {
        return Err(DozenalError::UnitError(format!(
            "cannot convert {from_canon} ({from_dim:?}) to {to_canon} ({to_dim:?})"
        )));
    }

    let si_val = value * from_to_si;
    let target_val = si_val / to_to_si;
    if !target_val.is_finite() {
        return Err(DozenalError::UnitError(
            "converted measurement overflows finite f64 range".to_owned(),
        ));
    }
    let abs_val = target_val.abs();
    let decimal_str = if abs_val != 0.0 && !(1e-6..1e15).contains(&abs_val) {
        format!("{target_val:.12e}")
    } else {
        format!("{target_val:.12}")
    };
    let rational = parse_decimal(&decimal_str)?;
    let dozenal_value = format_dozenal_rounded(&rational, options);

    Ok(UnitConversionResult {
        dimension: from_dim,
        from_unit: from_canon.to_owned(),
        to_unit: to_canon.to_owned(),
        decimal_value: target_val,
        dozenal_value,
        tgm_gravity: gravity,
    })
}

fn resolve_unit(
    raw: &str,
    gravity: TgmGravity,
) -> Result<(Dimension, &'static str, f64), DozenalError> {
    let key = raw.trim().to_ascii_lowercase();
    let gf = gravity.grafut_meters();
    let tim = 25.0_f64 / 144.0_f64;
    let volm_l = gf * gf * gf * 1000.0;
    let maz_kg = volm_l;
    let werg_j = maz_kg * (gf / tim) * (gf / tim);

    let resolved = match key.as_str() {
        "s" | "sec" | "second" | "seconds" => (Dimension::Time, "s", 1.0),
        "min" | "minute" | "minutes" => (Dimension::Time, "min", 60.0),
        "h" | "hr" | "hour" | "hours" => (Dimension::Time, "hr", 3600.0),
        "tm" | "tim" | "tims" => (Dimension::Time, "tim", tim),

        "m" | "meter" | "meters" | "metre" | "metres" => (Dimension::Length, "m", 1.0),
        "cm" | "centimeter" | "centimeters" => (Dimension::Length, "cm", 0.01),
        "mm" | "millimeter" | "millimeters" => (Dimension::Length, "mm", 0.001),
        "in" | "inch" | "inches" => (Dimension::Length, "in", 0.0254),
        "ft" | "foot" | "feet" => (Dimension::Length, "ft", 0.3048),
        "yd" | "yard" | "yards" => (Dimension::Length, "yd", 0.9144),
        "pt" | "point" | "points" => (Dimension::Length, "pt", 0.0254 / 72.0),
        "pc" | "pica" | "picas" => (Dimension::Length, "pica", 0.0254 / 6.0),
        "gf" | "grafut" | "grafuts" => (Dimension::Length, "grafut", gf),

        "l" | "liter" | "liters" | "litre" | "litres" => (Dimension::Volume, "L", 1.0),
        "ml" | "milliliter" | "milliliters" => (Dimension::Volume, "mL", 0.001),
        "gal" | "gallon" | "gallons" => (Dimension::Volume, "gal", 3.785_411_784),
        "vm" | "volm" | "volms" => (Dimension::Volume, "volm", volm_l),

        "kg" | "kilogram" | "kilograms" => (Dimension::Mass, "kg", 1.0),
        "g" | "gram" | "grams" => (Dimension::Mass, "g", 0.001),
        "lb" | "pound" | "pounds" => (Dimension::Mass, "lb", 0.453_592_37),
        "oz" | "ounce" | "ounces" => (Dimension::Mass, "oz", 0.028_349_523_125),
        "mz" | "maz" => (Dimension::Mass, "maz", maz_kg),
        "emomaz" => (Dimension::Mass, "emomaz", maz_kg / 1728.0),

        "j" | "joule" | "joules" => (Dimension::Energy, "J", 1.0),
        "kj" | "kilojoule" | "kilojoules" => (Dimension::Energy, "kJ", 1000.0),
        "wg" | "werg" | "wergs" => (Dimension::Energy, "werg", werg_j),

        _ => {
            return Err(DozenalError::UnitError(format!(
                "unsupported unit '{raw}'; try s, min, hr, tim, m, cm, mm, in, ft, yd, pt, pica, grafut, L, mL, gal, volm, kg, g, lb, oz, maz, emomaz, J, kJ, werg"
            )));
        },
    };
    Ok(resolved)
}

/// Exact carpentry feet-and-inches conversion result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeetInchesConversion {
    /// Whole feet in base 10.
    pub feet: i64,
    /// Remaining inches in base 10 (exact rational formatted as decimal).
    pub inches_decimal: String,
    /// Exact single-number dozenal feet (e.g., `5' 11"` -> `5;Ɛ`).
    pub dozenal_feet: String,
    /// Exact total inches in base 10.
    pub total_inches_decimal: String,
}

/// Converts mixed-radix feet and inches (e.g., `5` feet and `"10.5"` or `"10 1/2"` inches)
/// into exact single-number dozenal feet (`5;ᘔ6`).
///
/// When `feet` is negative and `inches` is non-negative (such as `-2` feet and `"6"` inches),
/// the inches extend the magnitude away from zero (`-2;6`), matching [`dozenal_feet_to_feet_inches`].
pub fn feet_inches_to_dozenal(
    feet: i64,
    inches: &str,
    options: &FormatOptions,
) -> Result<FeetInchesConversion, DozenalError> {
    let inch_rat = parse_inches_decimal(inches)?;
    let twelve = Rational::from_i128(12);
    let feet_rat = Rational::from_i128(i128::from(feet));
    let inch_feet = inch_rat.div(&twelve)?;
    let total_feet = if feet < 0 && !inch_rat.is_negative() {
        feet_rat.sub(&inch_feet)?
    } else {
        feet_rat.add(&inch_feet)?
    };
    let total_inches = total_feet.mul(&twelve)?;
    let dozenal_feet = format_dozenal_exact(&total_feet, options);

    Ok(FeetInchesConversion {
        feet,
        inches_decimal: inches.trim().to_owned(),
        dozenal_feet,
        total_inches_decimal: format_rational_decimal(&total_inches),
    })
}

fn parse_inches_decimal(raw: &str) -> Result<Rational, DozenalError> {
    let trimmed = raw.trim();
    if let Some((whole_str, frac_str)) = trimmed.split_once(char::is_whitespace) {
        let frac_trimmed = frac_str.trim();
        if frac_trimmed.contains('/') {
            let whole = parse_decimal(whole_str)?;
            let frac = parse_decimal(frac_trimmed)?;
            return if whole.is_negative() && !frac.is_negative() {
                whole.sub(&frac)
            } else {
                whole.add(&frac)
            };
        }
    }
    parse_decimal(trimmed)
}

/// Converts a dozenal feet value (e.g., `"5;Ɛ"` or `"5;ᘔ6"`) back into whole feet and inches.
pub fn dozenal_feet_to_feet_inches(
    dozenal_feet: &str,
    options: &FormatOptions,
) -> Result<FeetInchesConversion, DozenalError> {
    let feet_rat = parse_dozenal(dozenal_feet)?;
    let twelve = Rational::from_i128(12);
    let total_inches = feet_rat.mul(&twelve)?;
    let (whole_feet_u, rem) = feet_rat.numer().div_rem(feet_rat.denom())?;
    let whole_unsigned = whole_feet_u
        .to_u64()
        .ok_or(DozenalError::LimitExceeded("feet magnitude exceeds i64"))?;
    let whole_signed = i64::try_from(whole_unsigned)
        .map_err(|_| DozenalError::LimitExceeded("feet magnitude exceeds i64"))?;
    let feet = if feet_rat.is_negative() {
        -whole_signed
    } else {
        whole_signed
    };
    let inches_neg = feet_rat.is_negative() && feet == 0 && !rem.is_zero();
    let frac_feet = Rational::new(inches_neg, &rem, feet_rat.denom())?;
    let rem_inches = frac_feet.mul(&twelve)?;

    Ok(FeetInchesConversion {
        feet,
        inches_decimal: format_rational_decimal(&rem_inches),
        dozenal_feet: format_dozenal_exact(&feet_rat, options),
        total_inches_decimal: format_rational_decimal(&total_inches),
    })
}

fn format_rational_decimal(value: &Rational) -> String {
    let opts = FormatOptions {
        radix_point: '.',
        ..FormatOptions::default()
    };
    crate::convert::format_dozenal_result(value, &opts).decimal
}

/// Analysis of a mod-12 musical pitch-class set (12-TET).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PitchClassAnalysis {
    /// Deduplicated, sorted pitch classes in `0..=11`.
    pub pitch_classes: Vec<u8>,
    /// Pitch-class set rendered in the requested dialect (e.g., `[0, 4, 7, ᘔ]`).
    pub glyphs: Vec<String>,
    /// Corresponding chromatic note names (`C` = 0 through `B` = 11).
    pub note_names: Vec<String>,
    /// Transposed set `T_n` when `transpose` was requested.
    pub transposed_glyphs: Vec<String>,
    /// Inverted set `I_n` (`(n - pc) mod 12`) when requested.
    pub inverted_glyphs: Vec<String>,
    /// Six-element Forte interval-class vector `[ic1, ic2, ic3, ic4, ic5, ic6]`.
    pub interval_class_vector: [u8; 6],
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#/Db", "D", "D#/Eb", "E", "F", "F#/Gb", "G", "G#/Ab", "A", "A#/Bb", "B",
];

/// Analyzes a musical pitch-class set (accepting integers `0..11`, base-12 digits `ᘔ`/`Ɛ`/`↊`/`↋`/`T`/`X`,
/// or note names `C`, `F#`, `Bb`), computing transposition, inversion, and the Forte interval-class vector.
///
/// Note names `E` (`4`) and `A` (`9`) always parse as musical pitches; pass `"11"`, `"Ɛ"`, `"↋"`,
/// or `"B"` for pitch class 11.
pub fn analyze_pitch_classes(
    tokens: &[String],
    transpose: u8,
    invert_index: u8,
    dialect: Dialect,
) -> Result<PitchClassAnalysis, DozenalError> {
    if tokens.is_empty() {
        return Err(DozenalError::EmptyInput);
    }
    let mut pcs = Vec::with_capacity(tokens.len().min(12));
    for raw in tokens {
        let pc = parse_pitch_class(raw)?;
        if !pcs.contains(&pc) {
            pcs.push(pc);
        }
    }
    pcs.sort_unstable();

    let encode = |pc: u8| -> String { dialect.encode_digit(pc).unwrap_or('?').to_string() };
    let glyphs: Vec<String> = pcs.iter().map(|&pc| encode(pc)).collect();
    let note_names: Vec<String> = pcs
        .iter()
        .map(|&pc| NOTE_NAMES[usize::from(pc)].to_owned())
        .collect();

    let shift = transpose % 12;
    let mut transposed: Vec<u8> = pcs.iter().map(|&pc| (pc + shift) % 12).collect();
    transposed.sort_unstable();
    let transposed_glyphs = transposed.into_iter().map(encode).collect();

    let mut inverted: Vec<u8> = pcs
        .iter()
        .map(|&pc| (12 + (invert_index % 12) - pc) % 12)
        .collect();
    inverted.sort_unstable();
    let inverted_glyphs = inverted.into_iter().map(encode).collect();

    let mut icv = [0_u8; 6];
    for (idx, &first) in pcs.iter().enumerate() {
        for &second in &pcs[idx + 1..] {
            let diff = (second + 12 - first) % 12;
            let ic = diff.min(12 - diff);
            if (1..=6).contains(&ic) {
                icv[usize::from(ic - 1)] += 1;
            }
        }
    }

    Ok(PitchClassAnalysis {
        pitch_classes: pcs,
        glyphs,
        note_names,
        transposed_glyphs,
        inverted_glyphs,
        interval_class_vector: icv,
    })
}

fn parse_pitch_class(raw: &str) -> Result<u8, DozenalError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DozenalError::InvalidPitchClass("empty token".to_owned()));
    }
    if let Ok(num) = trimmed.parse::<u8>()
        && num < 12
    {
        return Ok(num);
    }
    let normalized = trimmed
        .replace('♯', "#")
        .replace('♭', "b")
        .replace('ɛ', "Ɛ")
        .to_ascii_uppercase();
    let note = match normalized.as_str() {
        "C" | "B#" => Some(0),
        "C#" | "DB" => Some(1),
        "D" => Some(2),
        "D#" | "EB" => Some(3),
        "E" | "FB" => Some(4),
        "F" | "E#" => Some(5),
        "F#" | "GB" => Some(6),
        "G" => Some(7),
        "G#" | "AB" => Some(8),
        "A" => Some(9),
        "A#" | "BB" | "T" | "X" | "ᘔ" | "↊" => Some(10),
        "B" | "CB" | "Ɛ" | "↋" => Some(11),
        _ => None,
    };
    note.ok_or_else(|| {
        DozenalError::InvalidPitchClass(format!(
            "unrecognized pitch class '{trimmed}' (use 0-11, ᘔ/Ɛ/T/X, or note names C..B)"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_tgm_and_typography_units() {
        let opts = FormatOptions::default();
        let gf = convert_unit(1.0, "grafut", "m", TgmGravity::Pendlebury, &opts).unwrap();
        assert!((gf.decimal_value - 0.295_681_4).abs() < 1e-4);

        let pts = convert_unit(1.0, "in", "pt", TgmGravity::Pendlebury, &opts).unwrap();
        assert!((pts.decimal_value - 72.0).abs() < 1e-9);
        assert_eq!(pts.dozenal_value, "60");
    }

    #[test]
    fn converts_carpentry_feet_and_inches_exactly() {
        let opts = FormatOptions::default();
        let conv = feet_inches_to_dozenal(5, "11", &opts).unwrap();
        assert_eq!(conv.dozenal_feet, "5;Ɛ");
        let half = feet_inches_to_dozenal(5, "10.5", &opts).unwrap();
        assert_eq!(half.dozenal_feet, "5;ᘔ6");
        let back = dozenal_feet_to_feet_inches("5;ᘔ6", &opts).unwrap();
        assert_eq!(back.feet, 5);
        assert_eq!(back.inches_decimal, "10.5");
    }

    #[test]
    fn analyzes_major_triad_pitch_class_set() {
        let tokens = vec!["C".to_owned(), "E".to_owned(), "G".to_owned()];
        let res = analyze_pitch_classes(&tokens, 5, 0, Dialect::Syllabics).unwrap();
        assert_eq!(res.pitch_classes, vec![0, 4, 7]);
        assert_eq!(res.interval_class_vector, [0, 0, 1, 1, 1, 0]);
        assert_eq!(res.transposed_glyphs, vec!["0", "5", "9"]);
    }
}
