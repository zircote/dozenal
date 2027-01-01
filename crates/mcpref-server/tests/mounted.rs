//! What the program serves from mounts of OCI artifacts. Every layout here is invented.

#[cfg(test)]
mod mounted {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use mcpref_content_oci::Digest;
    use serde_json::{Value, json};

    const PROMPT: &str = "---\ndescription: Sums up a text\narguments:\n  - name: text\n    required: true\n    suggestions: [a letter]\n---\nSum up {{text}}.\n";
    const SKILL: &str = "---\nname: review-text\ndescription: Reviews a text\n---\nSteps\n";
    const NOTES: &str = "[files.\"guides/start.md\"]\ntitle = \"Start here\"\n\n[templates.\"guides/{topic}.md\"]\ntitle = \"A guide\"\n";

    /// A pack with one file of each kind, in the layout of a content folder.
    const PACK: [(&str, &str); 6] = [
        ("prompts/summarize.md", PROMPT),
        ("resources/guides/start.md", "Start with the guide."),
        ("resources/resources.toml", NOTES),
        ("skills/review-text/SKILL.md", SKILL),
        ("skills/review-text/references/style.md", "Short sentences."),
        ("skills/review-text/data.bin", "\u{0}\u{1}"),
    ];

    /// Runs the program with these options and variables, and sends it these requests.
    fn run(options: &[&str], variables: &[(&str, &str)], requests: &[(&str, Value)]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg("stdio")
            .args(options)
            .env_remove("MCPREF_MOUNT")
            .env_remove("MCPREF_MOUNTS_FILE")
            .envs(variables.iter().copied())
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
        let mut answers: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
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

    /// A folder for one test.
    fn folder(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mounted-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// A layout with one manifest, whose layers are plain files with these paths and contents.
    fn layout(name: &str, files: &[(&str, &str)]) -> (PathBuf, Digest) {
        let root = folder(name);
        let blobs = root.join("blobs/sha256");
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
        fs::write(root.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#);
        fs::write(root.join("index.json"), index).unwrap();
        (root, manifest)
    }

    fn mount(folder: &Path, digest: &Digest, domain: &str) -> String {
        format!(
            "type=oci,source={}@{digest},domain={domain}",
            folder.display()
        )
    }

    /// The three lists, as a client asks for them.
    fn lists() -> [(&'static str, Value); 4] {
        [
            ("resources/list", json!({})),
            ("resources/templates/list", json!({})),
            ("prompts/list", json!({})),
            ("skills/list", json!({})),
        ]
    }

    /// The URIs or the names in a list.
    fn named<'a>(answer: &'a Value, list: &str, name: &str) -> Vec<&'a str> {
        let all = answer["result"][list].as_array().unwrap().iter();
        all.map(|one| one[name].as_str().unwrap()).collect()
    }

    #[test]
    fn every_uri_and_every_name_of_a_mount_carries_its_domain() {
        let (pack, digest) = layout("pack", &PACK);
        let output = run(
            &["--mount", &mount(&pack, &digest, "handbook")],
            &[],
            &lists(),
        );
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = read(&output);
        assert_eq!(
            named(&answers[0], "resources", "uri"),
            [
                "content:///handbook/guides/start.md",
                "skill://handbook/review-text/SKILL.md"
            ]
        );
        assert_eq!(answers[0]["result"]["resources"][0]["title"], "Start here");
        assert_eq!(
            named(&answers[1], "resourceTemplates", "uriTemplate"),
            ["content:///handbook/guides/{topic}.md"]
        );
        assert_eq!(
            named(&answers[2], "prompts", "name"),
            ["handbook_summarize"]
        );
        assert_eq!(
            named(&answers[3], "skills", "uri"),
            ["skill://handbook/review-text/SKILL.md"]
        );
        let skill = &answers[3]["result"]["skills"][0];
        assert_eq!(skill["frontmatter"]["name"], "review-text");
        let files = skill["resources"].as_array().unwrap().iter();
        let files: Vec<_> = files.map(|file| file["uri"].as_str().unwrap()).collect();
        assert_eq!(
            files,
            [
                "skill://handbook/review-text/SKILL.md",
                "skill://handbook/review-text/data.bin",
                "skill://handbook/review-text/references/style.md"
            ]
        );
    }

    #[test]
    fn what_a_mount_lists_can_be_read() {
        let (pack, digest) = layout("read", &PACK);
        let requests = [
            (
                "resources/read",
                json!({"uri": "content:///handbook/guides/start.md"}),
            ),
            (
                "resources/read",
                json!({"uri": "skill://handbook/review-text/references/style.md"}),
            ),
            (
                "prompts/get",
                json!({"name": "handbook_summarize", "arguments": {"text": "a letter"}}),
            ),
            (
                "skills/get",
                json!({"uri": "skill://handbook/review-text/SKILL.md"}),
            ),
            (
                "resources/directory/read",
                json!({"uri": "skill://handbook/review-text"}),
            ),
            (
                "resources/read",
                json!({"uri": "content:///guides/start.md"}),
            ),
            (
                "prompts/get",
                json!({"name": "summarize", "arguments": {"text": "a letter"}}),
            ),
            (
                "prompts/get",
                json!({"name": "other_summarize", "arguments": {"text": "a letter"}}),
            ),
            (
                "prompts/get",
                json!({"name": "handbook_other", "arguments": {}}),
            ),
        ];
        let output = run(
            &["--mount", &mount(&pack, &digest, "handbook")],
            &[],
            &requests,
        );
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = read(&output);
        assert_eq!(
            answers[0]["result"]["contents"][0]["text"],
            "Start with the guide."
        );
        assert_eq!(
            answers[1]["result"]["contents"][0]["text"],
            "Short sentences."
        );
        assert_eq!(
            answers[2]["result"]["messages"][0]["content"]["text"],
            "Sum up a letter."
        );
        assert_eq!(
            answers[3]["result"]["skill"]["frontmatter"]["name"],
            "review-text"
        );
        let inside = named(&answers[4], "resources", "uri");
        assert!(
            inside.contains(&"skill://handbook/review-text/references"),
            "{inside:?}"
        );
        // Without the domain, or under another one, there is nothing.
        for answer in &answers[5..] {
            assert!(answer["error"].is_object(), "{answer}");
        }
    }

    #[test]
    fn two_domains_serve_the_same_artifact_side_by_side() {
        let (pack, digest) = layout("two", &PACK);
        let docs = format!(
            "{},path=resources/guides,kind=resources",
            mount(&pack, &digest, "docs")
        );
        let options = [
            "--mount",
            &mount(&pack, &digest, "handbook"),
            "--mount",
            &docs,
        ];
        let output = run(&options, &[], &lists());
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = read(&output);
        assert_eq!(
            named(&answers[0], "resources", "uri"),
            [
                "content:///docs/start.md",
                "content:///handbook/guides/start.md",
                "skill://handbook/review-text/SKILL.md"
            ]
        );
        // Two domains may each have a skill and a prompt of one name.
        let skills = format!(
            "{},path=skills,kind=skills",
            mount(&pack, &digest, "second")
        );
        let prompts = format!(
            "{},path=prompts,kind=prompts",
            mount(&pack, &digest, "third")
        );
        let options = [
            options.as_slice(),
            &["--mount", &skills, "--mount", &prompts],
        ]
        .concat();
        let output = run(&options, &[], &lists());
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = read(&output);
        assert_eq!(
            named(&answers[3], "skills", "uri"),
            [
                "skill://handbook/review-text/SKILL.md",
                "skill://second/review-text/SKILL.md"
            ]
        );
        assert_eq!(
            named(&answers[2], "prompts", "name"),
            ["handbook_summarize", "third_summarize"]
        );
    }

    #[test]
    fn the_same_mounts_in_each_of_the_three_forms_serve_the_same() {
        let (pack, digest) = layout("forms", &PACK);
        let first = format!(
            "{},path=resources,kind=resources",
            mount(&pack, &digest, "zeta")
        );
        let second = mount(&pack, &digest, "alpha");
        let file = pack.join("mounts.toml");
        let table = |mount: &str| {
            let pairs = mount.split(',').map(|pair| pair.split_once('=').unwrap());
            let lines: Vec<String> = pairs
                .map(|(key, value)| format!("{key} = {value:?}"))
                .collect();
            format!("[[mount]]\n{}\n", lines.join("\n"))
        };
        // The file names them in the other order, which must not change the lists.
        fs::write(&file, format!("{}\n{}", table(&second), table(&first))).unwrap();
        let served = |options: &[&str], variables: &[(&str, &str)]| {
            let output = run(options, variables, &lists());
            assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
            let answers = read(&output);
            let results: Vec<Value> = answers
                .iter()
                .map(|answer| answer["result"].clone())
                .collect();
            results
        };
        let arguments = served(&["--mount", &first, "--mount", &second], &[]);
        let variable = served(&[], &[("MCPREF_MOUNT", &format!("{first};{second}"))]);
        let from_file = served(&[], &[("MCPREF_MOUNTS_FILE", file.to_str().unwrap())]);
        assert_eq!(arguments[0]["resources"].as_array().unwrap().len(), 3);
        assert_eq!(arguments[2]["prompts"].as_array().unwrap().len(), 1);
        assert_eq!(arguments, variable);
        assert_eq!(arguments, from_file);
    }

    #[test]
    fn a_name_that_the_content_folder_also_gives_stops_the_server() {
        let (pack, digest) = layout("clash", &PACK);
        let mounted = mount(&pack, &digest, "handbook");
        let stopped = |name: &str, file: (&str, &str), what: &str| {
            let content = folder(name);
            let path = content.join(file.0);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file.1).unwrap();
            let content = content.to_str().unwrap();
            let output = run(&["--content", content, "--mount", &mounted], &[], &[]);
            assert_eq!(output.status.code(), Some(2));
            assert_eq!(output.stdout, b"");
            let (kind, detail) = problem(&output);
            assert_eq!(kind, "content-clash", "{detail}");
            assert!(detail.contains(what), "{detail}");
            // Each source alone is served.
            let alone = run(&["--content", content], &[], &[]);
            assert_eq!(alone.status.code(), Some(0), "{:?}", problem(&alone));
        };
        stopped(
            "clash-resource",
            ("resources/handbook/guides/start.md", "another guide"),
            "the resource 'content:///handbook/guides/start.md'",
        );
        stopped(
            "clash-prompt",
            ("prompts/handbook_summarize.md", PROMPT),
            "the prompt 'handbook_summarize'",
        );
        stopped(
            "clash-skill",
            ("skills/handbook/review-text/SKILL.md", SKILL),
            "'skill://handbook/review-text/SKILL.md'",
        );
        let alone = run(&["--mount", &mounted], &[], &[]);
        assert_eq!(alone.status.code(), Some(0), "{:?}", problem(&alone));
    }

    #[test]
    fn a_mount_and_the_content_folder_are_served_together() {
        let (pack, digest) = layout("together", &PACK);
        let content = folder("together-content");
        fs::create_dir_all(content.join("resources/guides")).unwrap();
        fs::write(
            content.join("resources/guides/start.md"),
            "the folder's guide",
        )
        .unwrap();
        fs::create_dir_all(content.join("prompts")).unwrap();
        fs::write(content.join("prompts/summarize.md"), PROMPT).unwrap();
        let options = [
            "--content",
            content.to_str().unwrap(),
            "--mount",
            &mount(&pack, &digest, "handbook"),
        ];
        let output = run(&options, &[], &lists());
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = read(&output);
        let resources = named(&answers[0], "resources", "uri");
        assert!(
            resources.contains(&"content:///guides/start.md"),
            "{resources:?}"
        );
        assert!(
            resources.contains(&"content:///handbook/guides/start.md"),
            "{resources:?}"
        );
        let prompts = named(&answers[2], "prompts", "name");
        assert!(
            prompts.contains(&"summarize") && prompts.contains(&"handbook_summarize"),
            "{prompts:?}"
        );
    }

    #[test]
    fn content_of_a_mount_that_cannot_be_served_stops_the_server() {
        let files = [
            ("resources/good.md", "good"),
            ("resources/.env", "hidden"),
            ("prompts/broken.md", "no header"),
            ("skills/review-text/SKILL.md", SKILL),
            ("skills/review-text/.git", "hidden"),
            ("skills/SKILL.md", SKILL),
            ("notes/a.md", "another folder"),
        ];
        let (pack, digest) = layout("bad", &files);
        let mounted = format!("{},path=/", mount(&pack, &digest, "handbook"));
        let output = run(&["--mount", &mounted], &[], &[]);
        assert_eq!(output.status.code(), Some(4));
        assert_eq!(output.stdout, b"");
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "content-invalid");
        for path in [
            "resources/.env",
            "prompts/broken.md",
            "skills/review-text/.git",
            "skills/review-text/SKILL.md",
            "skills/SKILL.md",
            "notes",
        ] {
            let line = format!("\n  mount 'handbook': {path}: ");
            assert_eq!(detail.matches(&line).count(), 1, "{path}: {detail}");
        }
        assert_eq!(detail.lines().count(), 7, "{detail}");
        assert!(!detail.contains("hidden\n"), "{detail}");
    }

