//! The program over standard input and output, with whatever features are built in.

#[cfg(test)]
mod stdio {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, Command, Output, Stdio};
    use std::time::Duration;

    use serde_json::{Value, json};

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

    fn lines(text: &[u8]) -> Vec<Value> {
        let text = std::str::from_utf8(text).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn a_client_is_served_until_it_leaves() {
        let output = run(&["stdio"], &[request(1, "server/discover", json!({}))]);
        assert_eq!(output.status.code(), Some(0));
        let answers = lines(&output.stdout);
        assert_eq!(
            answers[0]["result"]["supportedVersions"],
            json!(["2026-07-28"])
        );
        let events = lines(&output.stderr);
        assert_eq!(events.first().unwrap()["event"], "server_started");
        assert_eq!(events.last().unwrap()["event"], "server_stopped");
    }

    #[test]
    fn a_problem_has_its_own_exit_code_and_a_fix() {
        let output = run(&["stdio", "--log-file", env!("CARGO_TARGET_TMPDIR")], &[]);
        assert_eq!(output.status.code(), Some(4));
        assert_eq!(output.stdout, b"");
        let problem = lines(&output.stderr).pop().unwrap();
        assert!(
            problem["type"]
                .as_str()
                .unwrap()
                .ends_with("#file-unusable")
        );
        assert_eq!(problem["exit_code"], 4);
        assert_ne!(problem["suggested_fix"]["description"], "");
    }

    #[test]
    fn a_line_that_an_earlier_run_left_unfinished_does_not_spoil_the_next() {
        let path = concat!(env!("CARGO_TARGET_TMPDIR"), "/unfinished.jsonl");
        for (before, whole) in [("{\"at\":", 1), ("{}\n", 1), ("", 0)] {
            std::fs::write(path, before).unwrap();
            let output = run(&["stdio", "--log-file", path], &[]);
            assert_eq!(output.status.code(), Some(0));
            let text = std::fs::read_to_string(path).unwrap();
            assert!(text.starts_with(before) && !text.contains("\n\n"), "{text}");
            let events = lines(
                text.lines()
                    .skip(whole)
                    .collect::<Vec<_>>()
                    .join("\n")
                    .as_bytes(),
            );
            assert_eq!(events.first().unwrap()["event"], "server_started");
            assert_eq!(events.last().unwrap()["event"], "server_stopped");
        }
    }

    #[test]
    fn the_help_says_what_the_command_does() {
        let output = run(&["stdio", "--help"], &[]);
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(
            help.starts_with("Serve one client over standard input and output\n"),
            "{help}"
        );
    }

    #[test]
    fn a_log_level_is_one_of_five() {
        for level in ["off", "error", "warn", "info", "debug"] {
            let output = run(&["stdio", "--log-level", level], &[]);
            assert_eq!(output.status.code(), Some(0));
            assert_eq!(
                output.stderr.is_empty(),
                !matches!(level, "info" | "debug"),
                "{level}"
            );
        }
        assert_eq!(
            run(&["stdio", "--log-level", "loud"], &[]).status.code(),
            Some(2)
        );
    }

    #[test]
    fn a_server_that_could_run_no_calls_does_not_start() {
        let output = run(&["stdio", "--max-calls", "0"], &[]);
        assert_eq!(output.status.code(), Some(2));
    }

    /// Starts the program, and never reads its standard error.
    fn unheard(arguments: &[&str]) -> Child {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        command.args(arguments).stdin(Stdio::piped());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().unwrap()
    }

    fn ended(child: &mut Child) -> Option<i32> {
        let mut tries = 0;
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status.code();
            }
            tries += 1;
            if tries > 600 {
                child.kill().unwrap();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// More lines than the pipe and the queue can hold.
    #[test]
    fn a_client_that_reads_no_log_still_gets_every_answer() {
        const REQUESTS: u32 = 3000;
        let mut child = unheard(&["stdio"]);
        let mut stdin = child.stdin.take().unwrap();
        let answers = BufReader::new(child.stdout.take().unwrap()).lines();
        let asking = std::thread::spawn(move || {
            for id in 0..REQUESTS {
                writeln!(stdin, "{}", request(id, "server/discover", json!({}))).unwrap();
            }
        });
        let answers = std::thread::spawn(move || answers.count());
        assert_eq!(ended(&mut child), Some(0));
        asking.join().unwrap();
        assert_eq!(answers.join().unwrap(), 3000);
    }

    #[test]
    fn a_problem_that_nobody_reads_does_not_keep_the_program() {
        // More than a pipe holds, and less than Linux allows for one argument.
        let long = "x".repeat(100_000);
        let mut child = unheard(&["stdio", "--log-level", &long]);
        assert_eq!(ended(&mut child), Some(2));
    }

    #[test]
    fn a_connected_client_can_wait_before_it_speaks() {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--log-level", "off"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(child.try_wait().unwrap(), None, "it stopped by itself");
        drop(child.stdin.take());
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }

    #[test]
    fn an_answer_as_the_first_message_is_a_connection_problem() {
        let answer = json!({"jsonrpc": "2.0", "id": 1, "result": {}});
        assert_eq!(run(&["stdio"], &[answer]).status.code(), Some(5));
        // A notification expects nothing, so the server waits for the next message.
        let notice = json!({"jsonrpc": "2.0", "method": "notifications/unknown"});
        assert_eq!(run(&["stdio"], &[notice]).status.code(), Some(0));
    }

    #[test]
    fn a_wrong_option_is_a_problem_like_any_other() {
        let output = run(&["stdio", "--log-level", "loud"], &[]);
        assert_eq!(output.status.code(), Some(2));
        let problems = lines(&output.stderr);
        assert_eq!(problems.len(), 1);
        let kind = problems[0]["type"].as_str().unwrap();
        assert!(kind.ends_with("#usage-invalid"), "{kind}");
        let detail = problems[0]["detail"].as_str().unwrap();
        assert!(
            detail.starts_with("invalid value 'loud'")
                && !detail.contains("Usage")
                && !detail.contains("--help"),
            "{detail}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_signal_stops_the_program_as_soon_as_it_has_started() {
        for signal in ["-TERM", "-INT"] {
            stops_on(signal);
        }
    }

    #[cfg(unix)]
    fn stops_on(signal: &str) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg("stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // `wait` would close the input, and the server would stop for that reason.
        let _open = child.stdin.take().unwrap();
        let mut log = std::io::BufReader::new(child.stderr.take().unwrap());
        let mut first = String::new();
        std::io::BufRead::read_line(&mut log, &mut first).unwrap();
        assert!(first.contains("server_started"), "{first}");
        let sent = Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        let mut ended = None;
        for _ in 0..100 {
            ended = ended.or_else(|| child.try_wait().unwrap());
            std::thread::sleep(Duration::from_millis(if ended.is_some() { 0 } else { 50 }));
        }
        let _ = child.kill();
        assert_eq!(
            ended.expect("still running after 5 seconds").code(),
            Some(0),
            "{signal}"
        );
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut log, &mut rest).unwrap();
        assert!(rest.contains("server_stopped"), "{signal}: {rest}");
    }
}
