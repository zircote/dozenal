//! The program with mounts of OCI artifacts. Every layout here is invented.

#[cfg(test)]
mod mounts {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use mcpref_content_oci::Digest;
    use serde_json::Value;

    /// Runs the program with these options, and with nothing to read.
    fn run(options: &[&str]) -> Output {
        run_with(options, &[])
    }

    /// Runs the program with these options and these variables.
    fn run_with(options: &[&str], variables: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg("stdio")
            .args(options)
            .env_remove("MCPREF_MOUNT")
            .env_remove("MCPREF_MOUNTS_FILE")
            .envs(variables.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap()
    }

    /// The problem that stopped the program: the end of its type, and its detail.
    fn problem(output: &Output) -> (String, String) {
        let text = std::str::from_utf8(&output.stderr).unwrap();
        let last = text.lines().last().unwrap_or_default();
        let problem: Value = serde_json::from_str(last).unwrap();
        let kind = problem["type"].as_str().unwrap();
        let kind = kind.rsplit_once('#').unwrap().1.to_owned();
        (kind, problem["detail"].as_str().unwrap().to_owned())
    }

    /// A layout with one manifest, whose layers are plain files with these paths and contents.
    fn layout(name: &str, files: &[(&str, &str)]) -> (PathBuf, Digest) {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mounts-{name}"));
        let _ = fs::remove_dir_all(&root);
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

    #[test]
    fn one_start_names_every_mount_that_breaks_a_rule() {
        let (folder, digest) = layout("rules", &[]);
        let good = mount(&folder, &digest, "good");
        let no_digest = format!("type=oci,source={},domain=a", folder.display());
        let output = run(&[
            "--mount",
            &no_digest,
            "--mount",
            &good,
            "--mount",
            &format!("{good},colour=red"),
            "--mount",
            &format!("{good},kind=tools"),
        ]);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, b"");
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "mount-invalid");
        for fault in [
            "\n  mount 1 cannot be used: its source has no sha256 digest",
            "\n  mount 3 cannot be used: it has the unknown key 'colour'",
            "\n  mount 4 cannot be used: its kind is 'tools'",
        ] {
            assert!(detail.contains(fault), "{fault}: {detail}");
        }
        assert_eq!(detail.lines().count(), 4, "{detail}");
    }

    #[test]
    fn the_file_of_mounts_adds_its_mounts_to_those_of_the_arguments() {
        let (folder, digest) = layout("file", &[]);
        let file = folder.join("mounts.toml");
        let table = |domain: &str| {
            let source = format!("{}@{digest}", folder.display());
            format!("[[mount]]\ntype = \"oci\"\nsource = {source:?}\ndomain = \"{domain}\"\n")
        };
        fs::write(&file, format!("{}\n{}", table("two"), table("one"))).unwrap();
        let file = file.to_str().unwrap();
        let both = run(&["--mounts", file, "--mount", &mount(&folder, &digest, "one")]);
        assert_eq!(both.status.code(), Some(2));
        let (kind, detail) = problem(&both);
        assert_eq!(kind, "mount-invalid");
        assert!(
            detail.contains("mounts 1 and 3 both have the domain 'one'"),
            "{detail}"
        );
        let alone = run(&["--mounts", file]);
        assert_eq!(alone.status.code(), Some(0), "{:?}", problem(&alone));
    }

    #[test]
    fn a_file_of_mounts_that_cannot_be_read_or_used_stops_the_server() {
        let (folder, _) = layout("no-file", &[]);
        let gone = run(&["--mounts", folder.join("gone.toml").to_str().unwrap()]);
        assert_eq!(gone.status.code(), Some(2));
        let (kind, detail) = problem(&gone);
        assert_eq!(kind, "mount-invalid");
        assert!(detail.contains("cannot be read"), "{detail}");
        let file = folder.join("mounts.toml");
        fs::write(&file, "[[mount]]\ncolour = \"red\"\n").unwrap();
        let wrong = run(&["--mounts", file.to_str().unwrap()]);
        assert_eq!(wrong.status.code(), Some(2));
        let (_, detail) = problem(&wrong);
        assert!(
            detail.contains("line 2: a table or a key there is not known"),
            "{detail}"
        );
        assert!(!detail.contains("colour"), "{detail}");
    }

