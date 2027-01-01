//! A client mounts from a registry while the program runs, with a stand-in program in place of
//! skopeo.
#![cfg(unix)]

#[cfg(test)]
mod runtime_fetched {
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use mcpref_content_oci::Digest;
    use serde_json::{Value, json};

    /// What the stand-in prints, and what must be in no answer, no log, and no audit record.
    const MARK: &str = "marked-secret-7a4e";

    /// The folders of one test: a layout to hand out, a folder for the fetches, and a folder with a
    /// stand-in named `skopeo`.
    struct Scene {
        root: PathBuf,
        digest: Digest,
    }

    impl Scene {
        fn new(name: &str) -> Self {
            let root =
                Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-fetched-{name}"));
            let _ = fs::remove_dir_all(&root);
            for folder in ["scratch", "programs"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            let digest = layout(&root.join("layout"));
            let here = root.display();
            let script = format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{here}/arguments'\n\
                 echo '{MARK} on standard output'\necho '{MARK} on standard error' >&2\n\
                 for last; do :; done\ncp -R '{here}/layout' \"${{last#oci:}}\"\n"
            );
            let program = root.join("programs/skopeo");
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            fs::write(
                root.join("policy.json"),
                r#"{"default":[{"type":"reject"}]}"#,
            )
            .unwrap();
            Self { root, digest }
        }

        /// The program over standard input and output, with the tools that write, the switch, the
        /// source `registry.example/team`, and these options.
        fn program(&self, options: &[&str]) -> Command {
            let rest = std::env::var("PATH").unwrap_or_default();
            let path = format!("{}:{rest}", self.root.join("programs").display());
            let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
            command
                .args(["stdio", "--mount-scratch"])
                .arg(self.root.join("scratch"))
                .args(["--allow-writes", "--audit-file"])
                .arg(self.root.join("audit.jsonl"))
                .args(["--allow-runtime-mounts", "--runtime-source"])
                .arg("registry.example/team")
                .args(options)
                .env("PATH", path)
                .env_remove("MCPREF_MOUNT")
                .env_remove("MCPREF_MOUNTS_FILE")
                .env_remove("MCPREF_ALLOW_RUNTIME_MOUNTS")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            command
        }

        /// The options with which a client can mount from the registry.
        fn allowed(&self) -> [String; 4] {
            let policy = self.root.join("policy.json");
            [
                "--mount-registry".to_owned(),
                "registry.example".to_owned(),
                "--mount-policy".to_owned(),
                policy.to_string_lossy().into_owned(),
            ]
        }

        /// Starts the program, sends it these requests one after the other, each after the answer
        /// to the one before, and gives the answers and what the program wrote when it ended.
        fn ask(&self, options: &[&str], requests: &[(&str, Value)]) -> (Vec<Value>, Output) {
            let mut child = self.program(options).spawn().unwrap();
            let mut stdin = child.stdin.take().unwrap();
            let mut stdout = BufReader::new(child.stdout.take().unwrap());
            let mut answers = Vec::new();
            for (id, (method, params)) in requests.iter().enumerate() {
                let mut params = params.clone();
                params["_meta"] = json!({
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                    "io.modelcontextprotocol/clientCapabilities": {},
                });
                let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
                writeln!(stdin, "{line}").unwrap();
                answers.push(answer(&mut stdout, id));
            }
            drop(stdin);
            (answers, child.wait_with_output().unwrap())
        }

        fn mount(&self, place: &str) -> (&'static str, Value) {
            let source = format!("{place}@{}", self.digest);
            let arguments = json!({"source": source, "domain": "extra"});
            (
                "tools/call",
                json!({"name": "mount_artifact", "arguments": arguments}),
            )
        }

        /// Whether the stand-in was started.
        fn was_started(&self) -> bool {
            self.root.join("arguments").exists()
        }

        /// What is left in the folder for the fetches.
        fn left(&self) -> usize {
            fs::read_dir(self.root.join("scratch")).unwrap().count()
        }
    }

