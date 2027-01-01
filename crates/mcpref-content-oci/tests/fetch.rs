//! The fetch from a registry, with a stand-in program in place of skopeo.
#![cfg(unix)]

#[cfg(test)]
mod fetch {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use mcpref_content_oci::{Digest, Fetch, Key, Limits, Mount, Mounts, OciError};

    /// What a stand-in prints, and what must be in no error.
    const MARK: &str = "marked-secret-5b1f";

    /// The folders of one test: a layout to hand out, a folder for the fetches, and a stand-in.
    struct Scene {
        root: PathBuf,
        digest: Digest,
    }

    impl Scene {
        /// Makes the folders, and a stand-in that does this after it wrote down how it was started.
        /// In `then`, `$dest` is the folder that it was asked to write.
        fn new(name: &str, then: &str) -> Self {
            let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fetch-{name}"));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("scratch")).unwrap();
            let digest = layout(&root.join("layout"));
            let here = root.display();
            let script = format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{here}/arguments'\nenv > '{here}/environment'\n\
                 echo '{MARK} on standard output'\necho '{MARK} on standard error' >&2\n\
                 for last; do :; done\ndest=\"${{last#oci:}}\"\n\
                 while [ $# -gt 1 ]; do\n\
                 [ \"$1\" = --policy ] && cp \"$2\" '{here}/policy-seen'\n\
                 [ \"$1\" = --registries.d ] && cp -R \"$2\" '{here}/registries-seen'\n\
                 shift\ndone\n{then}\n"
            );
            let program = root.join("stand-in");
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            Self { root, digest }
        }

        /// A stand-in that hands out the layout.
        fn copying(name: &str) -> Self {
            let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fetch-{name}"));
            Self::new(
                name,
                &format!("cp -R '{}/layout' \"$dest\"", root.display()),
            )
        }

        fn fetch(&self) -> Fetch {
            Fetch::new(&["registry.example".to_owned()], self.root.join("scratch"))
                .program(self.root.join("stand-in"))
        }

        /// A mount of the layout at a registry, with more keys if they are given.
        fn mount(&self, host: &str, more: &str) -> Mount {
            let mut mounts = Mounts::default();
            mounts.text(&format!(
                "type=oci,source={host}/team/pack@{},domain=pack{more}",
                self.digest
            ));
            mounts.check(&Limits::DEFAULT).unwrap().remove(0)
        }

        /// What the stand-in wrote down, or nothing if it was never started.
        fn told(&self, file: &str) -> String {
            fs::read_to_string(self.root.join(file)).unwrap_or_default()
        }

