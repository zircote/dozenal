//! The content that this repository ships. A mistake in it is found here, and not by an operator.

#[cfg(test)]
mod own_content {
    use std::path::Path;
    use std::process::{Command, Stdio};

    #[test]
    fn the_content_of_this_project_can_be_served() {
        let output = Command::new(env!("CARGO_BIN_EXE_dozenal"))
            .args(["stdio", "--content"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(0), "{log}");
    }
}
