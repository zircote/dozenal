//! The program with a content folder.

#[cfg(test)]
mod content {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use serde_json::{Value, json};

    fn run(folder: &Path, more: &[&str], input: &[Value]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .args(["stdio", "--content"])
            .arg(folder)
            .args(more)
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

    fn request(method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    }

    fn lines(text: &[u8]) -> Vec<Value> {
        let text = std::str::from_utf8(text).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// A new folder for one test, with these files.
    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("content-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        root
    }

    /// A file of each kind of fault, next to a good one.
    fn faulty(name: &str) -> (PathBuf, Vec<&'static str>) {
        let root = folder(
            name,
            &[
                ("resources/good.md", "good"),
                ("resources/.env", "hidden"),
                ("resources/resources.toml", "[files.\"gone.md\"]"),
                ("resuorces/a.md", "a misspelled folder"),
            ],
        );
        #[allow(unused_mut)]
        let mut bad = vec!["resuorces", "resources/.env", "resources/resources.toml"];
        #[cfg(unix)]
        {
            let made = Command::new("mkfifo")
                .arg(root.join("resources/pipe"))
                .status();
            assert!(made.unwrap().success());
            std::os::unix::fs::symlink("good.md", root.join("resources/link")).unwrap();
            bad.extend(["resources/pipe", "resources/link"]);
        }
        (root, bad)
    }

    #[test]
    fn a_mounted_file_is_a_resource() {
        let root = folder("good", &[("resources/a.md", "hello")]);
        let read = request("resources/read", json!({"uri": "content:///a.md"}));
        let output = run(&root, &[], &[read]);
        assert_eq!(output.status.code(), Some(0));
        let answer = &lines(&output.stdout)[0];
        assert_eq!(answer["result"]["contents"][0]["text"], "hello");
    }

    #[test]
    fn one_start_names_every_bad_file() {
        let (root, bad) = faulty("bad");
        let output = run(&root, &[], &[]);
        assert_eq!(output.status.code(), Some(4));
        assert_eq!(output.stdout, b"");
        let problem = lines(&output.stderr).pop().unwrap();
        let kind = problem["type"].as_str().unwrap();
        assert!(kind.ends_with("#content-invalid"), "{kind}");
        let detail = problem["detail"].as_str().unwrap();
        for path in &bad {
            assert!(
                detail.contains(&format!("\n  {path}: ")),
                "{path}: {detail}"
            );
        }
        assert_eq!(detail.lines().count(), bad.len() + 1, "{detail}");
    }

    #[test]
    fn an_option_starts_the_server_without_the_bad_files() {
        let (root, bad) = faulty("skipped");
        let list = request("resources/list", json!({}));
        let output = run(&root, &["--skip-bad-content"], &[list]);
        assert_eq!(output.status.code(), Some(0));
        // A project can have resources of its own too.
        let answer = &lines(&output.stdout)[0];
        let all = answer["result"]["resources"].as_array().unwrap().iter();
        let uris = all.map(|one| one["uri"].as_str().unwrap());
        let mounted: Vec<_> = uris.filter(|uri| uri.starts_with("content:")).collect();
        assert_eq!(mounted, ["content:///good.md"]);
        let events = lines(&output.stderr);
        let skipped = events.iter().filter(|e| e["event"] == "content_skipped");
        let count: u64 = skipped.map(|e| e["count"].as_u64().unwrap()).sum();
        assert_eq!(usize::try_from(count).unwrap(), bad.len());
    }

    #[test]
    fn a_folder_that_is_not_there_always_stops_the_server() {
        let root = folder("gone", &[]).join("nothing");
        let output = run(&root, &["--skip-bad-content"], &[]);
        assert_eq!(output.status.code(), Some(4));
    }
}