        /// What is left in the folder for the fetches.
        fn left(&self) -> Vec<String> {
            let entries = fs::read_dir(self.root.join("scratch")).unwrap();
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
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

    #[test]
    fn a_fetch_gives_a_layout_that_is_read_as_any_other_and_then_removed() {
        let scene = Scene::copying("good");
        let mount = scene.mount("registry.example", "");
        assert_eq!(
            mount.registry.as_deref(),
            Some("registry.example/team/pack")
        );
        // A mount of a registry has no folder to read before the fetch.
        assert_eq!(
            Limits::DEFAULT.tree(&mount).map(|tree| tree.files.len()),
            Err(OciError::NotFetched)
        );
        let fetched = scene.fetch().fetch(&mount, &Limits::DEFAULT).unwrap();
        assert_eq!(fetched.mount().registry, None);
        assert_eq!(fetched.mount().domain, "pack");
        let tree = Limits::DEFAULT.tree(fetched.mount()).unwrap();
        assert_eq!(tree.files[0].path, "resources/start.md");
        assert_eq!(scene.left().len(), 1);
        drop(fetched);
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn skopeo_gets_the_reference_as_one_argument_and_no_credential() {
        let scene = Scene::copying("arguments");
        let fetch = scene
            .fetch()
            .policy(Some(PathBuf::from("/etc/policy.json")))
            .lookaside(Some(PathBuf::from("/etc/registries.d")))
            .auth_file(Some(PathBuf::from("/run/auth.json")));
        let mount = scene.mount("registry.example", "");
        fetch.fetch(&mount, &Limits::DEFAULT).unwrap();
        let told = scene.told("arguments");
        let arguments: Vec<&str> = told.lines().collect();
        let (destination, others) = arguments.split_last().unwrap();
        assert_eq!(
            others,
            [
                "copy",
                "--policy",
                "/etc/policy.json",
                "--registries.d",
                "/etc/registries.d",
                "--authfile",
                "/run/auth.json",
                "--remove-signatures",
                &format!("docker://registry.example/team/pack@{}", scene.digest),
            ]
        );
        let scratch = scene.root.join("scratch");
        assert!(
            destination.starts_with(&format!("oci:{}/fetch-", scratch.display())),
            "{destination}"
        );
        assert!(destination.ends_with("/layout"), "{destination}");
    }

    #[test]
    fn skopeo_is_never_told_to_skip_the_policy_or_to_say_more() {
        let scene = Scene::copying("policy");
        let mount = scene.mount("registry.example", "");
        scene.fetch().fetch(&mount, &Limits::DEFAULT).unwrap();
        let told = scene.told("arguments");
        for never in [
            "--insecure-policy",
            "--debug",
            "creds",
            "password",
            "token",
            "tls-verify",
        ] {
            assert!(!told.contains(never), "{never}: {told}");
        }
        assert!(told.contains("--remove-signatures"), "{told}");
    }

    #[test]
    fn skopeo_gets_an_environment_with_only_the_path_and_the_home_folder() {
        let scene = Scene::copying("environment");
        let mount = scene.mount("registry.example", "");
        scene.fetch().fetch(&mount, &Limits::DEFAULT).unwrap();
        // Cargo gives every test variables that start with `CARGO_`, so this process has some.
        assert!(std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with("CARGO_")));
        let told = scene.told("environment");
        let names: Vec<&str> = told
            .lines()
            .filter_map(|line| line.split_once('=').map(|(name, _)| name))
            .collect();
        assert!(names.contains(&"PATH"), "{names:?}");
        // The home folder is one that the server made for this fetch, and not that of the operator, where
        // skopeo would find credentials and settings that the operator did not name.
        let home = told.lines().find_map(|line| line.strip_prefix("HOME="));
        let home = home.unwrap_or_default();
        let scratch = format!("{}/fetch-", scene.root.join("scratch").display());
        assert!(
            home.starts_with(&scratch) && home.ends_with("/home"),
            "{home}"
        );
        assert_ne!(Some(home.to_owned()), std::env::var("HOME").ok());
        // The shell of the stand-in adds these itself.
        let of_the_shell = ["PWD", "SHLVL", "_", "OLDPWD"];
        for name in names {
            let is_known = matches!(name, "PATH" | "HOME") || of_the_shell.contains(&name);
            assert!(is_known, "{name}");
        }
    }

    #[test]
    fn a_registry_off_the_list_is_refused_before_skopeo_is_started() {
        let scene = Scene::copying("off-list");
        for host in [
            "other.example",
            "registry.example.other.example",
            "registry.example:5000",
        ] {
            let found = scene
                .fetch()
                .fetch(&scene.mount(host, ""), &Limits::DEFAULT);
            let fault = found.map(|_| ()).unwrap_err();
            assert_eq!(
                fault,
                OciError::RegistryNotAllowed {
                    host: host.to_owned()
                }
            );
        }
        assert_eq!(scene.told("arguments"), "");
        assert_eq!(scene.left(), [""; 0]);
    }

    /// The public key of the fixture that cosign made.
    fn key_file() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cosign-3.1.7/cosign.pub")
    }

    /// A fetch with files of the operator that accept everything, which a mount with a key must not get.
    fn with_the_files_of_the_operator(scene: &Scene) -> Fetch {
        let policy = scene.root.join("operator-policy.json");
        fs::write(
            &policy,
            r#"{"default":[{"type":"insecureAcceptAnything"}]}"#,
        )
        .unwrap();
        scene.fetch().policy(Some(policy))
    }

