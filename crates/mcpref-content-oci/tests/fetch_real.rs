//! The fetch with the real skopeo, from a registry that runs on this computer for the test.
//!
//! It is ignored in an ordinary run, because it needs the programs `skopeo`, `cosign`, and `docker`,
//! and the image `registry:2`. The release level runs it, and there a missing program fails it:
//! `cargo test -p mcpref-content-oci --features fetch --test fetch_real -- --ignored`.
#![cfg(unix)]

#[cfg(test)]
mod fetch_real {
    use std::collections::BTreeMap;
    use std::fs;
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::thread::sleep;
    use std::time::Duration;

    use mcpref_content::{File, Refused};
    use mcpref_content_oci::{
        Digest, Domains, Fetch, Kind, Limits, Make, Mount, MountRequest, Mounts, OciError, Runtime,
        Served, Sources,
    };
    use mcpref_core::{Answer, CallContext, PromptProvider};
    use rmcp::ErrorData;
    use rmcp::model::{GetPromptRequestParams, GetPromptResponse, Prompt};

    /// Serves a prompt for each name.
    struct Named(Vec<String>);

    impl PromptProvider for Named {
        fn prompts(&self) -> Vec<Prompt> {
            let names = self.0.iter();
            names
                .map(|name| Prompt::new(name.clone(), None::<String>, None))
                .collect()
        }

        fn get(&self, _: GetPromptRequestParams, _: CallContext) -> Answer<'_, GetPromptResponse> {
            Box::pin(async { Err(ErrorData::invalid_params("not in this test", None)) })
        }

