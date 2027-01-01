//! A client mounts from a registry while the server runs, with a stand-in program in place of
//! skopeo. Every source here is invented.
#![cfg(unix)]

#[cfg(test)]
mod runtime_fetch {
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use mcpref_content::{File, Refused};
    use mcpref_content_oci::{
        Digest, Domains, Fetch, Kind, Limits, Make, MountRequest, Mounted, OciError, Runtime,
        Served, Sources,
    };
    use mcpref_core::{Answer, CallContext, PromptProvider};
    use rmcp::ErrorData;
    use rmcp::model::{GetPromptRequestParams, GetPromptResponse, Prompt};

    /// What a stand-in prints, and what must be in no error.
    const MARK: &str = "marked-secret-9d2c";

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

    /// The folders of one test: a layout to hand out, a folder for the fetches, and a stand-in.
    struct Scene {
        root: PathBuf,
        digest: Digest,
        domains: Arc<Domains>,
    }

    impl Scene {
        /// Makes the folders, and a stand-in that writes down how it was started, does `first`, and
        /// then hands out the layout. It counts in `overlaps` each start while another one runs.
        fn new(name: &str, first: &str) -> Self {
            let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-fetch-{name}"));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("scratch")).unwrap();
            let digest = layout(&root.join("layout"));
            let here = root.display();
            let script = format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{here}/arguments'\n\
                 echo '{MARK} on standard output'\necho '{MARK} on standard error' >&2\n\
                 mkdir '{here}/running' 2>/dev/null || echo again >> '{here}/overlaps'\n\
                 for last; do :; done\ndest=\"${{last#oci:}}\"\n\
                 while [ $# -gt 1 ]; do\n\
                 [ \"$1\" = --policy ] && cp \"$2\" '{here}/policy-seen'\n\
                 shift\ndone\n{first}\ncp -R '{here}/layout' \"$dest\"\nrmdir '{here}/running'\n"
            );
            let program = root.join("stand-in");
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            let domains = Arc::new(Domains::reporting());
            Self {
                root,
                digest,
                domains,
            }
        }

        fn fetch(&self) -> Fetch {
            Fetch::new(&["registry.example".to_owned()], self.root.join("scratch"))
                .program(self.root.join("stand-in"))
        }

