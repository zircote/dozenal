//! The options for tasks.

#[cfg(test)]
mod tasks {
    use std::process::{Command, Stdio};

    #[test]
    fn the_limits_have_limits() {
        for (option, value, code) in [
            ("--max-tasks", "1", 0),
            ("--max-tasks", "128", 0),
            ("--max-tasks", "0", 2),
            ("--max-tasks", "129", 2),
            ("--max-task-seconds", "604800", 0),
            ("--max-task-seconds", "0", 2),
            ("--max-task-seconds", "604801", 2),
        ] {
            let status = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
                .args(["stdio", option, value])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(code), "{option} {value}");
        }
    }
}