        fn values(&self, _: &str, _: &str, _: &BTreeMap<String, String>) -> Option<Vec<String>> {
            None
        }
    }

    fn prompts(_: &str, files: Vec<File>, _: &[Refused]) -> (Served, Vec<Refused>) {
        let names = files
            .into_iter()
            .map(|file| file.path.trim_end_matches(".md").to_owned());
        (
            Served::prompts(Arc::new(Named(names.collect()))),
            Vec::new(),
        )
    }

    const MAKERS: &[(Kind, Make)] = &[(Kind::Prompts, prompts)];

    /// A registry in a container, which is stopped when this goes out of scope.
    struct Registry {
        name: String,
        host: String,
    }

    impl Registry {
        fn start() -> Self {
            // A port that is free now. Nothing else on this computer is told of it.
            let port = TcpListener::bind("127.0.0.1:0")
                .and_then(|listener| listener.local_addr())
                .unwrap()
                .port();
            let name = format!("mcpref-fetch-test-{}", std::process::id());
            let host = format!("127.0.0.1:{port}");
            run(Command::new("docker").args([
                "run",
                "--detach",
                "--rm",
                "--pull",
                "never",
                "--name",
                &name,
                "--publish",
                &format!("{host}:5000"),
                "registry:2",
            ]));
            let registry = Self { name, host };
            let is_up = (0..100).any(|_| {
                sleep(Duration::from_millis(100));
                TcpStream::connect(&registry.host).is_ok()
            });
            assert!(is_up, "the registry does not listen");
            // The registry listens a moment before it answers.
            sleep(Duration::from_secs(1));
            registry
        }
    }

    impl Drop for Registry {
        fn drop(&mut self) {
            let mut stop = Command::new("docker");
            let stop = stop.args(["stop", &self.name]);
            let _ = stop.stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }

    /// Runs a program of the test itself, and fails the test unless it succeeds. What it prints is not
    /// shown, so that a run leaves nothing behind.
    fn run(command: &mut Command) {
        let program = command.get_program().to_string_lossy().into_owned();
        let status = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let is_done = status.as_ref().is_ok_and(std::process::ExitStatus::success);
        assert!(
            is_done,
            "{program} cannot be started, or failed: {status:?}"
        );
    }

    /// A layout with one file of this kind that holds this text, as a registry takes it, and the
    /// digest of its manifest.
    fn layout(folder: &Path, kind: &str, text: &str) -> Digest {
        let blobs = folder.join("blobs/sha256");
        fs::create_dir_all(&blobs).unwrap();
        let store = |bytes: &[u8]| {
            let digest = Digest::of(bytes);
            fs::write(blobs.join(digest.hex()), bytes).unwrap();
            (digest, bytes.len())
        };
        let (empty, empty_size) = store(b"{}");
        let (file, file_size) = store(text.as_bytes());
        let manifest = format!(
            r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","artifactType":"application/vnd.example.pack.v1","config":{{"mediaType":"application/vnd.oci.empty.v1+json","digest":"{empty}","size":{empty_size}}},"layers":[{{"mediaType":"text/markdown","digest":"{file}","size":{file_size},"annotations":{{"org.opencontainers.image.title":"{kind}/start.md"}}}}]}}"#
        );
        let (digest, size) = store(manifest.as_bytes());
        fs::write(
            folder.join("oci-layout"),
            r#"{"imageLayoutVersion":"1.0.0"}"#,
        )
        .unwrap();
        let index = format!(
            r#"{{"schemaVersion":2,"manifests":[{{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{digest}","size":{size}}}]}}"#
        );
        fs::write(folder.join("index.json"), index).unwrap();
        digest
    }

    /// Makes an artifact with one file of this kind, pushes it to the registry, and signs it with the
    /// private key of this name, if there is a name.
    fn pushed(root: &Path, host: &str, (kind, name): (&str, &str), signer: Option<&str>) -> Digest {
        let folder = root.join(name);
        let digest = layout(&folder, kind, &format!("The artifact {name}."));
        let from = format!("oci:{}", folder.display());
        let to = format!("docker://{host}/team/pack:{name}");
        run(Command::new("skopeo").args(["copy", "--dest-tls-verify=false", &from, &to]));
        if let Some(signer) = signer {
            let mut cosign = Command::new("cosign");
            cosign.args([
                "sign",
                "--key",
                &format!("{signer}.key"),
                "--new-bundle-format=false",
                "--use-signing-config=false",
                "--tlog-upload=false",
                "--allow-insecure-registry",
                "--allow-http-registry",
                "--yes",
                &format!("{host}/team/pack@{digest}"),
            ]);
            run(cosign.current_dir(root).env("COSIGN_PASSWORD", ""));
        }
        digest
    }

    fn mount(host: &str, digest: &Digest, key: Option<&Path>) -> Mount {
        let key = key.map_or_else(String::new, |key| format!(",key={}", key.display()));
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source={host}/team/pack@{digest},domain=pack{key}"
        ));
        mounts.check(&Limits::DEFAULT).unwrap().remove(0)
    }

    #[test]
    #[ignore = "needs skopeo, cosign, docker, and the image registry:2; the release level runs it"]
    fn the_real_skopeo_fetches_for_a_mount_with_a_key_only_what_that_key_signed() {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fetch-real");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("scratch")).unwrap();
        let registry = Registry::start();
        let host = registry.host.as_str();
        // Two key pairs that live as long as the test. The password of each is empty.
        for prefix in ["cosign", "other"] {
            let mut cosign = Command::new("cosign");
            cosign.args(["generate-key-pair", "--output-key-prefix", prefix]);
            run(cosign.current_dir(&root).env("COSIGN_PASSWORD", ""));
        }
        let signed = pushed(&root, host, ("resources", "signed"), Some("cosign"));
        let unsigned = pushed(&root, host, ("resources", "unsigned"), None);
        let by_another = pushed(&root, host, ("resources", "by-another"), Some("other"));
        let for_a_client = pushed(&root, host, ("prompts", "for-a-client"), Some("cosign"));
        let for_nobody = pushed(&root, host, ("prompts", "for-nobody"), None);
        // The registry of the test speaks HTTP. The server never says so to skopeo, so the test does.
        let program = root.join("skopeo-over-http");
        let script = "#!/bin/sh\nfirst=\"$1\"\nshift\nexec skopeo \"$first\" --src-tls-verify=false \"$@\"\n";
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        // The operator's own policy accepts everything. A mount with a key must not get it.
        let accepts = root.join("operator-policy.json");
        fs::write(
            &accepts,
            r#"{"default":[{"type":"insecureAcceptAnything"}]}"#,
        )
        .unwrap();
        let key = root.join("cosign.pub");
        let fetch = |digest: &Digest, key: Option<&Path>| {
            Fetch::new(&[host.to_owned()], root.join("scratch"))
                .program(program.clone())
                .policy(Some(accepts.clone()))
                .time(Duration::from_secs(60))
                .fetch(&mount(host, digest, key), &Limits::DEFAULT)
        };
        let left = || fs::read_dir(root.join("scratch")).unwrap().count();
        // The key of the mount signed this artifact.
        let fetched = fetch(&signed, Some(&key)).unwrap();
        let tree = Limits::DEFAULT.tree(fetched.mount()).unwrap();
        assert_eq!(tree.files[0].path, "resources/start.md");
        assert_eq!(tree.files[0].bytes, b"The artifact signed.");
        drop(fetched);
        assert_eq!(left(), 0);
        // Nobody signed this one, and another key signed that one.
        for digest in [&unsigned, &by_another] {
            let found = fetch(digest, Some(&key)).map(|_| ());
            assert!(
                matches!(found, Err(OciError::FetchFailed { .. })),
                "{found:?}"
            );
            assert_eq!(left(), 0);
        }
        // Without a key in the mount, the policy of the operator decides, and it accepts.
        let fetched = fetch(&unsigned, None).unwrap();
        let tree = Limits::DEFAULT.tree(fetched.mount()).unwrap();
        assert_eq!(tree.files[0].bytes, b"The artifact unsigned.");
        drop(fetched);

        // A client mounts while the server runs. The operator named the key for run time, and the
        // policy that accepts everything is there too.
        let domains = Arc::new(Domains::reporting());
        let sources = Sources::new(&[format!("{host}/team")]).unwrap();
        let with = Fetch::new(&[host.to_owned()], root.join("scratch"))
            .program(program)
            .policy(Some(accepts))
            .time(Duration::from_secs(60));
        let runtime = Runtime::new(Arc::clone(&domains), Limits::DEFAULT, MAKERS, sources)
            .fetch(with)
            .key(Some(key.to_string_lossy().into_owned()));
        let ask = |digest: &Digest, domain: &str| {
            let request = MountRequest {
                source: format!("{host}/team/pack@{digest}"),
                domain: domain.to_owned(),
                path: None,
                kind: None,
            };
            runtime.mount(&request, &|_| Ok(()))
        };
        let mounted = ask(&for_a_client, "signed").unwrap();
        assert_eq!(mounted.counts, [1, 0, 0]);
        assert_eq!(domains.digest("signed"), Some(for_a_client));
        // Nobody signed this one, so the client gets nothing of it.
        let found = ask(&for_nobody, "unsigned");
        assert!(
            matches!(found, Err(OciError::FetchFailed { .. })),
            "{found:?}"
        );
        assert_eq!(domains.len(), 1);
        assert_eq!(left(), 0);
    }
}
