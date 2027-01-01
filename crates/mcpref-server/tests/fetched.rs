//! A mount of a registry, in the program itself, with a stand-in program in place of skopeo.
#![cfg(unix)]

#[cfg(test)]
mod fetched {
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use mcpref_content_oci::Digest;
    use serde_json::{Value, json};

    /// What the stand-in prints, and what must be in no log and no error.
    const MARK: &str = "marked-secret-5b1f";

    /// The folders of one test: a layout to hand out, a folder for the fetches, and a folder with a
    /// stand-in named `skopeo`.
    struct Scene {
        root: PathBuf,
        digest: Digest,
    }

    impl Scene {
        fn new(name: &str) -> Self {
            let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fetched-{name}"));
            let _ = fs::remove_dir_all(&root);
            for folder in ["scratch", "programs", "empty"] {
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
            Self { root, digest }
        }

        fn mount(&self) -> String {
            format!(
                "type=oci,source=registry.example/team/pack@{},domain=pack",
                self.digest
            )
        }

        /// Runs the program with these options, with the stand-in first in the `PATH` or with no
        /// program in it, and asks it for its resources.
        fn run(&self, options: &[&str], has_skopeo: bool) -> Output {
            let path = if has_skopeo {
                let rest = std::env::var("PATH").unwrap_or_default();
                format!("{}:{rest}", self.root.join("programs").display())
            } else {
                self.root.join("empty").display().to_string()
            };
            let scratch = self.root.join("scratch");
            let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
                .args(["stdio", "--log-level", "debug", "--mount-scratch"])
                .arg(scratch)
                .args(options)
                .env("PATH", path)
                .env_remove("MCPREF_MOUNT")
                .env_remove("MCPREF_MOUNTS_FILE")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let list = json!({"jsonrpc": "2.0", "id": 0, "method": "resources/list", "params": {"_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            }}});
            // The program may have stopped already, which its exit code shows.
            let _ = writeln!(child.stdin.take().unwrap(), "{list}");
            child.wait_with_output().unwrap()
        }

        /// What is left in the folder for the fetches.
        fn left(&self) -> usize {
            fs::read_dir(self.root.join("scratch")).unwrap().count()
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

    #[test]
    fn a_mount_of_an_allowed_registry_is_fetched_and_served_and_nothing_of_skopeo_is_logged() {
        let scene = Scene::new("good");
        let mount = scene.mount();
        let options = ["--mount", &mount, "--mount-registry", "registry.example"];
        let output = scene.run(&options, true);
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let answers = String::from_utf8(output.stdout).unwrap();
        assert!(answers.contains("content:///pack/start.md"), "{answers}");
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(log.contains("mount_loaded"), "{log}");
        for text in [answers, log] {
            assert!(!text.contains("marked"), "{text}");
        }
        assert_eq!(scene.left(), 0);
    }

    #[test]
    fn a_mount_of_a_registry_that_is_not_allowed_stops_the_server_before_skopeo_starts() {
        let scene = Scene::new("off-list");
        let mount = scene.mount();
        for options in [
            &["--mount", &mount][..],
            &["--mount", &mount, "--mount-registry", "other.example"][..],
        ] {
            let output = scene.run(options, true);
            assert_eq!(output.status.code(), Some(2));
            assert_eq!(output.stdout, b"");
            let (kind, detail) = problem(&output);
            assert_eq!(kind, "mount-invalid");
            assert!(
                detail.contains("the registry 'registry.example' is not allowed"),
                "{detail}"
            );
        }
        assert!(!scene.root.join("arguments").exists());
    }

    #[test]
    fn a_mount_of_a_registry_with_a_key_that_is_no_file_stops_the_server_whatever_the_policy_says()
    {
        let scene = Scene::new("no-key");
        let mount = format!("{},key=/no/such/key.pub", scene.mount());
        // A policy of the operator that accepts everything does not stand in for the key.
        let policy = scene.root.join("operator-policy.json");
        fs::write(
            &policy,
            r#"{"default":[{"type":"insecureAcceptAnything"}]}"#,
        )
        .unwrap();
        let policy = policy.display().to_string();
        let options = [
            "--mount",
            &mount,
            "--mount-registry",
            "registry.example",
            "--mount-policy",
            &policy,
            "--skip-bad-content",
        ];
        let output = scene.run(&options, true);
        assert_eq!(output.status.code(), Some(4));
        assert_eq!(output.stdout, b"");
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "artifact-invalid");
        assert!(
            detail.contains("the key of a mount cannot be used"),
            "{detail}"
        );
        assert!(!scene.root.join("arguments").exists());
        assert_eq!(scene.left(), 0);
    }

    #[test]
    fn a_program_without_skopeo_says_so_and_stops() {
        let scene = Scene::new("no-skopeo");
        let mount = scene.mount();
        let options = ["--mount", &mount, "--mount-registry", "registry.example"];
        let output = scene.run(&options, false);
        assert_eq!(output.status.code(), Some(4));
        assert_eq!(output.stdout, b"");
        let (kind, detail) = problem(&output);
        assert_eq!(kind, "artifact-invalid");
        assert!(detail.contains("skopeo cannot be started"), "{detail}");
        assert_eq!(scene.left(), 0);
    }
}
