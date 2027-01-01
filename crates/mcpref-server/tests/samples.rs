//! The program with its sample tools, started as a client would start it.

#[cfg(test)]
mod samples {
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use serde_json::{Value, json};

    const SECRET: &str = "a-very-private-text";

    fn run(arguments: &[&str], input: &[Value]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for line in input {
            // The program may have stopped already, which its exit code shows.
            let _ = writeln!(stdin, "{line}");
        }
        drop(stdin);
        child.wait_with_output().unwrap()
    }

    fn request(id: u32, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
    }

    fn save(id: u32) -> Value {
        let arguments = json!({"text": SECRET});
        request(
            id,
            "tools/call",
            json!({"name": "mcpref_save_note", "arguments": arguments}),
        )
    }

    fn lines(text: &[u8]) -> Vec<Value> {
        let text = std::str::from_utf8(text).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn file(name: &str) -> PathBuf {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn tools_that_write_start_off() {
        let list = request(1, "tools/list", json!({}));
        let output = run(&["stdio"], &[list, save(2)]);
        assert_eq!(output.status.code(), Some(0));
        let mut answers = lines(&output.stdout);
        answers.sort_by_key(|answer| answer["id"].as_u64());
        let tools = answers[0]["result"]["tools"].as_array().unwrap();
        let listed = |name| tools.iter().any(|tool| tool["name"] == name);
        assert!(
            listed("mcpref_list_notes") && !listed("mcpref_save_note"),
            "{tools:?}"
        );
        assert_eq!(
            answers[1]["error"]["code"], -32602,
            "tools that write start off"
        );
        let events = lines(&output.stderr);
        assert_eq!(events.first().unwrap()["event"], "server_started");
        assert_eq!(events.last().unwrap()["event"], "server_stopped");
    }

    #[test]
    fn a_change_is_audited_and_private_text_is_in_no_log() {
        let (audit, log) = (file("audit.jsonl"), file("log.jsonl"));
        let options = [
            "stdio",
            "--log-level",
            "debug",
            "--log-file",
            log.to_str().unwrap(),
            "--allow-writes",
            "--audit-file",
            audit.to_str().unwrap(),
        ];
        let wrong = json!({"name": "mcpref_save_note", "arguments": {SECRET: SECRET}});
        let output = run(&options, &[save(1), request(2, "tools/call", wrong)]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stderr, b"");
        let audit = std::fs::read(audit).unwrap();
        let log = std::fs::read(log).unwrap();
        let records = lines(&audit);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["action"], "mcpref_save_note");
        assert_eq!(records[1]["outcome"], "ok");
        assert!(
            lines(&log)
                .iter()
                .any(|event| event["event"] == "tool_finished")
        );
        for text in [audit, log] {
            assert!(!String::from_utf8(text).unwrap().contains(SECRET));
        }
    }

    #[test]
    fn writes_need_an_audit_file_that_can_be_used() {
        let folder = env!("CARGO_TARGET_TMPDIR");
        for (arguments, code, kind) in [
            (vec!["stdio", "--allow-writes"], 2, "audit-file-missing"),
            (
                vec!["stdio", "--allow-writes", "--audit-file", folder],
                4,
                "file-unusable",
            ),
        ] {
            let output = run(&arguments, &[]);
            assert_eq!(output.status.code(), Some(code), "{arguments:?}");
            assert_eq!(output.stdout, b"");
            let problem = lines(&output.stderr).pop().unwrap();
            assert!(
                problem["type"]
                    .as_str()
                    .unwrap()
                    .ends_with(&format!("#{kind}"))
            );
            assert_eq!(problem["exit_code"], code);
            assert_ne!(problem["suggested_fix"]["description"], "");
        }
    }

    #[test]
    fn options_that_could_not_work_are_refused() {
        let path = file("unused.jsonl");
        for (option, value) in [
            ("--max-calls", "0"),
            ("--max-calls", "257"),
            ("--max-result-characters", "0"),
            // Without --allow-writes, nothing would ever be recorded.
            ("--audit-file", path.to_str().unwrap()),
        ] {
            let output = run(&["stdio", option, value], &[]);
            assert_eq!(output.status.code(), Some(2), "{option} {value}");
        }
    }

    #[test]
    fn the_two_logs_cannot_share_a_file() {
        let path = file("shared.jsonl");
        let path = path.to_str().unwrap();
        let options = [
            "stdio",
            "--allow-writes",
            "--audit-file",
            path,
            "--log-file",
            path,
        ];
        let output = run(&options, &[]);
        assert_eq!(output.status.code(), Some(2));
        let problem = lines(&output.stderr).pop().unwrap();
        let kind = problem["type"].as_str().unwrap();
        assert!(kind.ends_with("#files-shared"), "{kind}");
    }

    #[cfg(unix)]
    #[test]
    fn the_two_logs_cannot_share_a_place_by_other_names() {
        let (one, other) = (file("linked-1.jsonl"), file("linked-2.jsonl"));
        std::fs::write(&one, "").unwrap();
        std::fs::hard_link(&one, &other).unwrap();
        let (one, other) = (one.to_str().unwrap(), other.to_str().unwrap());
        for (audit, more) in [
            (one, vec!["--log-file", other]),
            // Without --log-file, the log goes there.
            ("/dev/stderr", vec![]),
        ] {
            let mut options = vec!["stdio", "--allow-writes", "--audit-file", audit];
            options.extend(more);
            refused(&options, "#files-shared");
        }
        // Without a log, there is nothing to mix.
        let mut options = vec!["stdio", "--allow-writes", "--audit-file", "/dev/stderr"];
        options.extend(["--log-level", "off"]);
        assert_eq!(run(&options, &[]).status.code(), Some(0));
    }

    #[cfg(unix)]
    #[test]
    fn no_log_goes_between_the_messages_to_the_client() {
        refused(&["stdio", "--log-file", "/dev/stdout"], "#output-shared");
        let audit = ["stdio", "--allow-writes", "--audit-file", "/dev/stdout"];
        refused(&audit, "#output-shared");
        // Nothing is mixed there.
        let output = run(&["stdio", "--log-file", "/dev/null"], &[]);
        assert_eq!(output.status.code(), Some(0));
    }

    /// The path of a stream says something else when the stream goes to a file.
    #[cfg(unix)]
    #[test]
    fn standard_output_is_known_when_it_goes_to_a_file() {
        let path = file("messages.txt");
        let link = file("link.txt");
        std::os::unix::fs::symlink("/dev/stdout", &link).unwrap();
        for log in [
            "/dev/stdout",
            path.to_str().unwrap(),
            link.to_str().unwrap(),
        ] {
            let status = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
                .args(["stdio", "--log-file", log])
                .stdin(Stdio::null())
                .stdout(std::fs::File::create(&path).unwrap())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(2), "{log}");
        }
    }

