//! Mounting at run time, in the program itself. Every layout here is invented.

#[cfg(test)]
mod runtime_mounts {
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};

    use mcpref_content_oci::Digest;
    use serde_json::{Value, json};

    const PROMPT: &str = "---\ndescription: Sums up a text\n---\nSum up the text.\n";
    const SKILL: &str = "---\nname: review-text\ndescription: Reviews a text\n---\nSteps\n";

    /// A pack with one file of each kind, in the layout of a content folder.
    const PACK: [(&str, &str); 3] = [
        ("prompts/summarize.md", PROMPT),
        ("resources/guides/start.md", "Start with the guide."),
        ("skills/review-text/SKILL.md", SKILL),
    ];

    /// A folder for one test.
    fn folder(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// Runs the program over this transport with these options, and sends it these requests.
    fn run(transport: &str, options: &[&str], requests: &[(&str, Value)]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg(transport)
            .args(options)
            .env_remove("MCPREF_MOUNT")
            .env_remove("MCPREF_MOUNTS_FILE")
            .env_remove("MCPREF_ALLOW_RUNTIME_MOUNTS")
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

    /// The answers, in the order of the requests.
    fn read(output: &Output) -> Vec<Value> {
        let text = std::str::from_utf8(&output.stdout).unwrap();
        let lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let mut answers: Vec<Value> = lines.filter(|one: &Value| one["id"].is_u64()).collect();
        answers.sort_by_key(|answer| answer["id"].as_u64());
        answers
    }

    /// The problem that stopped the program: the end of its type, and its detail.
    fn problem(output: &Output) -> (String, String) {
        let text = std::str::from_utf8(&output.stderr).unwrap();
        let last = text.lines().last().unwrap_or_default();
        let problem: Value = serde_json::from_str(last).unwrap_or_default();
        let kind = problem["type"].as_str().unwrap_or_default();
        let kind = kind.rsplit_once('#').unwrap_or_default().1.to_owned();
        (
            kind,
            problem["detail"].as_str().unwrap_or_default().to_owned(),
        )
    }

    /// The names of the tools that the program lists.
    fn tools(output: &Output) -> Vec<String> {
        let answers = read(output);
        let tools = answers[0]["result"]["tools"].as_array().unwrap().iter();
        tools
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The options that turn on the tools that write, with an audit file in this folder.
    fn writing(root: &Path) -> [String; 3] {
        let audit = root.join("audit.jsonl");
        [
            "--allow-writes".to_owned(),
            "--audit-file".to_owned(),
            audit.to_str().unwrap().to_owned(),
        ]
    }

    #[test]
    fn without_the_switch_neither_tool_is_listed_or_run() {
        let root = folder("off");
        let writing = writing(&root);
        let options: Vec<&str> = writing.iter().map(String::as_str).collect();
        let call = json!({"name": "mount_artifact", "arguments": {"source": "/x", "domain": "a"}});
        let gone = json!({"name": "unmount_artifact", "arguments": {"domain": "a"}});
        let requests = [
            ("tools/list", json!({})),
            ("tools/call", call),
            ("tools/call", gone),
        ];
        let output = run("stdio", &options, &requests);
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let listed = tools(&output);
        // The tools that write are on, so only the switch keeps these two away.
        assert!(
            listed.contains(&"mcpref_save_note".to_owned()),
            "{listed:?}"
        );
        assert!(!listed.contains(&"mount_artifact".to_owned()), "{listed:?}");
        assert!(
            !listed.contains(&"unmount_artifact".to_owned()),
            "{listed:?}"
        );
        for answer in &read(&output)[1..] {
            assert!(answer["error"].is_object(), "{answer}");
        }
    }

    #[test]
    fn the_switch_without_a_source_stops_the_server() {
        let root = folder("no-source");
        let writing = writing(&root);
        let mut options: Vec<&str> = writing.iter().map(String::as_str).collect();
        options.push("--allow-runtime-mounts");
        let output = run("stdio", &options, &[]);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, b"");
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "runtime-mounts-refused");
        assert!(detail.contains("allows no source"), "{detail}");
        // A source that names nothing would allow every source.
        options.extend(["--runtime-source", "/"]);
        let output = run("stdio", &options, &[]);
        assert_eq!(output.status.code(), Some(2));
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "runtime-mounts-refused");
        assert!(detail.contains("would allow every source"), "{detail}");
    }

    #[test]
    fn a_source_or_a_key_under_which_every_later_mount_would_fail_stops_the_server() {
        let root = folder("unusable");
        let writing = writing(&root);
        let source = root.to_str().unwrap();
        let not_a_key = root.join("not-a-key.pem");
        fs::write(&not_a_key, "no key").unwrap();
        for (more, want) in [
            // A request names a folder as a full path, or with `./` at its start.
            (
                &["--runtime-source", "packs"][..],
                "not a folder that a request can name",
            ),
            (
                &[
                    "--runtime-source",
                    source,
                    "--runtime-source",
                    "registry.example/team",
                ][..],
                "not a folder that a request can name",
            ),
            (
                &["--runtime-source", source, "--runtime-source", " "][..],
                "would allow every source",
            ),
            (
                &[
                    "--runtime-source",
                    source,
                    "--runtime-key",
                    "/no/such/key.pub",
                ][..],
                "the key of a mount cannot be used",
            ),
            (
                &[
                    "--runtime-source",
                    source,
                    "--runtime-key",
                    not_a_key.to_str().unwrap(),
                ][..],
                "the key of a mount cannot be used",
            ),
        ] {
            let mut options: Vec<&str> = writing.iter().map(String::as_str).collect();
            options.push("--allow-runtime-mounts");
            options.extend(more);
            let output = run("stdio", &options, &[]);
            assert_eq!(output.status.code(), Some(2), "{more:?}");
            assert_eq!(output.stdout, b"");
            let (kind, detail) = problem(&output);
            assert_eq!(kind, "runtime-mounts-refused", "{more:?}");
            assert!(detail.contains(want), "{more:?}: {detail}");
        }
    }

    #[test]
    fn a_source_without_the_switch_is_a_mistake_of_the_command_line() {
        let root = folder("no-switch");
        let output = run("stdio", &["--runtime-source", root.to_str().unwrap()], &[]);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(problem(&output).0, "usage-invalid");
    }

    #[test]
    fn the_switch_without_the_tools_that_write_stops_the_server() {
        let root = folder("no-writes");
        let source = root.to_str().unwrap();
        let options = ["--allow-runtime-mounts", "--runtime-source", source];
        let output = run("stdio", &options, &[]);
        assert_eq!(output.status.code(), Some(2));
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "runtime-mounts-refused");
        assert!(detail.contains("--allow-writes"), "{detail}");
    }

    /// A mount at run time lives in one copy of the program, and several copies can serve one
    /// client over HTTP.
    #[test]
    fn the_switch_on_a_transport_that_copies_share_stops_the_server() {
        let root = folder("shared");
        let writing = writing(&root);
        let mut options: Vec<&str> = writing.iter().map(String::as_str).collect();
        let source = root.to_str().unwrap();
        options.extend(["--allow-runtime-mounts", "--runtime-source", source]);
        options.extend(["--listen", "127.0.0.1:0"]);
        // What the other features need over HTTP, so that only the switch stops the server.
        let key = root.join("state.key");
        fs::write(&key, "0123456789abcdef0123456789abcdef").unwrap();
        // only: input
        if cfg!(feature = "input") {
            options.extend(["--state-key-file", key.to_str().unwrap()]);
        }
        // end: input
        // only: server-card
        if cfg!(feature = "server-card") {
            options.extend(["--public-url", "http://localhost:8080/mcp"]);
        }
        // end: server-card
        let output = run("http", &options, &[]);
        assert_eq!(output.status.code(), Some(2));
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "runtime-mounts-refused");
        assert!(detail.contains("several copies"), "{detail}");
    }

    /// A layout in this folder with one manifest, whose layers are plain files with these paths and
    /// contents. It gives the source of a mount: the folder with the digest.
    fn layout(folder: &Path, files: &[(&str, &str)]) -> String {
        let blobs = folder.join("blobs/sha256");
        fs::create_dir_all(&blobs).unwrap();
        let store = |bytes: &[u8]| {
            let digest = Digest::of(bytes);
            fs::write(blobs.join(digest.hex()), bytes).unwrap();
            digest
        };
        let layers: Vec<String> = files
            .iter()
            .map(|(path, text)| {
                let digest = store(text.as_bytes());
                format!(
                    r#"{{"mediaType":"text/markdown","digest":"{digest}","annotations":{{"org.opencontainers.image.title":"{path}"}}}}"#
                )
            })
            .collect();
        let manifest =
            store(format!(r#"{{"schemaVersion":2,"layers":[{}]}}"#, layers.join(",")).as_bytes());
        fs::write(
            folder.join("oci-layout"),
            r#"{"imageLayoutVersion":"1.0.0"}"#,
        )
        .unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#);
        fs::write(folder.join("index.json"), index).unwrap();
        format!("{}@{manifest}", folder.display())
    }

    /// A program that is asked one request at a time, so that each request sees what the one before
    /// it left.
    struct Session {
        child: Child,
        input: ChildStdin,
        output: BufReader<ChildStdout>,
        asked: u64,
        /// What the program said without being asked.
        notices: Vec<Value>,
    }

    impl Session {
        /// Starts the program over standard input and output, with the tools that write and with
        /// mounting at run time from the folder `allowed` of this root.
        fn start(root: &Path, more: &[&str]) -> Self {
            let writing = writing(root);
            let allowed = root.join("allowed");
            fs::create_dir_all(&allowed).unwrap();
            let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
                .arg("stdio")
                .args(&writing)
                .args(["--allow-runtime-mounts", "--runtime-source"])
                .arg(&allowed)
                .args(more)
                .env_remove("MCPREF_MOUNT")
                .env_remove("MCPREF_MOUNTS_FILE")
                .env_remove("MCPREF_ALLOW_RUNTIME_MOUNTS")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            Self {
                input: child.stdin.take().unwrap(),
                output: BufReader::new(child.stdout.take().unwrap()),
                child,
                asked: 0,
                notices: Vec::new(),
            }
        }

        /// Sends a request without waiting for its answer, and gives its ID.
        fn send(&mut self, method: &str, mut params: Value) -> u64 {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            self.asked += 1;
            let id = self.asked;
            let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
            writeln!(self.input, "{line}").unwrap();
            id
        }

        /// The next line that the program writes. It is empty when the program has stopped.
        fn line(&mut self) -> Value {
            let mut line = String::new();
            self.output.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap_or_default()
        }

        /// Sends a request and waits for its answer.
        fn ask(&mut self, method: &str, params: Value) -> Value {
            let id = self.send(method, params);
            let mut said = self.line();
            while said["id"] != id {
                assert!(!said.is_null(), "the program stopped: {}", self.log());
                self.notices.push(said);
                said = self.line();
            }
            said
        }

        /// Calls a tool. It gives whether the call failed, and what the tool said.
        fn call(&mut self, name: &str, arguments: &Value) -> (bool, String) {
            let answer = self.ask("tools/call", json!({"name": name, "arguments": arguments}));
            let result = &answer["result"];
            let failed = answer["error"].is_object() || result["isError"] == true;
            let said = result["content"][0]["text"].as_str();
            let said = said.or_else(|| answer["error"]["message"].as_str());
            (failed, said.unwrap_or_default().to_owned())
        }

        fn mount(&mut self, source: &str, domain: &str) -> (bool, String) {
            self.call(
                "mount_artifact",
                &json!({"source": source, "domain": domain}),
            )
        }

        fn unmount(&mut self, domain: &str) -> (bool, String) {
            self.call("unmount_artifact", &json!({"domain": domain}))
        }

        /// Everything that the program serves: the URIs of the resources and of the skills, and the
        /// names of the prompts and of the tools.
        fn served(&mut self) -> Vec<String> {
            let mut served = Vec::new();
            for (method, list, name) in [
                ("resources/list", "resources", "uri"),
                ("prompts/list", "prompts", "name"),
                ("skills/list", "skills", "uri"),
                ("tools/list", "tools", "name"),
            ] {
                let answer = self.ask(method, json!({}));
                let all = answer["result"][list].as_array().unwrap().iter();
                served.extend(all.map(|one| format!("{list}: {}", one[name].as_str().unwrap())));
            }
            served
        }

        /// Stops the program, and gives what it wrote to standard error.
        fn log(&mut self) -> String {
            let _ = self.child.kill();
            let mut log = String::new();
            if let Some(mut error) = self.child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut error, &mut log);
            }
            log
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// A root with a pack below the folder `allowed`, and the option for a mount of the start named
    /// `fixed`. It gives the root, the source of the pack, and the mount.
    fn prepared(name: &str) -> (PathBuf, String, String) {
        let root = folder(name);
        let pack = layout(&root.join("allowed/pack"), &PACK);
        let fixed = layout(&root.join("fixed"), &[("resources/first.md", "first")]);
        (root, pack, format!("type=oci,source={fixed},domain=fixed"))
    }

    #[test]
    fn with_the_switch_both_tools_are_listed() {
        let (root, _, _) = prepared("on");
        let mut session = Session::start(&root, &[]);
        let served = session.served();
        for tool in ["tools: mount_artifact", "tools: unmount_artifact"] {
            assert!(served.contains(&tool.to_owned()), "{served:?}");
        }
    }

    #[test]
    fn a_mount_adds_a_domain_to_every_list_and_an_unmount_takes_it_away() {
        let (root, pack, fixed) = prepared("mount");
        let mut session = Session::start(&root, &["--mount", &fixed]);
        let before = session.served();
        assert!(
            before.contains(&"resources: content:///fixed/first.md".to_owned()),
            "{before:?}"
        );
        let (failed, said) = session.mount(&pack, "pack");
        assert!(!failed, "{said}");
        assert!(
            said.contains("mounted the domain 'pack' from sha256:"),
            "{said}"
        );
        assert!(said.contains("lost when the server stops"), "{said}");
        let with = session.served();
        for added in [
            "resources: content:///pack/guides/start.md",
            "resources: skill://pack/review-text/SKILL.md",
            "prompts: pack_summarize",
            "skills: skill://pack/review-text/SKILL.md",
        ] {
            assert!(with.contains(&added.to_owned()), "{added}: {with:?}");
        }
        assert_eq!(with.len(), before.len() + 4, "{with:?}");
        let read = session.ask(
            "resources/read",
            json!({"uri": "content:///pack/guides/start.md"}),
        );
        assert_eq!(
            read["result"]["contents"][0]["text"], "Start with the guide.",
            "{read}"
        );
        let (failed, said) = session.unmount("pack");
        assert!(!failed, "{said}");
        assert!(said.contains("removed the domain 'pack'"), "{said}");
        assert_eq!(session.served(), before);
        let gone = session.ask(
            "resources/read",
            json!({"uri": "content:///pack/guides/start.md"}),
        );
        assert!(gone["error"].is_object(), "{gone}");
    }

    /// One test for each refusal. After each one, the program serves exactly what it served before.
    #[test]
    fn a_request_that_is_refused_leaves_every_list_as_it_was() {
        let (root, pack, fixed) = prepared("refused");
        // A layout that every other rule accepts, in a folder that the operator did not allow.
        let outside = layout(&root.join("outside"), &PACK);
        let through = outside.replace("outside", "allowed/../outside");
        let hidden = layout(
            &root.join("allowed/hidden"),
            &[("resources/a.md", "a"), ("resources/.env", "hidden")],
        );
        let same = layout(&root.join("allowed/same"), &[("guide.md", "another")]);
        let (place, digest) = pack.rsplit_once('@').unwrap();
        let other_digest = format!("{place}@{}", Digest::of(b"another"));
        // The content folder gives `content:///taken/guide.md`, as a mount of the domain `taken` would.
        let content = root.join("content");
        fs::create_dir_all(content.join("resources/taken")).unwrap();
        fs::write(content.join("resources/taken/guide.md"), "of the folder").unwrap();
        let content = content.to_str().unwrap();
        let mut session = Session::start(&root, &["--mount", &fixed, "--content", content]);
        let (failed, said) = session.mount(&pack, "kept");
        assert!(!failed, "{said}");
        let before = session.served();
        let mount = |source: &str, domain: &str| json!({"source": source, "domain": domain});
        let refusals = [
            // A source off the allowlist.
            (
                "mount_artifact",
                mount(&outside, "pack"),
                "not under a source",
            ),
            (
                "mount_artifact",
                mount(&through, "pack"),
                "not under a source",
            ),
            // A domain that exists: one of the start, and one of a request.
            (
                "mount_artifact",
                mount(&pack, "fixed"),
                "there is a domain 'fixed' already",
            ),
            (
                "mount_artifact",
                mount(&pack, "kept"),
                "there is a domain 'kept' already",
            ),
            // A domain of the start.
            (
                "unmount_artifact",
                json!({"domain": "fixed"}),
                "only the operator can remove it",
            ),
            (
                "unmount_artifact",
                json!({"domain": "nowhere"}),
                "there is no domain 'nowhere'",
            ),
            // The rules of a mount of the start.
            ("mount_artifact", mount(place, "pack"), "no sha256 digest"),
            (
                "mount_artifact",
                mount(&other_digest, "pack"),
                "no manifest with the digest",
            ),
            ("mount_artifact", mount(&pack, "Not_A_Domain"), "lower-case"),
            ("mount_artifact", mount(&hidden, "pack"), "cannot be served"),
            // A name that another source gives.
            (
                "mount_artifact",
                json!({"source": same, "domain": "taken", "kind": "resources"}),
                "both give the resource 'content:///taken/guide.md'",
            ),
            // A request cannot name a key.
            (
                "mount_artifact",
                json!({"source": pack, "domain": "pack", "key": "/keys/cosign.pub"}),
                "",
            ),
        ];
        for (tool, arguments, word) in refusals {
            let (failed, said) = session.call(tool, &arguments);
            assert!(failed, "{arguments}: {said}");
            assert!(said.contains(word), "{arguments}: {said}");
            assert_eq!(session.served(), before, "{arguments}");
        }
        assert!(digest.starts_with("sha256:"));
        // What was refused can still be mounted as the rules allow.
        let (failed, said) = session.mount(&pack, "pack");
        assert!(!failed, "{said}");
    }

    /// A layout that cosign saved, with a signature, and the public key beside it.
    const SAVED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../mcpref-content-oci/tests/fixtures/cosign-3.1.7"
    );
    const SAVED_DIGEST: &str =
        "sha256:ed6c036cded2bfe1173dac3942b2772a4bc2e9c0b55c12d3cc70e24260dbd506";

    /// Copies the files of a layout folder, which has the folder `blobs/sha256` and no other.
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to.join("blobs/sha256")).unwrap();
        for folder in ["", "blobs/sha256"] {
            let entries = fs::read_dir(from.join(folder)).unwrap();
            let entries = entries.map(Result::unwrap);
            for entry in entries.filter(|entry| entry.file_type().unwrap().is_file()) {
                fs::copy(entry.path(), to.join(folder).join(entry.file_name())).unwrap();
            }
        }
    }

    #[test]
    fn a_request_needs_the_signature_that_the_operator_requires() {
        let (root, pack, _) = prepared("signature");
        let key = Path::new(SAVED).join("cosign.pub");
        copy(Path::new(SAVED), &root.join("allowed/signed"));
        let signed = format!("{}@{SAVED_DIGEST}", root.join("allowed/signed").display());
        let mut session = Session::start(&root, &["--runtime-key", key.to_str().unwrap()]);
        let before = session.served();
        let (failed, said) = session.mount(&pack, "pack");
        assert!(failed, "{said}");
        assert!(said.contains("has no valid signature"), "{said}");
        assert_eq!(session.served(), before);
        let (failed, said) = session.mount(&signed, "signed");
        assert!(!failed, "{said}");
        let with = session.served();
        assert!(
            with.contains(&"resources: content:///signed/guides/start.md".to_owned()),
            "{with:?}"
        );
    }

    #[test]
    fn a_request_past_the_limit_on_mounts_is_refused() {
        let (root, pack, fixed) = prepared("limit");
        let mut session = Session::start(&root, &["--mount", &fixed, "--max-mounts", "2"]);
        let (failed, said) = session.mount(&pack, "second");
        assert!(!failed, "{said}");
        let before = session.served();
        let (failed, said) = session.mount(&pack, "third");
        assert!(failed, "{said}");
        assert!(said.contains("the limit is 2"), "{said}");
        assert_eq!(session.served(), before);
    }

    /// The records of the audit file of this root.
    fn audit(root: &Path) -> Vec<Value> {
        let text = fs::read_to_string(root.join("audit.jsonl")).unwrap();
        let lines = text.lines().filter(|line| !line.is_empty());
        lines
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn a_mount_a_refusal_and_an_unmount_are_in_the_audit_log_without_the_source() {
        let (root, pack, fixed) = prepared("audit");
        let digest = pack.rsplit_once('@').unwrap().1.to_owned();
        let mut session = Session::start(&root, &["--mount", &fixed]);
        let (failed, said) = session.mount(&pack, "pack");
        assert!(!failed, "{said}");
        // A refusal: the domain exists.
        let (failed, said) = session.mount(&pack, "pack");
        assert!(failed, "{said}");
        // A refusal before anything is read, with a source that must stay out of every log.
        let marked = format!("{}/marked-secret@{digest}", root.join("outside").display());
        let (failed, said) = session.mount(&marked, "Marked_Secret");
        assert!(failed, "{said}");
        let (failed, said) = session.unmount("pack");
        assert!(!failed, "{said}");
        let (failed, said) = session.unmount("fixed");
        assert!(failed, "{said}");
        let log = session.log();
        let records = audit(&root);
        let told: Vec<_> = records
            .iter()
            .map(|record| {
                let word = |field: &str| record[field].as_str().unwrap_or("-").to_owned();
                [
                    word("record"),
                    word("action"),
                    word("target"),
                    word("outcome"),
                ]
                .join(" ")
            })
            .collect();
        let target = format!("domain pack {digest}");
        let fixed_digest = fixed.split(['@', ',']).nth(2).unwrap();
        assert_eq!(
            told,
            [
                format!("started mount_artifact {target} -"),
                "ended mount_artifact - ok".to_owned(),
                format!("started mount_artifact {target} -"),
                "ended mount_artifact - error".to_owned(),
                format!("started mount_artifact domain (no valid name) {digest} -"),
                "ended mount_artifact - error".to_owned(),
                format!("started unmount_artifact {target} -"),
                "ended unmount_artifact - ok".to_owned(),
                format!("started unmount_artifact domain fixed {fixed_digest} -"),
                "ended unmount_artifact - error".to_owned(),
            ]
        );
        for text in [fs::read_to_string(root.join("audit.jsonl")).unwrap(), log] {
            assert!(!text.to_lowercase().contains("marked"), "{text}");
            assert!(!text.contains(root.to_str().unwrap()), "{text}");
        }
    }

    #[test]
    fn a_client_with_a_subscription_hears_which_lists_a_mount_and_an_unmount_changed() {
        let (root, pack, _) = prepared("subscription");
        let only_prompts = layout(
            &root.join("allowed/prompts"),
            &[("prompts/summarize.md", PROMPT)],
        );
        let mut session = Session::start(&root, &[]);
        let filter =
            json!({"notifications": {"promptsListChanged": true, "resourcesListChanged": true}});
        session.send("subscriptions/listen", filter);
        // An answer to a later request shows that the subscription is open.
        session.served();
        let heard = |session: &mut Session| {
            // The notices come beside the answers, so a few more requests give them time.
            for _ in 0..20 {
                session.ask("tools/list", json!({}));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let methods = session.notices.drain(..);
            let mut methods: Vec<String> = methods
                .filter_map(|notice| notice["method"].as_str().map(str::to_owned))
                .filter(|method| method.ends_with("list_changed"))
                .collect();
            methods.sort();
            methods
        };
        assert_eq!(heard(&mut session), [""; 0]);
        let (failed, said) = session.mount(&pack, "pack");
        assert!(!failed, "{said}");
        let both = [
            "notifications/prompts/list_changed",
            "notifications/resources/list_changed",
        ];
        assert_eq!(heard(&mut session), both);
        // A refusal changes no list, so nobody hears of one.
        let (failed, said) = session.mount(&pack, "pack");
        assert!(failed, "{said}");
        assert_eq!(heard(&mut session), [""; 0]);
        let (failed, said) = session.unmount("pack");
        assert!(!failed, "{said}");
        assert_eq!(heard(&mut session), both);
        // Only the list that changed.
        let (failed, said) = session.mount(&only_prompts, "short");
        assert!(!failed, "{said}");
        assert_eq!(heard(&mut session), ["notifications/prompts/list_changed"]);
    }

    #[test]
    fn the_server_says_that_its_lists_can_change_only_with_the_switch() {
        let (root, _, fixed) = prepared("capability");
        let mut session = Session::start(&root, &["--mount", &fixed]);
        let with = session.ask("server/discover", json!({}));
        let capabilities = &with["result"]["capabilities"];
        assert_eq!(capabilities["resources"]["listChanged"], true, "{with}");
        assert_eq!(capabilities["prompts"]["listChanged"], true, "{with}");
        drop(session);
        let writing = writing(&root);
        let mut options: Vec<&str> = writing.iter().map(String::as_str).collect();
        options.extend(["--mount", &fixed]);
        let output = run("stdio", &options, &[("server/discover", json!({}))]);
        let without = &read(&output)[0];
        let capabilities = &without["result"]["capabilities"];
        assert!(
            capabilities["resources"]["listChanged"].is_null(),
            "{without}"
        );
        assert!(
            capabilities["prompts"]["listChanged"].is_null(),
            "{without}"
        );
    }

    /// Runs the program with the variable of the switch, and with a source if one is asked for. It gives
    /// the exit code, the problem, and the tools that are listed.
    fn with_the_variable(
        name: &str,
        value: &str,
        has_source: bool,
    ) -> (Option<i32>, String, Vec<String>) {
        let root = folder(name);
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        child.arg("stdio").args(writing(&root));
        if has_source {
            child.arg("--runtime-source").arg(root.join("allowed"));
        }
        let mut child = child
            .env_remove("MCPREF_MOUNT")
            .env_remove("MCPREF_MOUNTS_FILE")
            .env("MCPREF_ALLOW_RUNTIME_MOUNTS", value)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let list = r#"{"jsonrpc":"2.0","id":0,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"test","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}}}"#;
        // The program may have stopped already, which its exit code shows.
        let _ = writeln!(child.stdin.take().unwrap(), "{list}");
        let output = child.wait_with_output().unwrap();
        let listed = if output.stdout.is_empty() {
            Vec::new()
        } else {
            tools(&output)
        };
        (output.status.code(), problem(&output).0, listed)
    }

    #[test]
    fn the_variable_turns_the_switch_on_and_off() {
        let tool = "mount_artifact".to_owned();
        for yes in ["true", "1", "yes"] {
            let (code, _, listed) = with_the_variable("variable-on", yes, true);
            assert_eq!(code, Some(0), "{yes}");
            assert!(listed.contains(&tool), "{yes}: {listed:?}");
        }
        for no in ["false", "0", "no"] {
            let (code, _, listed) = with_the_variable("variable-off", no, false);
            assert_eq!(code, Some(0), "{no}");
            assert!(
                !listed.is_empty() && !listed.contains(&tool),
                "{no}: {listed:?}"
            );
        }
        // The variable alone is the switch without a source.
        let (code, kind, _) = with_the_variable("variable-alone", "true", false);
        assert_eq!((code, kind.as_str()), (Some(2), "runtime-mounts-refused"));
        // A no, with an option that needs a yes.
        let (code, kind, _) = with_the_variable("variable-no", "false", true);
        assert_eq!((code, kind.as_str()), (Some(2), "runtime-mounts-refused"));
        // A word that is neither never turns the switch on, and neither does an empty value.
        for word in ["perhaps", ""] {
            let (code, kind, listed) = with_the_variable("variable-word", word, true);
            assert_eq!((code, kind.as_str()), (Some(2), "usage-invalid"), "{word}");
            assert_eq!(listed, [""; 0]);
        }
    }
}