        /// A fetch with a policy file of the operator.
        fn fetch_with_a_policy(&self) -> Fetch {
            let file = self.root.join("operator-policy.json");
            fs::write(&file, r#"{"default":[{"type":"reject"}]}"#).unwrap();
            self.fetch().policy(Some(file))
        }

        /// What mounts at run time from `registry.example/team`, and from whatever else is given.
        fn runtime(&self, more: &[&str]) -> Runtime {
            let mut written = vec!["registry.example/team".to_owned()];
            written.extend(more.iter().map(|text| (*text).to_owned()));
            let sources = Sources::new(&written).unwrap();
            Runtime::new(Arc::clone(&self.domains), Limits::DEFAULT, MAKERS, sources)
        }

        fn mount(&self, runtime: &Runtime, place: &str, domain: &str) -> Result<Mounted, OciError> {
            let request = MountRequest {
                source: format!("{place}@{}", self.digest),
                domain: domain.to_owned(),
                path: None,
                kind: None,
            };
            runtime.mount(&request, &|_| Ok(()))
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

        /// Expects that nothing is served and that no folder of a fetch is left.
        fn is_as_before(&self) {
            assert_eq!(self.domains.digest("pack"), None);
            assert_eq!(self.left(), [""; 0]);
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
        let text = store(b"Review the text.");
        let manifest = store(
            format!(
                r#"{{"schemaVersion":2,"layers":[{{"mediaType":"text/markdown","digest":"{text}","annotations":{{"org.opencontainers.image.title":"prompts/review.md"}}}}]}}"#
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

    fn key_file() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cosign-3.1.7/cosign.pub")
    }

    #[test]
    fn a_registry_on_both_lists_is_mounted_and_the_folder_of_the_fetch_is_removed() {
        let scene = Scene::new("good", "");
        let runtime = scene.runtime(&[]).fetch(scene.fetch_with_a_policy());
        let mounted = scene.mount(&runtime, "registry.example/team/pack", "pack");
        let mounted = mounted.unwrap();
        assert_eq!(mounted.digest, scene.digest);
        assert_eq!(mounted.counts, [1, 0, 0]);
        assert_eq!(scene.domains.digest("pack"), Some(scene.digest));
        // Without a key, skopeo follows the policy of the operator.
        assert!(scene.told("arguments").contains("operator-policy.json"));
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_registry_off_the_list_of_the_fetch_is_refused_before_skopeo_is_started() {
        let scene = Scene::new("off-registries", "");
        let fetch = scene.fetch_with_a_policy();
        let runtime = scene.runtime(&["other.example/team"]).fetch(fetch);
        let found = scene.mount(&runtime, "other.example/team/pack", "pack");
        let host = "other.example".to_owned();
        assert_eq!(found, Err(OciError::RegistryNotAllowed { host }));
        // A runtime that was given nothing to fetch with allows no registry.
        let found = scene.mount(&scene.runtime(&[]), "registry.example/team/pack", "pack");
        let host = "registry.example".to_owned();
        assert_eq!(found, Err(OciError::RegistryNotAllowed { host }));
        assert_eq!(scene.told("arguments"), "");
        scene.is_as_before();
    }

    #[test]
    fn a_registry_off_the_run_time_sources_is_refused_before_skopeo_is_started() {
        let scene = Scene::new("off-sources", "");
        let runtime = scene.runtime(&[]).fetch(scene.fetch_with_a_policy());
        for place in [
            "registry.example/other/pack",
            "registry.example/team-b/pack",
            "registry.example/teams",
        ] {
            let found = scene.mount(&runtime, place, "pack");
            assert!(
                matches!(found, Err(OciError::SourceNotAllowed { .. })),
                "{place}: {found:?}"
            );
        }
        assert_eq!(scene.told("arguments"), "");
        scene.is_as_before();
    }

    #[test]
    fn without_a_key_and_without_a_policy_nothing_is_fetched() {
        let scene = Scene::new("no-policy", "");
        let runtime = scene.runtime(&[]).fetch(scene.fetch());
        let found = scene.mount(&runtime, "registry.example/team/pack", "pack");
        assert_eq!(found, Err(OciError::NoRuntimePolicy));
        assert_eq!(scene.told("arguments"), "");
        scene.is_as_before();
    }

    #[test]
    fn with_the_key_of_the_operator_the_policy_is_written_from_that_key() {
        let scene = Scene::new("key", "");
        let key = key_file().to_string_lossy().into_owned();
        // The policy of the operator is there too, and is not used.
        let fetch = scene.fetch_with_a_policy();
        let runtime = scene.runtime(&[]).fetch(fetch).key(Some(key));
        let mounted = scene.mount(&runtime, "registry.example/team/pack", "pack");
        assert!(mounted.is_ok(), "{mounted:?}");
        assert!(!scene.told("arguments").contains("operator-policy.json"));
        let policy: serde_json::Value = serde_json::from_str(&scene.told("policy-seen")).unwrap();
        assert_eq!(policy["default"], serde_json::json!([{ "type": "reject" }]));
        let rule = &policy["transports"]["docker"]["registry.example/team/pack"][0];
        assert_eq!(rule["type"], "sigstoreSigned");
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_key_that_is_no_file_refuses_the_request_before_skopeo_is_started() {
        let scene = Scene::new("no-key", "");
        let gone = scene.root.join("no-such.pub");
        let gone = gone.to_string_lossy().into_owned();
        let fetch = scene.fetch_with_a_policy();
        let runtime = scene.runtime(&[]).fetch(fetch).key(Some(gone));
        let found = scene.mount(&runtime, "registry.example/team/pack", "pack");
        assert!(matches!(found, Err(OciError::BadKey { .. })), "{found:?}");
        assert_eq!(scene.told("arguments"), "");
        scene.is_as_before();
    }

    #[test]
    fn a_fetch_over_the_time_limit_is_stopped_and_leaves_nothing() {
        let scene = Scene::new("slow", "sleep 30");
        let fetch = scene.fetch_with_a_policy().time(Duration::from_secs(1));
        let runtime = scene.runtime(&[]).fetch(fetch);
        let started = Instant::now();
        let found = scene.mount(&runtime, "registry.example/team/pack", "pack");
        assert_eq!(found, Err(OciError::FetchTooSlow { seconds: 1 }));
        assert!(started.elapsed() < Duration::from_secs(10));
        scene.is_as_before();
    }

    #[test]
    fn a_fetch_that_fails_leaves_nothing_and_repeats_nothing_of_skopeo() {
        let scene = Scene::new("failed", "exit 3");
        let runtime = scene.runtime(&[]).fetch(scene.fetch_with_a_policy());
        let found = scene.mount(&runtime, "registry.example/team/pack", "pack");
        assert_eq!(found, Err(OciError::FetchFailed { status: Some(3) }));
        let text = found.map_or_else(|fault| fault.to_string(), |_| String::new());
        assert!(!text.contains(MARK), "{text}");
        assert!(!text.contains("registry.example"), "{text}");
        scene.is_as_before();
    }

    #[test]
    fn only_one_fetch_runs_at_a_time_and_the_others_wait_for_their_turn() {
        let scene = Scene::new("turns", "sleep 1");
        let fetch = scene.fetch_with_a_policy().time(Duration::from_secs(20));
        let runtime = scene.runtime(&[]).fetch(fetch);
        let mount = |domain: &str| scene.mount(&runtime, "registry.example/team/pack", domain);
        let found = thread::scope(|scope| {
            let calls = [
                scope.spawn(|| mount("one")),
                scope.spawn(|| mount("two")),
                scope.spawn(|| mount("three")),
            ];
            calls.map(|call| call.join().unwrap())
        });
        assert!(found.iter().all(Result::is_ok), "{found:?}");
        assert_eq!(scene.domains.len(), 3);
        // The stand-in never started while another one ran.
        assert_eq!(scene.told("overlaps"), "");
        assert_eq!(scene.told("arguments").matches("docker://").count(), 3);
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_request_that_waited_gets_only_the_rest_of_the_time_limit_for_its_fetch() {
        // The first start of the stand-in takes 2 seconds, and each later one 3 seconds. Both are
        // shorter than the limit of 4 seconds. So the second request, which waits 2 seconds for its
        // turn, is in time only if its fetch gets the whole limit again.
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("runtime-fetch-shared-limit");
        let first = format!(
            "if mkdir '{}/started' 2>/dev/null; then sleep 2; else sleep 3; fi",
            root.display()
        );
        let scene = Scene::new("shared-limit", &first);
        let fetch = scene.fetch_with_a_policy().time(Duration::from_secs(4));
        let runtime = scene.runtime(&[]).fetch(fetch);
        let mount = |domain: &str| {
            let started = Instant::now();
            let found = scene.mount(&runtime, "registry.example/team/pack", domain);
            (found, started.elapsed())
        };
        let (first, second) = thread::scope(|scope| {
            let first = scope.spawn(|| mount("one"));
            // The first request has the turn before the second one asks.
            thread::sleep(Duration::from_millis(500));
            let second = scope.spawn(|| mount("two"));
            (first.join().unwrap(), second.join().unwrap())
        });
        assert!(first.0.is_ok(), "{:?}", first.0);
        assert_eq!(second.0, Err(OciError::FetchTooSlow { seconds: 4 }));
        // It did get its turn and started skopeo, which was then stopped.
        assert_eq!(scene.told("arguments").matches("docker://").count(), 2);
        assert!(second.1 < Duration::from_secs(20), "{:?}", second.1);
        assert_eq!(scene.domains.len(), 1);
        assert_eq!(scene.domains.digest("two"), None);
        assert_eq!(scene.left(), [""; 0]);
    }

    #[test]
    fn a_source_of_the_operator_can_be_a_registry_with_a_repository() {
        let written = |text: &str| Sources::new(&[text.to_owned()]);
        let hosts = |text: &str| {
            let sources = written(text).unwrap();
            sources.registries().map(str::to_owned).collect::<Vec<_>>()
        };
        assert_eq!(hosts("registry.example/team"), ["registry.example"]);
        assert_eq!(hosts("localhost:5000/team"), ["localhost:5000"]);
        assert_eq!(hosts("/srv/packs"), [""; 0]);
        // A host alone would allow every repository of the registry, and a name alone is no registry.
        for text in [
            "registry.example",
            "registry.example/",
            "packs",
            "packs/team",
            "Registry.example/team",
        ] {
            let found = written(text);
            assert!(
                matches!(found, Err(OciError::BadRuntimeSource { .. })),
                "{text:?}: {found:?}"
            );
        }
    }
}