    #[test]
    fn an_artifact_that_its_digest_does_not_name_stops_the_server() {
        let (folder, digest) = layout("changed", &[("resources/a.md", "approved")]);
        let blob = folder
            .join("blobs/sha256")
            .join(Digest::of(b"approved").hex());
        fs::write(blob, "changed").unwrap();
        let output = run(&["--mount", &mount(&folder, &digest, "handbook")]);
        assert_eq!(output.status.code(), Some(4));
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "artifact-invalid");
        assert!(
            detail.contains("the domain 'handbook': the content has the digest"),
            "{detail}"
        );
        assert!(!detail.contains("changed"), "{detail}");
    }

    #[test]
    fn a_path_that_the_artifact_does_not_hold_stops_the_server() {
        let (folder, digest) = layout("nowhere", &[("docs/a.md", "a")]);
        let mount = format!("{},path=elsewhere", mount(&folder, &digest, "handbook"));
        let output = run(&["--mount", &mount]);
        assert_eq!(output.status.code(), Some(2));
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "mount-invalid");
        assert!(
            detail.contains("has nothing at the path 'elsewhere'"),
            "{detail}"
        );
    }

    #[test]
    fn each_limit_holds_until_an_option_raises_it() {
        let files: Vec<(String, &str)> =
            (0..3).map(|at| (format!("docs/{at}.md"), "text")).collect();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), *text))
            .collect();
        let (folder, digest) = layout("limits", &files);
        let mount = format!("{},path=docs,kind=resources", mount(&folder, &digest, "d"));
        let stopped = |options: &[&str], kind: &str, word: &str| {
            let output = run(&[&["--mount", &mount], options].concat());
            let (found, detail) = problem(&output);
            assert_eq!(found, kind, "{detail}");
            assert!(detail.contains(word), "{detail}");
        };
        stopped(
            &["--max-mount-files", "2"],
            "artifact-invalid",
            "more than 2 files",
        );
        stopped(
            &["--max-mount-bytes", "3"],
            "artifact-invalid",
            "more than 3 bytes",
        );
        stopped(&["--max-mounts", "0"], "mount-invalid", "the limit is 0");
        let started = run(&["--mount", &mount, "--max-mount-files", "3"]);
        assert_eq!(started.status.code(), Some(0), "{:?}", problem(&started));
        // Seventeen mounts are one more than the limit allows.
        let many: Vec<String> = (0..17)
            .map(|at| {
                format!(
                    "{},path=docs,kind=resources",
                    self::mount(&folder, &digest, &format!("d{at}"))
                )
            })
            .collect();
        let many: Vec<&str> = many
            .iter()
            .flat_map(|one| ["--mount", one.as_str()])
            .collect();
        let (kind, detail) = problem(&run(&many));
        assert_eq!(kind, "mount-invalid");
        assert!(
            detail.contains("17 artifacts were named, and the limit is 16"),
            "{detail}"
        );
        let raised = run(&[many.as_slice(), &["--max-mounts", "17"]].concat());
        assert_eq!(raised.status.code(), Some(0), "{:?}", problem(&raised));
    }

    /// The same two mounts in each form: as arguments, in the variable, and in the file.
    fn three_forms(folder: &Path, mounts: [&str; 2]) -> [Output; 3] {
        let file = folder.join("three.toml");
        let tables = mounts.map(|mount| {
            let pairs = mount.split(',').map(|pair| pair.split_once('=').unwrap());
            let lines: Vec<String> = pairs
                .map(|(key, value)| format!("{key} = {value:?}"))
                .collect();
            format!("[[mount]]\n{}\n", lines.join("\n"))
        });
        fs::write(&file, tables.join("\n")).unwrap();
        let file = file.to_str().unwrap();
        [
            run(&["--mount", mounts[0], "--mount", mounts[1]]),
            run_with(&[], &[("MCPREF_MOUNT", &mounts.join(";"))]),
            run_with(&[], &[("MCPREF_MOUNTS_FILE", file)]),
        ]
    }

    #[test]
    fn the_same_mounts_in_each_of_the_three_forms_are_read_the_same() {
        let (folder, digest) = layout("forms", &[("docs/a.md", "a")]);
        let good = format!(
            "{},path=docs,kind=resources",
            mount(&folder, &digest, "one")
        );
        let other = format!(
            "{},path=docs,kind=resources",
            mount(&folder, &digest, "two")
        );
        for output in three_forms(&folder, [&good, &other]) {
            assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        }
        // The second mount is read in every form, or its fault would not be found.
        let nowhere = format!("{},path=elsewhere", mount(&folder, &digest, "two"));
        let stopped = three_forms(&folder, [&good, &nowhere]).map(|output| problem(&output));
        assert_eq!(stopped[0].0, "mount-invalid");
        assert!(
            stopped[0]
                .1
                .contains("'two' has nothing at the path 'elsewhere'"),
            "{stopped:?}"
        );
        assert_eq!(stopped[0], stopped[1]);
        assert_eq!(stopped[0], stopped[2]);
        let twice = three_forms(&folder, [&good, &good]).map(|output| problem(&output));
        assert!(
            twice[0]
                .1
                .contains("mounts 1 and 2 both have the domain 'one'"),
            "{twice:?}"
        );
        assert_eq!(twice[0], twice[1]);
        assert_eq!(twice[0], twice[2]);
    }

    #[test]
    fn the_variable_is_read_only_when_the_option_is_absent() {
        let (folder, digest) = layout("wins", &[]);
        let good = mount(&folder, &digest, "good");
        let bad = [("MCPREF_MOUNT", "type=other")];
        let variable = run_with(&[], &bad);
        assert_eq!(problem(&variable).0, "mount-invalid");
        let option = run_with(&["--mount", &good], &bad);
        assert_eq!(option.status.code(), Some(0), "{:?}", problem(&option));
        // The file is added to the mounts of the variable, and an option for the file wins over its variable.
        let file = folder.join("mounts.toml");
        fs::write(&file, "[[mount]]\ntype = \"other\"\n").unwrap();
        let both = [
            ("MCPREF_MOUNT", good.as_str()),
            ("MCPREF_MOUNTS_FILE", file.to_str().unwrap()),
        ];
        assert_eq!(problem(&run_with(&[], &both)).0, "mount-invalid");
        let empty = folder.join("empty.toml");
        fs::write(&empty, "").unwrap();
        let named = run_with(&["--mounts", empty.to_str().unwrap()], &both);
        assert_eq!(named.status.code(), Some(0), "{:?}", problem(&named));
        // A variable that is set to nothing names no mount, and cannot name a file.
        let nothing = run_with(&[], &[("MCPREF_MOUNT", "")]);
        assert_eq!(nothing.status.code(), Some(0), "{:?}", problem(&nothing));
        let no_file = run_with(&[], &[("MCPREF_MOUNTS_FILE", "")]);
        assert_eq!(problem(&no_file).0, "usage-invalid");
    }

    #[test]
    fn the_help_names_each_variable_and_never_shows_its_value() {
        let variables = [
            ("MCPREF_MOUNT", "marked-value-7c1e"),
            ("MCPREF_MOUNTS_FILE", "marked-file-7c1e"),
        ];
        let output = run_with(&["--help"], &variables);
        assert_eq!(output.status.code(), Some(0));
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains("[env: MCPREF_MOUNT]"), "{help}");
        assert!(help.contains("[env: MCPREF_MOUNTS_FILE]"), "{help}");
        assert!(help.contains("[env: MCPREF_ALLOW_RUNTIME_MOUNTS"), "{help}");
        assert!(!help.contains("7c1e"), "{help}");
        assert!(help.contains("[env: MCPREF_SINGLE_INSTANCE"), "{help}");
        assert_eq!(help.matches("[env: ").count(), 4, "{help}");
    }

    #[test]
    fn a_kind_that_is_not_built_in_stops_the_server_and_is_named() {
        let all = [
            ("prompts", cfg!(feature = "prompts")),
            ("resources", cfg!(feature = "resources")),
            ("skills", cfg!(feature = "skills")),
        ];
        let (folder, digest) = layout("kinds", &[("docs/a.md", "a")]);
        for (kind, is_built) in all {
            let mount = format!(
                "{},path=docs,kind={kind}",
                mount(&folder, &digest, "handbook")
            );
            let output = run(&["--mount", &mount]);
            if is_built {
                continue;
            }
            assert_eq!(output.status.code(), Some(2));
            let (found, detail) = problem(&output);
            assert_eq!(found, "mount-invalid");
            let wanted = format!(
                "holds {kind}, and this program was built without the Cargo feature '{kind}'"
            );
            assert!(detail.contains(&wanted), "{detail}");
        }
    }

    /// The variables carry the name of the project, and not that of the template.
    #[test]
    fn the_variables_of_the_mounts_carry_the_name_of_the_project() {
        let app = mcpref_server::App::new("com.example", "trail-notes", "Notes", "1.0.0");
        let command = app.command();
        // Each transport has the options, so a set holds each name once.
        let read: std::collections::BTreeSet<String> = command
            .get_subcommands()
            .flat_map(clap::Command::get_arguments)
            .filter_map(clap::Arg::get_env)
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        let read: Vec<&str> = read.iter().map(String::as_str).collect();
        assert_eq!(
            read,
            [
                "TRAIL_NOTES_ALLOW_RUNTIME_MOUNTS",
                "TRAIL_NOTES_MOUNT",
                "TRAIL_NOTES_MOUNTS_FILE",
                "TRAIL_NOTES_SINGLE_INSTANCE"
            ]
        );
    }
}
