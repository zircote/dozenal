//! Comprehensive test suite covering exact rational edge cases, all lexical styles,
//! English number-word grammars, string-blob translation, calculator precedence,
//! TGM/SI/Imperial metrology, carpentry, and music pitch-class analysis.

use dozenal_core::{
    BigUint, BlobOptions, CasePattern, Dialect, Dimension, FormMode, FormatOptions, LexicalStyle,
    NumberForm, PercentageMode, Rational, RoundingMode, SpanKind, TgmGravity,
    analyze_pitch_classes, convert_unit, decimal_to_dozenal, dozenal_feet_to_feet_inches,
    dozenal_to_decimal, evaluate_dozenal, feet_inches_to_dozenal, format_dozenal_words,
    parse_decimal, parse_dozenal, parse_english_number_words, translate_blob,
    translate_number_words,
};

#[test]
fn biguint_and_rational_edge_cases() {
    let huge_a = BigUint::from_u128(u128::MAX);
    let huge_b = BigUint::from_u128(1_000_000_000_000_000_000);
    assert_eq!(huge_a.to_u128(), Some(u128::MAX));
    assert_eq!(huge_a.to_u64(), None);
    let (quot, rem) = huge_a.div_rem(&huge_b).unwrap();
    assert_eq!(quot.mul(&huge_b).add(&rem), huge_a);
    assert!(huge_b.checked_sub(&huge_a).is_none());
    assert!(BigUint::zero().div_rem(&BigUint::zero()).is_err());
    assert!(BigUint::one().div_rem_u32(0).is_err());
    assert!(BigUint::from_u64(2).pow_u32(5_000).is_err());
    let dec = |ch: char| ch.to_digit(10).and_then(|d| u8::try_from(d).ok());
    assert!(BigUint::from_digits("", 10, dec).is_err());
    assert!(BigUint::from_digits("9", 8, dec).is_err());
    assert!(BigUint::from_digits("?", 10, dec).is_err());

    let mut val = BigUint::from_u64(5);
    val.mul_u32_assign(1);
    assert_eq!(val.to_u64(), Some(5));
    val.mul_u32_assign(0);
    assert!(val.is_zero());
    val.add_u32_assign(7);
    assert_eq!(val.to_u64(), Some(7));

    let neg = Rational::from_ratio(-3, 4).unwrap();
    let pos = Rational::from_ratio(1, 2).unwrap();
    assert_eq!(neg.add(&pos).unwrap(), Rational::from_ratio(-1, 4).unwrap());
    assert_eq!(pos.add(&neg).unwrap(), Rational::from_ratio(-1, 4).unwrap());
    assert_eq!(neg.add(&neg.negate()).unwrap(), Rational::zero());
    assert_eq!(Rational::default(), Rational::zero());
    assert_eq!(Rational::zero().negate(), Rational::zero());
    assert_eq!(neg.pow_i32(0).unwrap(), Rational::one());
    assert_eq!(
        neg.pow_i32(3).unwrap(),
        Rational::from_ratio(-27, 64).unwrap()
    );
    assert!(neg.pow_i32(5_000).is_err());
    assert!(pos.div(&Rational::zero()).is_err());
    assert!((neg.to_f64_approx() + 0.75).abs() < 1e-12);
    assert!((Rational::zero().to_f64_approx()).abs() < 1e-12);
    let huge_rat = Rational::new(false, &huge_a, &BigUint::from_u64(10)).unwrap();
    let approx = huge_rat.to_f64_approx();
    assert!(approx.is_finite(), "expected finite f64, got {approx}");
    assert!(
        approx > 3.4e37 && approx < 3.5e37,
        "unexpected approx {approx}"
    );
    let tiny_rat = Rational::new(
        false,
        &BigUint::one(),
        &BigUint::from_u64(2).pow_u32(100).unwrap(),
    )
    .unwrap();
    let tiny_approx = tiny_rat.to_f64_approx();
    assert!(
        tiny_approx > 0.0 && tiny_approx < 1e-29,
        "got {tiny_approx}"
    );
    assert_eq!(BigUint::from_u64(10).to_radix_string(1, |_| '0'), "");
    assert_eq!(BigUint::from_u64(10).to_radix_string(0, |_| '0'), "");
}

