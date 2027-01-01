//! The option for the key that signs the state of a question.

#[cfg(test)]
mod input {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    fn key(name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn start(path: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--state-key-file"])
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    #[test]
    fn a_long_enough_key_is_taken() {
        let output = start(&key("key-good", format!("{}\n", "a".repeat(32))));
        assert_eq!(output.status.code(), Some(0));
    }

    #[test]
    fn each_byte_of_a_random_key_counts() {
        let mut bytes = [0xff; 32];
        bytes[31] = b'\n';
        let output = start(&key("key-random", bytes));
        assert_eq!(output.status.code(), Some(0));
    }

    #[test]
    fn a_short_or_missing_key_stops_the_server_and_is_not_shown() {
        // The end of the line does not make a key longer.
        let short = key("key-short", format!("{}\n", "a".repeat(31)));
        for (path, want) in [(short, "31 bytes"), ("no/such/key".into(), "no/such/key")] {
            let output = start(&path);
            assert_eq!(output.status.code(), Some(4));
            let text = String::from_utf8(output.stderr).unwrap();
            assert!(
                text.contains("key-invalid") && text.contains(want),
                "{text}"
            );
            assert!(!text.contains("aaaa"), "{text}");
        }
    }
}
