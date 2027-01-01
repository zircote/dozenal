//! The program with a folder of skills.

#[cfg(test)]
mod skills {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use serde_json::{Value, json};

    const MAIN: &str = "---\nname: pdf\ndescription: Reads PDF files\n---\nSteps\n";

    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("skills-{name}"));
        let _ = fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join("skills").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        root
    }

    fn run(folder: &Path, more: &[&str], requests: &[(&str, Value)]) -> Output {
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
        for (id, (method, params)) in requests.iter().enumerate() {
            let mut params = params.clone();
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            // The program may have stopped already, which its exit code shows.
            let _ = writeln!(stdin, "{line}");
        }
        drop(stdin);
        child.wait_with_output().unwrap()
    }

    fn answers(output: &Output) -> Vec<Value> {
        let text = std::str::from_utf8(&output.stdout).unwrap();
        let mut answers: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        answers.sort_by_key(|answer| answer["id"].as_u64());
        answers
    }

    #[test]
    fn a_client_finds_a_skill_and_reads_its_files() {
        let files = [("pdf/SKILL.md", MAIN), ("pdf/forms/a.md", "Form")];
        let output = run(
            &folder("good", &files),
            &[],
            &[
                ("skills/list", json!({})),
                ("skills/get", json!({"uri": "skill://pdf/SKILL.md"})),
                (
                    "resources/directory/read",
                    json!({"uri": "skill://pdf/forms"}),
                ),
                ("resources/read", json!({"uri": "skill://pdf/forms/a.md"})),
            ],
        );
        let answers = answers(&output);
        let skill = &answers[0]["result"]["skills"][0];
        assert_eq!(skill["frontmatter"]["name"], "pdf");
        assert_eq!(&answers[1]["result"]["skill"], skill);
        let inside = &answers[2]["result"]["resources"];
        assert_eq!(inside[0]["uri"], "skill://pdf/forms/a.md");
        assert_eq!(answers[3]["result"]["contents"][0]["text"], "Form");
    }

    #[cfg(unix)]
    #[test]
    fn a_skill_with_a_link_stops_the_server_or_is_left_out_whole() {
        let root = folder(
            "link",
            &[
                ("pdf/SKILL.md", MAIN),
                ("safe/SKILL.md", &MAIN.replace("pdf", "safe")),
            ],
        );
        std::os::unix::fs::symlink("/etc/hosts", root.join("skills/pdf/hosts")).unwrap();
        let output = run(&root, &[], &[]);
        assert_eq!(output.status.code(), Some(4));
        let error = String::from_utf8(output.stderr).unwrap();
        for path in ["skills/pdf/hosts", "skills/pdf/SKILL.md"] {
            assert!(error.contains(path), "{error}");
        }

        let list = [("skills/list", json!({}))];
        let output = run(&root, &["--skip-bad-content"], &list);
        let skills = answers(&output)[0]["result"]["skills"].clone();
        assert_eq!(skills.as_array().unwrap().len(), 1);
        assert_eq!(skills[0]["frontmatter"]["name"], "safe");
    }
}
