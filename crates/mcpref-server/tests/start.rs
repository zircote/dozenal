//! A start with more than one mistake.

#[cfg(test)]
mod start {
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Stdio};

    #[test]
    fn bad_content_is_named_although_an_option_is_wrong_too() {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("start-both");
        fs::create_dir_all(root.join("resuorces")).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--allow-writes", "--content"])
            .arg(&root)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(4));
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("resuorces"), "{text}");
    }
}
