//! The digest that names an artifact.

#[cfg(test)]
mod digest {
    use mcpref_content_oci::{Digest, OciError};

    /// The SHA-256 digest of no bytes at all.
    const OF_NOTHING: &str =
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn a_digest_is_written_as_it_was_read() {
        let digest: Digest = OF_NOTHING.parse().unwrap();
        assert_eq!(digest.to_string(), OF_NOTHING);
        assert_eq!(digest.hex(), &OF_NOTHING[7..]);
    }

    #[test]
    fn the_digest_of_bytes_is_their_sha_256() {
        assert_eq!(Digest::of(b"").to_string(), OF_NOTHING);
        assert_ne!(Digest::of(b"a"), Digest::of(b""));
    }

    #[test]
    fn bytes_that_match_pass_the_check() {
        let digest = Digest::of(b"invented content");
        assert_eq!(digest.check(b"invented content"), Ok(()));
    }

    #[test]
    fn changed_bytes_fail_the_check() {
        let expected = Digest::of(b"invented content");
        let error = expected.check(b"invented content!").unwrap_err();
        let found = Digest::of(b"invented content!");
        assert_eq!(error, OciError::WrongDigest { expected, found });
        let message = error.to_string();
        assert!(message.contains(&expected.to_string()), "{message}");
        assert!(message.contains(&found.to_string()), "{message}");
    }

    #[test]
    fn a_digest_of_another_form_is_refused() {
        let upper = OF_NOTHING.to_uppercase().replace("SHA256", "sha256");
        let short = &OF_NOTHING[..70];
        let long = format!("{OF_NOTHING}0");
        let other = OF_NOTHING.replace("sha256", "sha512");
        let not_hex = OF_NOTHING.replace('e', "g");
        let split = OF_NOTHING.replace("e3", "é");
        for text in [
            "",
            "sha256:",
            &OF_NOTHING[7..],
            &upper,
            short,
            &long,
            &other,
            &not_hex,
            &split,
        ] {
            let error = text.parse::<Digest>().unwrap_err();
            assert!(matches!(error, OciError::BadDigest { .. }), "{text}");
        }
    }

    #[test]
    fn an_error_repeats_only_the_start_of_a_long_text() {
        let text = "x".repeat(10_000);
        let message = text.parse::<Digest>().unwrap_err().to_string();
        assert!(message.len() < 300, "{}", message.len());
    }

    #[test]
    fn an_error_about_a_digest_shows_no_control_character() {
        let error = "sha256:\u{1b}[31mzz"
            .parse::<Digest>()
            .unwrap_err()
            .to_string();
        assert!(!error.contains('\u{1b}'), "{error}");
        assert!(error.contains("\\u{1b}[31mzz"), "{error}");
    }
}