#[test]
fn regression_panics_and_dos_limits() {
    let opts = FormatOptions::default();

    // 1. Multi-byte UTF-8 immediately after digits must never panic.
    let euro = translate_blob(
        "Cost is 35€ in 2025—2026 (5’ and 35年).",
        &BlobOptions::default(),
    );
    assert!(euro.translated.contains("2Ɛ€"));
    assert!(euro.translated.contains("1209—120ᘔ"));

    // 2. Unguarded unary/power recursion and huge chained exponentiation must error cleanly.
    let unary_bomb = format!("{}1", "-".repeat(100));
    assert!(evaluate_dozenal(&unary_bomb, &opts).is_err());
    let power_bomb = format!("{}1", "1^".repeat(100));
    assert!(evaluate_dozenal(&power_bomb, &opts).is_err());
    assert!(evaluate_dozenal("((2^1228)^1228)", &opts).is_err());
    assert!(evaluate_dozenal(&"1+".repeat(1_500), &opts).is_err());

    // 3. Unary minus precedence: -2^2 = -(2^2) = -4, while (-2)^2 = 4 and 2^-2 = 0;3.
    assert_eq!(evaluate_dozenal("-2 ^ 2", &opts).unwrap().exact, "-4");
    assert_eq!(evaluate_dozenal("(-2) ^ 2", &opts).unwrap().exact, "4");
    assert_eq!(evaluate_dozenal("2 ^ -2", &opts).unwrap().exact, "0;3");

    // 4. Pitch-class transpose overflow and lowercase open-E / enharmonics.
    let pcs = analyze_pitch_classes(
        &["G".to_owned(), "ɛ".to_owned()],
        250,
        0,
        Dialect::Syllabics,
    )
    .unwrap();
    assert_eq!(pcs.pitch_classes, vec![7, 11]);
    assert_eq!(pcs.transposed_glyphs, vec!["5", "9"]);
    let enh = analyze_pitch_classes(
        &[
            "Cb".to_owned(),
            "B#".to_owned(),
            "E#".to_owned(),
            "Fb".to_owned(),
            "F♯".to_owned(),
        ],
        0,
        0,
        Dialect::Syllabics,
    )
    .unwrap();
    assert_eq!(enh.pitch_classes, vec![0, 4, 5, 6, 11]);

    // 5. Conversion parser rejects empty cycles and spaces inside mantissas.
    assert!(parse_decimal("0.()").is_err());
    assert!(parse_decimal("0.5()").is_err());
    assert!(parse_decimal("1 2 3").is_err());
}