    #[test]
    fn a_mount_with_a_key_that_cannot_be_used_is_refused_before_skopeo_is_started() {
        let scene = Scene::copying("no-key");
        let fetch = with_the_files_of_the_operator(&scene);
        let not_a_key = scene.root.join("not-a-key.pem");
        fs::write(&not_a_key, "no key").unwrap();
        for key in [Path::new("/no/such/key.pub"), not_a_key.as_path()] {
            let mount = scene.mount("registry.example", &format!(",key={}", key.display()));
            let found = fetch.fetch(&mount, &Limits::DEFAULT).map(|_| ());
            let fault = found.unwrap_err();
            assert!(matches!(fault, OciError::BadKey { .. }), "{fault}");
        }
        assert_eq!(scene.told("arguments"), "");
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn for_a_mount_with_a_key_skopeo_gets_a_policy_that_the_server_wrote_from_the_key() {
        let scene = Scene::copying("own-policy");
        let fetch = with_the_files_of_the_operator(&scene);
        let mount = scene.mount(
            "registry.example",
            &format!(",key={}", key_file().display()),
        );
        let fetched = fetch.fetch(&mount, &Limits::DEFAULT).unwrap();
        // The policy made skopeo check the signature, and the layout holds none to check again.
        assert_eq!(fetched.mount().key, None);
        let told = scene.told("arguments");
        let arguments: Vec<&str> = told.lines().collect();
        let after = |option: &str| {
            let at = arguments.iter().position(|one| *one == option);
            at.map_or("", |at| arguments[at + 1])
        };
        // Not the file of the operator: a file in the folder of this fetch.
        let scratch = format!("{}/fetch-", scene.root.join("scratch").display());
        assert!(after("--policy").starts_with(&scratch), "{told}");
        assert!(after("--policy").ends_with("/policy.json"), "{told}");
        assert!(!told.contains("operator-policy.json"), "{told}");
        let policy: serde_json::Value = serde_json::from_str(&scene.told("policy-seen")).unwrap();
        assert_eq!(policy["default"], serde_json::json!([{ "type": "reject" }]));
        let transports = policy["transports"].as_object().unwrap();
        assert_eq!(transports.keys().collect::<Vec<_>>(), ["docker"]);
        let scopes = transports["docker"].as_object().unwrap();
        // The repository of the mount and nothing wider.
        assert_eq!(
            scopes.keys().collect::<Vec<_>>(),
            ["registry.example/team/pack"]
        );
        let rules = scopes["registry.example/team/pack"].as_array().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0]["type"], "sigstoreSigned");
        assert_eq!(
            rules[0]["signedIdentity"],
            serde_json::json!({ "type": "matchRepository" })
        );
        assert_eq!(rules[0].as_object().unwrap().len(), 3);
        // The key of the policy is the key of the mount.
        let data = STANDARD
            .decode(rules[0]["keyData"].as_str().unwrap())
            .unwrap();
        let written = Key::pem(&String::from_utf8(data).unwrap()).unwrap();
        assert_eq!(written, Key::read(&key_file()).unwrap());
        // skopeo looks for a cosign signature only when a file tells it to.
        assert!(after("--registries.d").starts_with(&scratch), "{told}");
        let lookaside =
            fs::read_to_string(scene.root.join("registries-seen/default.yaml")).unwrap();
        assert_eq!(
            lookaside,
            "default-docker:\n  use-sigstore-attachments: true\n"
        );
        drop(fetched);
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_mount_without_a_key_gets_the_policy_of_the_operator() {
        let scene = Scene::copying("operator-policy");
        let fetch = with_the_files_of_the_operator(&scene);
        let mount = scene.mount("registry.example", "");
        fetch.fetch(&mount, &Limits::DEFAULT).unwrap();
        let told = scene.told("arguments");
        assert!(told.contains("operator-policy.json"), "{told}");
        assert!(!told.contains("--registries.d"), "{told}");
    }

    #[test]
    fn a_folder_that_an_earlier_start_left_does_not_stop_a_fetch() {
        let scene = Scene::copying("left-over");
        // A server that was killed during a fetch leaves its folder. A later one can have the same process
        // number, as the first process of a container has.
        for number in 0..200 {
            let name = format!("fetch-{}-{number}", std::process::id());
            fs::create_dir(scene.root.join("scratch").join(name)).unwrap();
        }
        let mount = scene.mount("registry.example", "");
        let found = scene.fetch().fetch(&mount, &Limits::DEFAULT);
        assert_eq!(found.map(|_| ()), Ok(()));
    }