    /// Reads the answer to the request with this number.
    fn answer(stdout: &mut impl BufRead, id: usize) -> Value {
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(stdout.read_line(&mut line).unwrap(), 0, "no answer to {id}");
            let one: Value = serde_json::from_str(&line).unwrap();
            if one["id"] == id {
                return one;
            }
        }
    }

    /// A layout with one file, and the digest of its manifest.
    fn layout(folder: &Path) -> Digest {
        let blobs = folder.join("blobs/sha256");
        fs::create_dir_all(&blobs).unwrap();
        let store = |bytes: &[u8]| {
            let digest = Digest::of(bytes);
            fs::write(blobs.join(digest.hex()), bytes).unwrap();
            digest
        };
        let text = store(b"Start with the guide.");
        let manifest = store(
            format!(
                r#"{{"schemaVersion":2,"layers":[{{"mediaType":"text/markdown","digest":"{text}","annotations":{{"org.opencontainers.image.title":"resources/start.md"}}}}]}}"#
            )
            .as_bytes(),
        );
        fs::write(
            folder.join("oci-layout"),
            r#"{"imageLayoutVersion":"1.0.0"}"#,
        )
        .unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#);
        fs::write(folder.join("index.json"), index).unwrap();
        manifest
    }

    /// The problem that stopped the program: its exit code, the end of its type, and its detail.
    fn problem(output: &Output) -> (Option<i32>, String, String) {
        let text = std::str::from_utf8(&output.stderr).unwrap();
        let last = text.lines().last().unwrap_or_default();
        let problem: Value = serde_json::from_str(last).unwrap_or_default();
        let kind = problem["type"].as_str().unwrap_or_default();
        let kind = kind.rsplit_once('#').unwrap_or_default().1.to_owned();
        let detail = problem["detail"].as_str().unwrap_or_default().to_owned();
        (output.status.code(), kind, detail)
    }

    #[test]
    fn a_client_mounts_from_a_registry_on_both_lists_and_nothing_of_skopeo_is_told() {
        let scene = Scene::new("good");
        let allowed = scene.allowed();
        let options: Vec<&str> = allowed.iter().map(String::as_str).collect();
        let requests = [
            scene.mount("registry.example/team/pack"),
            ("resources/list", json!({})),
        ];
        let (answers, output) = scene.ask(&options, &requests);
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        assert_eq!(answers[0]["result"]["isError"], false, "{}", answers[0]);
        let listed = answers[1].to_string();
        assert!(listed.contains("content:///extra/start.md"), "{listed}");
        let audit = fs::read_to_string(scene.root.join("audit.jsonl")).unwrap();
        assert!(audit.contains(&scene.digest.to_string()), "{audit}");
        let log = String::from_utf8(output.stderr).unwrap();
        for text in [answers[0].to_string(), listed, audit, log] {
            assert!(!text.contains("marked"), "{text}");
        }
        assert_eq!(scene.left(), 0);
    }

    #[test]
    fn a_request_for_a_registry_off_the_run_time_sources_starts_no_fetch() {
        let scene = Scene::new("off-sources");
        let allowed = scene.allowed();
        let options: Vec<&str> = allowed.iter().map(String::as_str).collect();
        let requests = [
            scene.mount("registry.example/other/pack"),
            ("resources/list", json!({})),
        ];
        let (answers, output) = scene.ask(&options, &requests);
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        assert_eq!(answers[0]["result"]["isError"], true, "{}", answers[0]);
        let refusal = answers[0].to_string();
        assert!(refusal.contains("is not under a source"), "{refusal}");
        assert!(!answers[1].to_string().contains("extra"), "{}", answers[1]);
        assert!(!scene.was_started());
        assert_eq!(scene.left(), 0);
    }

    #[test]
    fn a_registry_for_run_time_that_could_never_be_fetched_safely_stops_the_server() {
        let scene = Scene::new("start");
        let policy = scene.root.join("policy.json");
        let policy = policy.to_str().unwrap();
        let key = scene.root.join("no-such.pub");
        let cases: [(&[&str], &str); 5] = [
            // Off the list of the registries that may be fetched from.
            (&["--mount-policy", policy], "--mount-registry"),
            (
                &[
                    "--mount-registry",
                    "other.example",
                    "--mount-policy",
                    policy,
                ],
                "--mount-registry",
            ),
            // Nothing says which signatures count, so skopeo would follow the policy of the computer.
            (&["--mount-registry", "registry.example"], "--runtime-key"),
            // A call of the tool would be given up before the fetch.
            (
                &[
                    "--mount-registry",
                    "registry.example",
                    "--mount-policy",
                    policy,
                    "--mount-fetch-seconds",
                    "360",
                ],
                "--mount-fetch-seconds",
            ),
            (
                &[
                    "--mount-registry",
                    "registry.example",
                    "--runtime-key",
                    key.to_str().unwrap(),
                ],
                "key",
            ),
        ];
        for (options, word) in cases {
            let output = scene.program(options).output().unwrap();
            let (code, kind, detail) = problem(&output);
            assert_eq!(
                (code, kind.as_str()),
                (Some(2), "runtime-mounts-refused"),
                "{options:?}: {detail}"
            );
            assert!(detail.contains(word), "{options:?}: {detail}");
            assert!(!scene.was_started(), "{options:?}");
        }
    }
}