    /// As after `2>&1` in a shell.
    #[cfg(unix)]
    #[test]
    fn standard_error_may_not_be_the_place_of_the_messages() {
        for (level, code, what) in [("info", 2, "#output-shared"), ("off", 0, "")] {
            let path = file("both.txt");
            let both = std::fs::File::create(&path).unwrap();
            let status = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
                .args(["stdio", "--log-level", level])
                .stdin(Stdio::null())
                .stdout(both.try_clone().unwrap())
                .stderr(both)
                .status()
                .unwrap();
            assert_eq!(status.code(), Some(code), "{level}");
            assert!(std::fs::read_to_string(&path).unwrap().contains(what));
        }
    }

    #[cfg(unix)]
    fn refused(options: &[&str], why: &str) {
        let output = run(options, &[]);
        assert_eq!(output.status.code(), Some(2), "{options:?}");
        assert!(output.stdout.is_empty(), "{options:?}");
        let problem = lines(&output.stderr).pop().unwrap();
        let kind = problem["type"].as_str().unwrap();
        assert!(kind.ends_with(why), "{kind}");
    }

    #[test]
    fn the_log_says_when_the_server_stopped_because_of_a_problem() {
        let log = file("problem.jsonl");
        let options = [
            "stdio",
            "--allow-writes",
            "--log-file",
            log.to_str().unwrap(),
        ];
        assert_eq!(run(&options, &[]).status.code(), Some(2));
        let last = lines(&std::fs::read(log).unwrap()).pop().unwrap();
        assert_eq!(
            (&last["event"], &last["level"], &last["outcome"]),
            (&json!("server_stopped"), &json!("error"), &json!("error"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_a_new_audit_file() {
        use std::os::unix::fs::PermissionsExt;
        let audit = file("private.jsonl");
        let path = audit.to_str().unwrap();
        run(&["stdio", "--allow-writes", "--audit-file", path], &[]);
        let mode = std::fs::metadata(audit).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