    /// A pack with a file of each fault, next to a good one of each kind.
    const FAULTY: [(&str, &str); 9] = [
        ("resources/good.md", "good"),
        ("resources/.env", "hidden"),
        ("prompts/summarize.md", PROMPT),
        ("prompts/broken.md", "no header"),
        ("skills/review-text/SKILL.md", SKILL),
        ("skills/review-text/.git", "hidden"),
        (
            "skills/other-text/SKILL.md",
            "---\nname: other-text\ndescription: Another\n---\nSteps\n",
        ),
        ("skills/SKILL.md", SKILL),
        ("notes/a.md", "another folder"),
    ];

    /// The events in the log, without the problem at its end.
    fn events(output: &Output) -> Vec<Value> {
        let text = std::str::from_utf8(&output.stderr).unwrap();
        let lines = text
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok());
        lines.filter(|line| line["event"].is_string()).collect()
    }

    #[test]
    fn an_option_starts_the_server_without_the_bad_content_of_a_mount() {
        let (pack, digest) = layout("skipped", &FAULTY);
        let mounted = mount(&pack, &digest, "handbook");
        // The option needs no content folder when a mount is named.
        let output = run(&["--mount", &mounted, "--skip-bad-content"], &[], &lists());
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = read(&output);
        assert_eq!(
            named(&answers[0], "resources", "uri"),
            [
                "content:///handbook/good.md",
                "skill://handbook/other-text/SKILL.md"
            ]
        );
        assert_eq!(
            named(&answers[2], "prompts", "name"),
            ["handbook_summarize"]
        );
        // A skill that lost a file is not served at all.
        assert_eq!(
            named(&answers[3], "skills", "uri"),
            ["skill://handbook/other-text/SKILL.md"]
        );
        let events = events(&output);
        let skipped: Vec<_> = events
            .iter()
            .filter(|e| e["event"] == "content_skipped")
            .collect();
        assert_eq!(skipped.len(), 1, "{events:?}");
        assert_eq!(
            (&skipped[0]["subject"], &skipped[0]["count"]),
            (&json!("mounts"), &json!(6))
        );
        assert_eq!(skipped[0]["level"], "warn");
        // The variable names a mount as well as the option does.
        let variable = run(&["--skip-bad-content"], &[("MCPREF_MOUNT", &mounted)], &[]);
        assert_eq!(variable.status.code(), Some(0), "{:?}", problem(&variable));
        // Without a folder and without a mount, there is nothing to pass over.
        let alone = run(&["--skip-bad-content"], &[], &[]);
        assert_eq!(alone.status.code(), Some(2));
        assert_eq!(problem(&alone).0, "usage-invalid");
    }

    /// One entry of a tar archive with this exact name: a file with this text, or a symbolic link
    /// without one.
    fn entry(name: &str, text: Option<&str>) -> Vec<u8> {
        let text = text.map(str::as_bytes);
        let mut block = vec![0_u8; 512];
        let mut put = |at: usize, bytes: &[u8]| block[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, name.as_bytes());
        put(100, b"0000644\0");
        put(108, b"0000000\0");
        put(116, b"0000000\0");
        put(
            124,
            format!("{:011o}\0", text.map_or(0, <[u8]>::len)).as_bytes(),
        );
        put(136, b"00000000000\0");
        put(148, b"        ");
        put(156, if text.is_some() { b"0" } else { b"2" });
        if text.is_none() {
            put(157, b"elsewhere");
        }
        put(257, b"ustar\x0000");
        let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
        block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let text = text.unwrap_or_default();
        block.extend_from_slice(text);
        block.resize(512 + text.len().div_ceil(512) * 512, 0);
        block
    }

    /// A layout with one manifest and one tar layer with these entries, in which each name is
    /// written exactly as it is given. An entry without a text is a symbolic link.
    fn packed(name: &str, entries: &[(&str, Option<&str>)]) -> (PathBuf, Digest) {
        let root = folder(name);
        let blobs = root.join("blobs/sha256");
        fs::create_dir_all(&blobs).unwrap();
        let store = |bytes: &[u8]| {
            let digest = Digest::of(bytes);
            fs::write(blobs.join(digest.hex()), bytes).unwrap();
            digest
        };
        let mut layer: Vec<u8> = Vec::new();
        for (name, text) in entries {
            layer.extend(entry(name, *text));
        }
        layer.resize(layer.len() + 1024, 0);
        let layer = store(&layer);
        let manifest = store(
            format!(
                r#"{{"schemaVersion":2,"layers":[{{"mediaType":"application/vnd.oci.image.layer.v1.tar","digest":"{layer}"}}]}}"#
            )
            .as_bytes(),
        );
        fs::write(root.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#);
        fs::write(root.join("index.json"), index).unwrap();
        (root, manifest)
    }

    const OTHER: &str = "---\nname: other-text\ndescription: Another\n---\nSteps\n";

    /// What `tar -cf layer.tar -C content .` writes: every name starts with `./`. One skill holds
    /// a symbolic link, which is written in the way that `written` gives.
    fn dotted(name: &str, written: &str) -> (PathBuf, Digest) {
        packed(
            name,
            &[
                ("./skills/review-text/SKILL.md", Some(SKILL)),
                (written, None),
                ("./skills/other-text/SKILL.md", Some(OTHER)),
            ],
        )
    }

    /// A skill is served whole, or not at all, however the archive writes the name of the file
    /// that it lost, and whatever the mount says of its path and its kind.
    #[test]
    fn a_skill_that_lost_a_file_is_not_served_however_the_archive_writes_its_name() {
        let names = [
            "./skills/review-text/checklist.md",
            "skills//review-text/checklist.md",
            "./skills/./review-text//checklist.md",
        ];
        for (at, written) in names.into_iter().enumerate() {
            let (pack, digest) = dotted(&format!("dotted-{at}"), written);
            let whole = mount(&pack, &digest, "handbook");
            for mounted in [whole.clone(), format!("{whole},path=skills,kind=skills")] {
                let stopped = run(&["--mount", &mounted], &[], &[]);
                assert_eq!(stopped.status.code(), Some(4), "{written} {mounted}");
                let (kind, detail) = problem(&stopped);
                assert_eq!(kind, "content-invalid");
                let line =
                    "\n  mount 'handbook': skills/review-text/checklist.md: it is a symbolic link";
                assert_eq!(detail.matches(line).count(), 1, "{written}: {detail}");
                let skipped = run(&["--mount", &mounted, "--skip-bad-content"], &[], &lists());
                assert_eq!(skipped.status.code(), Some(0), "{:?}", problem(&skipped));
                assert_eq!(
                    named(&read(&skipped)[3], "skills", "uri"),
                    ["skill://handbook/other-text/SKILL.md"],
                    "{written} {mounted}"
                );
            }
        }
    }

    #[test]
    fn a_path_under_which_every_file_is_refused_names_the_files_and_not_the_path() {
        let (pack, digest) = packed("dotted-all", &[("./skills/review-text/link.md", None)]);
        let mounted = format!(
            "{},path=skills,kind=skills",
            mount(&pack, &digest, "handbook")
        );
        let stopped = run(&["--mount", &mounted], &[], &[]);
        assert_eq!(stopped.status.code(), Some(4));
        let (kind, detail) = problem(&stopped);
        assert_eq!(kind, "content-invalid");
        assert!(detail.contains("skills/review-text/link.md"), "{detail}");
    }

    /// Nobody can say which folder a file is in whose path leaves the artifact, so no skill of the
    /// mount is served without it.
    #[test]
    fn a_file_that_leaves_the_artifact_stops_the_server_and_no_skill_is_served_without_it() {
        for (at, written) in ["./skills/review-text/../x.md", "/skills/x.md"]
            .into_iter()
            .enumerate()
        {
            let (pack, digest) = packed(
                &format!("leaves-{at}"),
                &[
                    ("./skills/review-text/SKILL.md", Some(SKILL)),
                    (written, Some("outside")),
                ],
            );
            let mounted = format!(
                "{},path=skills,kind=skills",
                mount(&pack, &digest, "handbook")
            );
            let stopped = run(&["--mount", &mounted], &[], &[]);
            assert_eq!(stopped.status.code(), Some(4), "{written}");
            let (kind, detail) = problem(&stopped);
            assert_eq!(kind, "content-invalid");
            assert!(detail.contains("x.md: its path "), "{detail}");
            let skipped = run(&["--mount", &mounted, "--skip-bad-content"], &[], &lists());
            assert_eq!(skipped.status.code(), Some(0), "{:?}", problem(&skipped));
            assert_eq!(
                named(&read(&skipped)[3], "skills", "uri"),
                [""; 0],
                "{written}"
            );
        }
    }

    #[test]
    fn the_option_does_not_excuse_a_wrong_digest_a_wrong_manifest_or_a_wrong_mount() {
        let (pack, digest) = layout("not-excused", &FAULTY);
        let stopped = |mounted: &str, code: i32, kind: &str| {
            let output = run(&["--mount", mounted, "--skip-bad-content"], &[], &[]);
            assert_eq!(output.status.code(), Some(code));
            assert_eq!(output.stdout, b"");
            assert_eq!(problem(&output).0, kind, "{:?}", problem(&output));
        };
        stopped(
            &format!("{},path=elsewhere", mount(&pack, &digest, "a")),
            2,
            "mount-invalid",
        );
        stopped(
            &mount(&pack, &Digest::of(b"another manifest"), "a"),
            4,
            "artifact-invalid",
        );
        // A manifest that is not what OCI describes.
        let broken = Digest::of(b"{}");
        fs::write(pack.join("blobs/sha256").join(broken.hex()), "{}").unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{broken}"}}]}}"#);
        fs::write(pack.join("index.json"), index).unwrap();
        stopped(&mount(&pack, &broken, "a"), 4, "artifact-invalid");
        // A blob with changed bytes under its old digest.
        let (changed, digest) = layout("not-excused-changed", &FAULTY);
        let blob = changed.join("blobs/sha256").join(Digest::of(b"good").hex());
        fs::write(blob, "changed").unwrap();
        stopped(&mount(&changed, &digest, "a"), 4, "artifact-invalid");
    }

    #[test]
    fn one_start_names_the_bad_files_of_the_folder_and_of_every_mount() {
        let (pack, digest) = layout(
            "all-bad",
            &[("resources/.env", "hidden"), ("resources/a.md", "a")],
        );
        let (other, other_digest) = layout("all-bad-other", &[("prompts/broken.md", "no header")]);
        let content = folder("all-bad-content");
        fs::create_dir_all(content.join("resources")).unwrap();
        fs::write(content.join("resources/.hidden"), "hidden").unwrap();
        let first = mount(&pack, &digest, "first");
        let second = mount(&other, &other_digest, "second");
        let mounts = ["--mount", &first, "--mount", &second];
        let both = run(
            &[&["--content", content.to_str().unwrap()], mounts.as_slice()].concat(),
            &[],
            &[],
        );
        assert_eq!(both.status.code(), Some(4));
        let (kind, detail) = problem(&both);
        assert_eq!(kind, "content-invalid");
        for line in [
            "\n  resources/.hidden: ",
            "\n  mount 'first': resources/.env: ",
            "\n  mount 'second': prompts/broken.md: ",
        ] {
            assert!(detail.contains(line), "{line}: {detail}");
        }
        assert_eq!(detail.lines().count(), 4, "{detail}");
        let only_mounts = run(&mounts, &[], &[]);
        let (kind, detail) = problem(&only_mounts);
        assert_eq!(kind, "content-invalid");
        assert!(
            detail.starts_with("cannot serve all of the content of the mounts:"),
            "{detail}"
        );
        assert_eq!(detail.lines().count(), 3, "{detail}");
    }

    #[test]
    fn the_log_of_a_load_names_the_domain_the_digest_and_the_counts_and_holds_no_content() {
        const MARK: &str = "marked-51d2";
        let prompt = PROMPT.replace("Sum up", MARK);
        let files = [
            ("resources/marked-51d2-name.md", MARK),
            ("resources/second.md", MARK),
            ("prompts/summarize.md", prompt.as_str()),
            ("skills/review-text/SKILL.md", SKILL),
            ("skills/review-text/marked-51d2.md", MARK),
            ("resources/.env", MARK),
        ];
        let (pack, digest) = layout("logged", &files);
        let handbook = mount(&pack, &digest, "handbook");
        let docs = format!(
            "{},path=resources,kind=resources",
            mount(&pack, &digest, "docs")
        );
        let options = [
            "--mount",
            &handbook,
            "--mount",
            &docs,
            "--skip-bad-content",
            "--log-level",
            "debug",
        ];
        let variables = [("MCPREF_UNUSED", MARK), ("HOME", "/marked-51d2-home")];
        let requests = [
            (
                "resources/read",
                json!({"uri": "content:///handbook/second.md"}),
            ),
            (
                "prompts/get",
                json!({"name": "handbook_summarize", "arguments": {"text": MARK}}),
            ),
        ];
        let output = run(&options, &variables, &requests);
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        assert!(String::from_utf8_lossy(&output.stdout).contains(MARK));
        let events = events(&output);
        let loaded: Vec<_> = events
            .iter()
            .filter(|e| e["event"] == "mount_loaded")
            .collect();
        assert_eq!(loaded.len(), 2, "{events:?}");
        let expected = |domain: &str, prompts: u64, resources: u64, skills: u64| {
            json!({
                "event": "mount_loaded", "level": "info", "domain": domain, "digest": digest.to_string(),
                "prompts": prompts, "resources": resources, "skills": skills,
            })
        };
        let without_time = |event: &Value| {
            let mut event = event.clone();
            assert!(event.as_object_mut().unwrap().remove("at").is_some());
            event
        };
        assert_eq!(without_time(loaded[0]), expected("handbook", 1, 2, 2));
        assert_eq!(without_time(loaded[1]), expected("docs", 0, 2, 0));
        // Not a word of a file, of its name, or of a variable.
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(!log.contains("51d2"), "{log}");
        assert!(
            !log.contains("second.md") && !log.contains(pack.to_str().unwrap()),
            "{log}"
        );
    }

    #[test]
    fn a_start_that_fails_logs_no_load() {
        let (pack, digest) = layout("no-load", &[("resources/.env", "hidden")]);
        let output = run(&["--mount", &mount(&pack, &digest, "handbook")], &[], &[]);
        assert_eq!(output.status.code(), Some(4));
        let events = events(&output);
        assert!(
            events.iter().all(|event| event["event"] != "mount_loaded"),
            "{events:?}"
        );
    }
}