    #[test]
    fn a_fetch_that_fails_leaves_no_folder_and_repeats_nothing_that_was_printed() {
        let scene = Scene::new("fails", "mkdir -p \"$dest/blobs\"\nexit 7");
        let mount = scene.mount("registry.example", "");
        let found = scene.fetch().fetch(&mount, &Limits::DEFAULT);
        let fault = found.map(|_| ()).unwrap_err();
        assert_eq!(fault, OciError::FetchFailed { status: Some(7) });
        assert!(!fault.to_string().contains("marked"), "{fault}");
        assert!(!format!("{fault:?}").contains("marked"), "{fault:?}");
        // The stand-in was started, and what it left is gone.
        assert_ne!(scene.told("arguments"), "");
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_fetch_that_takes_too_long_is_stopped() {
        let scene = Scene::new("slow", "exec sleep 30");
        let mount = scene.mount("registry.example", "");
        let started = Instant::now();
        let fetch = scene.fetch().time(Duration::from_millis(300));
        let found = fetch.fetch(&mount, &Limits::DEFAULT);
        assert_eq!(
            found.map(|_| ()),
            Err(OciError::FetchTooSlow { seconds: 0 })
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_fetch_that_writes_too_much_is_stopped() {
        let then = "mkdir -p \"$dest/blobs/sha256\"\n\
                    dd if=/dev/zero of=\"$dest/blobs/sha256/large\" bs=1024 count=64 2>/dev/null\n\
                    exec sleep 30";
        let scene = Scene::new("large", then);
        let mount = scene.mount("registry.example", "");
        let started = Instant::now();
        let limits = Limits::new(16, 100, 1024);
        let found = scene.fetch().fetch(&mount, &limits);
        assert_eq!(
            found.map(|_| ()),
            Err(OciError::FetchTooLarge { most: 2048 })
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_program_that_cannot_be_started_is_named() {
        let scene = Scene::copying("no-program");
        let mount = scene.mount("registry.example", "");
        let fetch = scene.fetch().program(scene.root.join("missing"));
        let found = fetch.fetch(&mount, &Limits::DEFAULT);
        let fault = found.map(|_| ()).unwrap_err();
        assert_eq!(fault, OciError::NoSkopeo);
        assert!(
            fault.to_string().contains("skopeo cannot be started"),
            "{fault}"
        );
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_folder_for_the_fetches_that_cannot_be_used_is_refused() {
        let scene = Scene::copying("scratch");
        let mount = scene.mount("registry.example", "");
        for folder in ["missing", "with:colon"] {
            let fetch = Fetch::new(&["registry.example".to_owned()], scene.root.join(folder))
                .program(scene.root.join("stand-in"));
            let found = fetch.fetch(&mount, &Limits::DEFAULT);
            let fault = found.map(|_| ()).unwrap_err();
            assert!(matches!(fault, OciError::NoScratch { .. }), "{fault:?}");
        }
        assert_eq!(scene.told("arguments"), "");
    }

    #[test]
    fn what_skopeo_wrote_is_still_checked_against_the_digest_of_the_mount() {
        let scene = Scene::copying("other-digest");
        // The mount names a digest that the layout of the stand-in does not hold.
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source=registry.example/team/pack@{},domain=pack",
            Digest::of(b"another")
        ));
        let mount = mounts.check(&Limits::DEFAULT).unwrap().remove(0);
        let fetched = scene.fetch().fetch(&mount, &Limits::DEFAULT).unwrap();
        let found = Limits::DEFAULT.tree(fetched.mount());
        assert!(
            matches!(found, Err(OciError::NoManifest { .. })),
            "{:?}",
            found.map(|tree| tree.files.len())
        );
    }

    #[test]
    fn a_mount_of_a_folder_is_not_fetched() {
        let scene = Scene::copying("folder");
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source={}@{},domain=pack",
            scene.root.join("layout").display(),
            scene.digest
        ));
        let mount = mounts.check(&Limits::DEFAULT).unwrap().remove(0);
        let found = scene.fetch().fetch(&mount, &Limits::DEFAULT);
        assert_eq!(found.map(|_| ()), Err(OciError::NotARegistry));
    }

    #[test]
    fn a_source_is_a_registry_only_when_it_names_a_host_and_a_repository() {
        let digest = Digest::of(b"invented");
        let checked = |place: &str| {
            let mut mounts = Mounts::default();
            mounts.text(&format!("type=oci,source={place}@{digest},domain=pack"));
            mounts.check(&Limits::DEFAULT).map(|mut all| all.remove(0))
        };
        for good in [
            "registry.example/team/pack",
            "registry.example:5000/pack",
            "localhost/pack",
            "127.0.0.1:5000/team/my_pack.v2",
        ] {
            let mount = checked(good).unwrap();
            assert_eq!(mount.registry.as_deref(), Some(good));
            assert_eq!(mount.folder, Path::new(""));
        }
        for bad in [
            "pack",
            "team/pack",
            "registry.example",
            "registry.example/",
            "Registry.example/pack",
            "registry.example/Team/pack",
            "registry.example/team//pack",
            "registry.example/team/../pack",
            "registry.example/-pack",
            "-registry.example/pack",
            "registry.example/pack:latest",
            "registry.example/pa ck",
            "https://registry.example/pack",
        ] {
            let faults = checked(bad).unwrap_err();
            let said = faults[0].to_string();
            assert!(said.contains("is not a folder"), "{bad}: {said}");
        }
    }
}
