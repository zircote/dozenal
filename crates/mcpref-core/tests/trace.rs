//! Which trace context counts.

#[cfg(test)]
mod trace {
    use mcpref_core::TraceParent;

    const GOOD: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";

    #[test]
    fn a_valid_value_gives_its_two_numbers() {
        let expected = TraceParent {
            trace: 0x0af7_6519_16cd_43dd_8448_eb21_1c80_319c,
            span: 0xb7ad_6b71_6920_3331,
        };
        let unsampled = GOOD.replace("-01", "-00");
        let later = GOOD.replacen("00", "01", 1) + "-more";
        for text in [GOOD, &unsampled, &later] {
            assert_eq!(TraceParent::parse(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn a_value_that_is_not_valid_is_ignored() {
        let zeros = |digits| "0".repeat(digits);
        for text in [
            String::new(),
            "some text".to_owned(),
            GOOD.to_uppercase(),
            GOOD.replacen("00", "ff", 1),
            GOOD.to_owned() + "-more",
            GOOD.to_owned() + "0",
            GOOD.replace("0af7651916cd43dd8448eb211c80319c", &zeros(32)),
            GOOD.replace("b7ad6b7169203331", &zeros(16)),
            GOOD.replace("0af7", "+af7"),
            GOOD.replace("-01", ""),
        ] {
            assert_eq!(TraceParent::parse(&text), None, "{text}");
        }
    }
}
