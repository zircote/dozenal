//! A mount with a key, in the program itself.

#[cfg(test)]
mod signed {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use serde_json::{Value, json};

    /// A layout that cosign saved, with a signature, and the public key beside it.
    const SAVED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../mcpref-content-oci/tests/fixtures/cosign-3.1.7"
    );
    const DIGEST: &str = "sha256:ed6c036cded2bfe1173dac3942b2772a4bc2e9c0b55c12d3cc70e24260dbd506";

    /// Runs the program with these options, and asks it for its resources.
    fn run(options: &[&str]) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mcpref-server"))
            .arg("stdio")
            .args(options)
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

    /// A copy of the saved layout in a folder for one test, with or without its signature.
    fn copy(name: &str, is_signed: bool) -> PathBuf {
        let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("signed-{name}"));
        let _ = fs::remove_dir_all(&to);
        fs::create_dir_all(to.join("blobs/sha256")).unwrap();
        for folder in ["", "blobs/sha256"] {
            let entries = fs::read_dir(Path::new(SAVED).join(folder)).unwrap();
            let entries = entries.map(Result::unwrap);
            for entry in entries.filter(|entry| entry.file_type().unwrap().is_file()) {
                fs::copy(entry.path(), to.join(folder).join(entry.file_name())).unwrap();
            }
        }
        if !is_signed {
            // The index without the entry of the signatures, as a layout that was never signed.
            let index = format!(r#"{{"schemaVersion":2,"manifests":[{{"digest":"{DIGEST}"}}]}}"#);
            fs::write(to.join("index.json"), index).unwrap();
        }
        to
    }

    fn mount(layout: &Path, key: &Path) -> String {
        format!(
            "type=oci,source={}@{DIGEST},domain=signed,key={}",
            layout.display(),
            key.display()
        )
    }

    #[test]
    fn a_mount_with_a_key_serves_an_artifact_that_the_key_signed() {
        let layout = copy("good", true);
        let output = run(&["--mount", &mount(&layout, &layout.join("cosign.pub"))]);
        assert_eq!(output.status.code(), Some(0), "{:?}", problem(&output));
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("content:///signed/guides/start.md"), "{text}");
    }

    #[test]
    fn a_mount_with_a_key_stops_the_server_without_a_signature_whatever_is_skipped() {
        let layout = copy("unsigned", false);
        let mount = mount(&layout, &layout.join("cosign.pub"));
        for more in [&[][..], &["--skip-bad-content"][..]] {
            let output = run(&[&["--mount", &mount], more].concat());
            assert_eq!(output.status.code(), Some(4), "{more:?}");
            assert_eq!(output.stdout, b"");
            let (kind, detail) = problem(&output);
            assert_eq!(kind, "artifact-invalid");
            assert!(detail.contains("has no valid signature"), "{detail}");
        }
    }

    #[test]
    fn a_mount_with_a_key_that_cannot_be_used_stops_the_server() {
        let layout = copy("no-key", true);
        let missing = layout.join("missing.pub");
        let not_a_key = layout.join("oci-layout");
        for key in [&missing, &not_a_key] {
            let output = run(&["--mount", &mount(&layout, key)]);
            assert_eq!(output.status.code(), Some(4));
            let (kind, detail) = problem(&output);
            assert_eq!(kind, "artifact-invalid");
            assert!(
                detail.contains("the key of a mount cannot be used"),
                "{detail}"
            );
        }
    }
}
