//! The server's identity, as a user of the crate sees it.

#[cfg(test)]
mod identity {
    use mcpref_core::{Identity, IdentityError};

    fn with(namespace: &str, project: &str) -> Result<Identity, IdentityError> {
        Identity::new(namespace, project, "1.0.0", "Weather tools")
    }

    #[test]
    fn the_parts_are_kept() {
        let id = with("com.example", "my_weather-2").unwrap();
        assert_eq!(id.name(), "com.example/my_weather-2");
        assert_eq!(id.version(), "1.0.0");
        assert_eq!(id.description(), "Weather tools");
    }

    #[test]
    fn a_name_with_a_character_that_is_not_allowed_is_refused() {
        for (namespace, project) in [
            ("", "weather"),
            ("com.example", ""),
            ("com_example", "x"),
            ("com.example", "a/b"),
            ("com.example", "é"),
        ] {
            let error = with(namespace, project).unwrap_err();
            assert_eq!(
                error,
                IdentityError::Name {
                    name: format!("{namespace}/{project}")
                }
            );
        }
    }

    #[test]
    fn a_joined_name_of_200_characters_is_the_longest() {
        let namespace = "a".repeat(100);
        assert!(with(&namespace, &"b".repeat(99)).is_ok());
        let error = with(&namespace, &"b".repeat(100)).unwrap_err();
        assert_eq!(
            error,
            IdentityError::NameLength {
                length: 201,
                limit: 200
            }
        );
    }

    #[test]
    fn a_description_needs_1_to_100_characters() {
        let described = |text: &str| Identity::new("com.example", "x", "1", text);
        assert!(described(&"é".repeat(100)).is_ok());
        assert!(described("").is_err());
        let error = described(&"é".repeat(101)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the description has 101 characters; use 1 to 100"
        );
    }

    #[test]
    fn a_version_needs_1_to_255_characters() {
        let versioned = |text: &str| Identity::new("com.example", "x", text, "y");
        assert!(versioned(&"1".repeat(255)).is_ok());
        assert!(versioned("").is_err());
        assert!(versioned(&"1".repeat(256)).is_err());
    }
}