#[test]
fn regression_math_and_parsing_bugs() {
    let opts = FormatOptions::default();

    // 6. Lexical rounding carry, negative rounding to zero, sevenths, zero hundred, large scales.
    let near_one = Rational::from_ratio(23, 24).unwrap();
    assert_eq!(
        format_dozenal_words(&near_one, LexicalStyle::Colloquial, NumberForm::Cardinal, 1),
        "one"
    );
    let near_two = Rational::from_ratio(47, 24).unwrap();
    assert_eq!(
        format_dozenal_words(&near_two, LexicalStyle::Colloquial, NumberForm::Cardinal, 1),
        "two"
    );
    let tiny_neg = Rational::from_ratio(-1, 24).unwrap();
    assert_eq!(
        format_dozenal_words(&tiny_neg, LexicalStyle::Colloquial, NumberForm::Cardinal, 0),
        "zero"
    );
    assert_eq!(
        parse_english_number_words("two sevenths").unwrap().value,
        Rational::from_ratio(2, 7).unwrap()
    );
    assert_eq!(
        parse_english_number_words("zero hundred").unwrap().value,
        Rational::zero()
    );
    assert!(parse_english_number_words(&"gross ".repeat(100)).is_err());
    let huge_pow = BigUint::from_u64(12).pow_u32(15).unwrap();
    let huge_words = format_dozenal_words(
        &Rational::new(false, &huge_pow, &BigUint::one()).unwrap(),
        LexicalStyle::Colloquial,
        NumberForm::Cardinal,
        4,
    );
    assert_ne!(huge_words, "one");

    // 7. Carpentry mixed fractions and negative roundtrip.
    let mixed = feet_inches_to_dozenal(5, "10 1/2", &opts).unwrap();
    assert_eq!(mixed.dozenal_feet, "5;ᘔ6");
    let neg_fi = feet_inches_to_dozenal(-2, "6", &opts).unwrap();
    assert_eq!(neg_fi.dozenal_feet, "-2;6");
    let neg_sub = dozenal_feet_to_feet_inches("-0;6", &opts).unwrap();
    assert_eq!(neg_sub.feet, 0);
    assert_eq!(neg_sub.inches_decimal, "-6");
    assert_eq!(
        feet_inches_to_dozenal(neg_sub.feet, &neg_sub.inches_decimal, &opts)
            .unwrap()
            .dozenal_feet,
        "-0;6"
    );

    // 8. Unit conversion f64 overflow and tiny values.
    assert!(convert_unit(1e308, "hr", "s", TgmGravity::Pendlebury, &opts).is_err());
    let tiny_u = convert_unit(
        1e-13,
        "m",
        "m",
        TgmGravity::Pendlebury,
        &FormatOptions {
            precision: 16,
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_ne!(tiny_u.dozenal_value, "0");

    // 9. Blob false positives and protected spans.
    let prose = translate_blob(
        "The final score was gross profit. Email 123@example.com. Date 12/31/2026. Code ``35`` and v1.2.3-beta.12 and 192.168.1.1:8080.",
        &BlobOptions::default(),
    );
    assert!(
        prose
            .translated
            .contains("The final score was gross profit.")
    );
    assert!(prose.translated.contains("123@example.com."));
    assert!(prose.translated.contains("12/31/2026"));
    assert!(prose.translated.contains("``35``"));
    assert!(prose.translated.contains("v1.2.3-beta.12"));
    assert!(prose.translated.contains("192.168.1.1:8080"));
    let to_digits = BlobOptions {
        form_mode: FormMode::ToDigits,
        ..BlobOptions::default()
    };
    assert_eq!(
        translate_blob("minus two and a hundred", &to_digits).translated,
        "-2 and 84"
    );
}

#[test]
fn conversion_rounding_modes_scientific_and_errors() {
    let half_up = FormatOptions {
        precision: 1,
        rounding: RoundingMode::HalfUp,
        ..FormatOptions::default()
    };
    let half_even = FormatOptions {
        precision: 1,
        rounding: RoundingMode::HalfEven,
        ..FormatOptions::default()
    };
    let trunc = FormatOptions {
        precision: 1,
        rounding: RoundingMode::Truncate,
        ..FormatOptions::default()
    };
    // 1/24 = 0;06₁₂ (exact tie at 1 fractional digit).
    assert_eq!(decimal_to_dozenal("1/24", &half_up).unwrap().rounded, "0;1");
    assert_eq!(decimal_to_dozenal("1/24", &half_even).unwrap().rounded, "0");
    assert_eq!(decimal_to_dozenal("1/24", &trunc).unwrap().rounded, "0");
    // 3/24 = 1/8 = 0;16₁₂ (tie after odd digit 1 -> HalfEven rounds to 0;2).
    assert_eq!(
        decimal_to_dozenal("1/8", &half_even).unwrap().rounded,
        "0;2"
    );
    // Carry into integer part: 11/12 + 1/24 = 23/24 = 0;Ɛ6₁₂ -> rounds to 1.
    assert_eq!(decimal_to_dozenal("23/24", &half_up).unwrap().rounded, "1");
    // Negative value rounding to 0 does not emit "-0".
    assert_eq!(decimal_to_dozenal("-1/24", &trunc).unwrap().rounded, "0");

    // Decimal & dozenal scientific notation and tags.
    let def = FormatOptions::default();
    assert_eq!(decimal_to_dozenal("+1.25e2", &def).unwrap().decimal, "125");
    assert_eq!(decimal_to_dozenal("2.5E-1", &def).unwrap().exact, "0;3");
    assert_eq!(decimal_to_dozenal("10₁₀", &def).unwrap().exact, "ᘔ");
    assert_eq!(dozenal_to_decimal("2Ɛ_z", &def).unwrap().decimal, "35");
    assert_eq!(dozenal_to_decimal("2Ɛ_12", &def).unwrap().decimal, "35");
    assert_eq!(dozenal_to_decimal("2Ɛ₁₂", &def).unwrap().decimal, "35");
    assert_eq!(dozenal_to_decimal(";6", &def).unwrap().decimal, "0.5");
    assert_eq!(dozenal_to_decimal("0;4", &def).unwrap().decimal, "0.(3)");
    assert_eq!(
        decimal_to_dozenal("0", &def).unwrap().integer_divisors,
        Vec::<u8>::new()
    );

    // Long period exceeding MAX_CYCLE_DIGITS truncates cleanly with "...".
    let long_cycle = decimal_to_dozenal("1/1009", &def).unwrap();
    assert!(!long_cycle.terminates);
    assert!(long_cycle.exact.ends_with("..."));

    // Error cases.
    assert!(parse_decimal("").is_err());
    assert!(parse_decimal(&"1".repeat(600)).is_err());
    assert!(parse_decimal("+").is_err());
    assert!(parse_decimal(".").is_err());
    assert!(parse_decimal("0.(3").is_err());
    assert!(parse_decimal("1e999999").is_err());
    assert!(parse_dozenal("1*10^999999999999999999999").is_err());
}

#[test]
fn lexical_covers_all_styles_and_fractions() {
    // Exercise digits 0..11 and ordinals across every style.
    for style in [
        LexicalStyle::Colloquial,
        LexicalStyle::Pendlebury,
        LexicalStyle::Dsa,
        LexicalStyle::Sdn,
    ] {
        for num in [
            0_i128, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 24, 35, 47, 144, 1728, 20_736, -5,
        ] {
            let rat = Rational::from_i128(num);
            let card = format_dozenal_words(&rat, style, NumberForm::Cardinal, 6);
            let ord = format_dozenal_words(&rat, style, NumberForm::Ordinal, 6);
            assert!(!card.is_empty());
            assert!(!ord.is_empty());
        }
        // Repeating fraction verbalization.
        let rep = format_dozenal_words(
            &Rational::from_ratio(1, 5).unwrap(),
            style,
            NumberForm::Cardinal,
            4,
        );
        assert!(rep.contains("dit"));
        assert!(rep.contains("(approx)"));
        // Terminating fraction verbalization.
        let term = format_dozenal_words(
            &Rational::from_ratio(-5, 2).unwrap(),
            style,
            NumberForm::Cardinal,
            4,
        );
        assert!(term.starts_with("minus "));
        assert!(term.contains("dit"));
    }

    // Exercise English word vocabularies: teens, tens, ordinals, scales.
}

#[test]
fn lexical_covers_english_vocabularies_and_errors() {
    let cases = [
        ("zero", 0),
        ("zeroth", 0),
        ("first", 1),
        ("second", 2),
        ("third", 3),
        ("fourth", 4),
        ("fifth", 5),
        ("sixth", 6),
        ("seventh", 7),
        ("eighth", 8),
        ("ninth", 9),
        ("ten", 10),
        ("tenth", 10),
        ("eleven", 11),
        ("eleventh", 11),
        ("twelve", 12),
        ("twelfth", 12),
        ("thirteen", 13),
        ("thirteenth", 13),
        ("fourteen", 14),
        ("fourteenth", 14),
        ("fifteen", 15),
        ("fifteenth", 15),
        ("sixteen", 16),
        ("sixteenth", 16),
        ("seventeen", 17),
        ("seventeenth", 17),
        ("eighteen", 18),
        ("eighteenth", 18),
        ("nineteen", 19),
        ("nineteenth", 19),
        ("twentieth", 20),
        ("thirtieth", 30),
        ("fortieth", 40),
        ("fifty", 50),
        ("fiftieth", 50),
        ("sixty", 60),
        ("sixtieth", 60),
        ("seventy", 70),
        ("seventieth", 70),
        ("eighty", 80),
        ("eightieth", 80),
        ("ninety", 90),
        ("ninetieth", 90),
        ("a dozen", 12),
        ("dozenth", 12),
        ("a gross", 144),
        ("one hundredth", 100),
        ("one thousand", 1_000),
        ("thousandth", 1_000),
        ("one million", 1_000_000),
        ("millionth", 1_000_000),
        ("one billion", 1_000_000_000),
        ("billionth", 1_000_000_000),
        ("one trillion", 1_000_000_000_000),
        ("trillionth", 1_000_000_000_000),
        ("negative twelve", -12),
    ];
    for (phrase, expected) in cases {
        let parsed = parse_english_number_words(phrase).unwrap();
        assert_eq!(
            parsed.value,
            Rational::from_i128(expected),
            "phrase: {phrase}"
        );
    }

    // Spoken fractions and decimals.
}

#[test]
fn lexical_covers_spoken_fractions_and_errors() {
    let frac_cases = [
        ("a half", 1, 2),
        ("three halves", 3, 2),
        ("one third", 1, 3),
        ("two thirds", 2, 3),
        ("a quarter", 1, 4),
        ("two fifths", 2, 5),
        ("five sixths", 5, 6),
        ("three eighths", 3, 8),
        ("four ninths", 4, 9),
        ("seven tenths", 7, 10),
        ("five twelfths", 5, 12),
        ("minus one and a half", -3, 2),
        ("point oh five", 1, 20),
        (
            "zero point one two three four five six seven eight nine",
            123_456_789,
            1_000_000_000,
        ),
    ];
    for (phrase, num, den) in frac_cases {
        let parsed = parse_english_number_words(phrase).unwrap();
        assert_eq!(
            parsed.value,
            Rational::from_ratio(num, den).unwrap(),
            "phrase: {phrase}"
        );
    }

    // Case patterns.
    assert_eq!(CasePattern::detect("Thirty-five"), CasePattern::Sentence);
    assert_eq!(CasePattern::Sentence.apply("twenty-elv"), "Twenty-elv");
    assert_eq!(CasePattern::Sentence.apply(""), "");
    assert_eq!(
        translate_number_words("two hundred and thirty-nine", LexicalStyle::Colloquial, 8).unwrap(),
        "one gross seventy-elv"
    );
    assert_eq!(
        translate_number_words("one hundred and twenty", LexicalStyle::Colloquial, 8).unwrap(),
        "dekty"
    );
    assert_eq!(
        translate_number_words("one hundred and thirty-two", LexicalStyle::Colloquial, 8).unwrap(),
        "elvty"
    );

    // Invalid word phrases.
    for bad in [
        "",
        "   ",
        "minus",
        "and five",
        "five and",
        "first second",
        "twenty thirty",
        "five point",
        "five point cat",
        "first point five",
        "banana",
        "first thirds",
    ] {
        assert!(
            parse_english_number_words(bad).is_err(),
            "expected err for: {bad}"
        );
    }
}

#[test]
fn blob_covers_protected_types_modes_and_ordinals() {
    let input = "Email dev@example.com, IP 192.168.1.1, block ```35``` and 1,000 items: 1st, 2nd, 3rd, 13th, 14th, 25th, 1/5.";
    let exact_opts = BlobOptions {
        exact_repetend: true,
        ..BlobOptions::default()
    };
    let res = translate_blob(input, &exact_opts);
    assert!(res.translated.contains("dev@example.com"));
    assert!(res.translated.contains("192.168.1.1"));
    assert!(res.translated.contains("```35```"));
    assert!(res.translated.contains("6Ɛ4 items"));
    assert!(
        res.translated
            .contains("1st, 2nd, 3rd, 11th, 12th, 21st, 0;(2497).")
    );
    assert!(res.spans.iter().any(|s| s.kind == SpanKind::Protected));

    let to_words = BlobOptions {
        form_mode: FormMode::ToWords,
        protect_technical_spans: false,
        percentage_mode: PercentageMode::Perbiqua,
        exact_repetend: true,
        ..BlobOptions::default()
    };
    let words_res = translate_blob("35th item at 25% off", &to_words);
    assert_eq!(words_res.translated, "twenty-elvth item at 30 perbiqua off");

    let to_digits = BlobOptions {
        form_mode: FormMode::ToDigits,
        ..BlobOptions::default()
    };
    let ord_digits = translate_blob("thirty-fifth and minus two", &to_digits);
    assert!(ord_digits.translated.starts_with("2Ɛth"));
}

#[test]
fn calculator_covers_unary_unicode_ops_and_errors() {
    let opts = FormatOptions::default();
    assert_eq!(
        evaluate_dozenal("+2Ɛ − 1 × 2 ÷ 2", &opts).unwrap().exact,
        "2ᘔ"
    );
    assert_eq!(evaluate_dozenal("-(-3)", &opts).unwrap().exact, "3");
    assert!(evaluate_dozenal("1 + 2 3", &opts).is_err());
    assert!(evaluate_dozenal("1 $ 2", &opts).is_err());
    assert!(evaluate_dozenal("()", &opts).is_err());
    let deep = format!("{}1{}", "(".repeat(70), ")".repeat(70));
    assert!(evaluate_dozenal(&deep, &opts).is_err());
}

#[test]
fn units_carpentry_and_music_cover_all_dimensions() {
    let opts = FormatOptions::default();
    let pairs = [
        (1.0, "hr", "tim", Dimension::Time, 20_736.0),
        (60.0, "s", "min", Dimension::Time, 1.0),
        (100.0, "cm", "m", Dimension::Length, 1.0),
        (1000.0, "mm", "m", Dimension::Length, 1.0),
        (3.0, "ft", "yd", Dimension::Length, 1.0),
        (6.0, "pica", "in", Dimension::Length, 1.0),
        (1.0, "grafut", "m", Dimension::Length, 0.295_580_5),
        (1000.0, "mL", "L", Dimension::Volume, 1.0),
        (1.0, "gal", "L", Dimension::Volume, 3.785_411_784),
        (1.0, "volm", "L", Dimension::Volume, 25.824_2),
        (1000.0, "g", "kg", Dimension::Mass, 1.0),
        (16.0, "oz", "lb", Dimension::Mass, 1.0),
        (1728.0, "emomaz", "maz", Dimension::Mass, 1.0),
        (1.0, "kJ", "J", Dimension::Energy, 1000.0),
        (1.0, "werg", "J", Dimension::Energy, 74.855_5),
    ];
    for (val, from, to, dim, expected) in pairs {
        let res = convert_unit(val, from, to, TgmGravity::IsoStandard, &opts).unwrap();
        assert_eq!(res.dimension, dim);
        assert!(
            (res.decimal_value - expected).abs() < expected.abs().mul_add(1e-3, 1e-6),
            "{from}->{to}: got {}, expected {expected}",
            res.decimal_value
        );
    }

    assert!(convert_unit(f64::NAN, "m", "ft", TgmGravity::Pendlebury, &opts).is_err());
    assert!(convert_unit(1.0, "m", "kg", TgmGravity::Pendlebury, &opts).is_err());
    assert!(convert_unit(1.0, "furlong", "m", TgmGravity::Pendlebury, &opts).is_err());

    let neg_ft = dozenal_feet_to_feet_inches("-2;6", &opts).unwrap();
    assert_eq!(neg_ft.feet, -2);
    assert_eq!(neg_ft.inches_decimal, "6");
    let fi = feet_inches_to_dozenal(0, "6", &opts).unwrap();
    assert_eq!(fi.dozenal_feet, "0;6");

    // All 12 pitch classes via notes, digits, and glyphs.
    let all_notes: Vec<String> = [
        "0", "C#", "D", "Eb", "4", "F", "F#", "G", "Ab", "A", "ᘔ", "Ɛ", "T", "B",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let music = analyze_pitch_classes(&all_notes, 1, 3, Dialect::Forte).unwrap();
    assert_eq!(music.pitch_classes.len(), 12);
    assert_eq!(music.glyphs[10], "T");
    assert_eq!(music.glyphs[11], "E");
    assert!(analyze_pitch_classes(&[], 0, 0, Dialect::Syllabics).is_err());
    assert!(analyze_pitch_classes(&[String::new()], 0, 0, Dialect::Syllabics).is_err());
    assert!(analyze_pitch_classes(&["99".to_owned()], 0, 0, Dialect::Syllabics).is_err());
}
