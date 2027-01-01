//! What a client may mount while the server runs. Every source here is invented.

#[cfg(test)]
mod runtime {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::Duration;

    use mcpref_content::{File, Refused};
    use mcpref_content_oci::{
        Digest, Domain, Domains, Kind, Limits, Make, MountRequest, Mounts, OciError, Runtime,
        Served, Sources, UnmountRequest,
    };
    use mcpref_core::{Answer, CallContext, PromptProvider};
    use rmcp::ErrorData;
    use rmcp::model::{GetPromptRequestParams, GetPromptResponse, Prompt};

    const DIGEST: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    fn sources(written: &[&str]) -> Result<Sources, OciError> {
        let written: Vec<String> = written.iter().map(|text| (*text).to_owned()).collect();
        Sources::new(&written)
    }

    #[test]
    fn a_list_without_a_source_is_refused() {
        assert_eq!(sources(&[]), Err(OciError::NoRuntimeSource));
    }

    #[test]
    fn a_source_that_would_allow_everything_is_refused() {
        for text in ["", " ", "/", "//", "\\"] {
            let found = sources(&["/srv/packs", text]);
            assert!(
                matches!(found, Err(OciError::BadRuntimeSource { .. })),
                "{text:?}: {found:?}"
            );
        }
        let found = sources(&["/srv/packs/../.."]);
        assert!(
            matches!(found, Err(OciError::BadRuntimeSource { .. })),
            "{found:?}"
        );
    }

    #[test]
    fn a_source_under_an_allowed_one_is_allowed() {
        let allowed = sources(&["/srv/packs/", "./near"]).unwrap();
        for source in [
            format!("/srv/packs@{DIGEST}"),
            format!("/srv/packs/review@{DIGEST}"),
            format!("/srv/packs/deep/review@{DIGEST}"),
            format!("./near/review@{DIGEST}"),
        ] {
            assert_eq!(allowed.allow(&source), Ok(()), "{source}");
        }
    }

    #[test]
    fn a_source_that_no_request_could_ever_match_is_refused() {
        // A request names a full path, or a path that starts with `./`. Only a program that fetches
        // takes a registry.
        let registries: &[&str] = if cfg!(feature = "fetch") {
            &[]
        } else {
            &["registry.example/team", "localhost:5000/team"]
        };
        for text in ["packs", "packs/team"].iter().chain(registries) {
            let found = sources(&["/srv/packs", text]);
            assert!(
                matches!(found, Err(OciError::BadRuntimeSource { .. })),
                "{text:?}: {found:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_backslash_is_a_part_of_a_name_where_it_separates_nothing() {
        let allowed = sources(&["/srv/packs"]).unwrap();
        // The folder `packs\x` is beside the folder `packs`, and not in it.
        for source in [
            format!("/srv/packs\\x/layout@{DIGEST}"),
            format!("/srv/packs\\@{DIGEST}"),
        ] {
            let found = allowed.allow(&source);
            assert!(
                matches!(found, Err(OciError::SourceNotAllowed { .. })),
                "{source}: {found:?}"
            );
        }
        // A backslash at the end of an allowed source stays a part of its last name.
        let allowed = sources(&["/srv/packs\\"]).unwrap();
        let found = allowed.allow(&format!("/srv/packs/review@{DIGEST}"));
        assert!(
            matches!(found, Err(OciError::SourceNotAllowed { .. })),
            "{found:?}"
        );
    }

    #[test]
    fn a_source_off_the_list_is_refused() {
        let allowed = sources(&["/srv/packs"]).unwrap();
        for source in [
            // Another folder whose name only starts as the allowed one does.
            format!("/srv/packs-other/review@{DIGEST}"),
            format!("/srv@{DIGEST}"),
            format!("/etc@{DIGEST}"),
            // A path that starts in the allowed folder and leaves it.
            format!("/srv/packs/../secret@{DIGEST}"),
            format!("/srv/packs/a/../../secret@{DIGEST}"),
            format!("/srv/packs\\..\\secret@{DIGEST}"),
            format!("srv/packs/review@{DIGEST}"),
            "/srv/packs-other".to_owned(),
            String::new(),
        ] {
            let found = allowed.allow(&source);
            assert!(
                matches!(found, Err(OciError::SourceNotAllowed { .. })),
                "{source}: {found:?}"
            );
        }
    }

    #[test]
    fn a_refusal_of_a_source_is_short_and_shows_no_control_character() {
        let allowed = sources(&["/srv/packs"]).unwrap();
        let source = format!("/elsewhere/{}@{DIGEST}", "k\u{1b}".repeat(200));
        let fault = allowed.allow(&source).unwrap_err().to_string();
        assert!(!fault.contains('\u{1b}'), "{fault}");
        assert!(fault.len() < 300, "{fault}");
    }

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

    /// Makes a prompt of each file but `bad.md`, which it refuses.
    fn prompts(kind: &str, files: Vec<File>, _: &[Refused]) -> (Served, Vec<Refused>) {
        let (bad, good): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|file| file.path == "bad.md");
        let names = good
            .iter()
            .map(|file| file.path.trim_end_matches(".md").to_owned());
        let refused = bad
            .iter()
            .map(|file| Refused::new(format!("{kind}/{}", file.path), "it is bad"));
        (
            Served::prompts(Arc::new(Named(names.collect()))),
            refused.collect(),
        )
    }

    const MAKERS: &[(Kind, Make)] = &[(Kind::Prompts, prompts)];

    /// A folder for one test, with a folder `allowed` in it.
    fn root(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("allowed")).unwrap();
        root
    }

    /// A layout in this folder with one manifest, whose layers are plain files with these paths.
    fn layout(folder: &Path, paths: &[&str]) -> Digest {
        let blobs = folder.join("blobs/sha256");
        fs::create_dir_all(&blobs).unwrap();
        let store = |bytes: &[u8]| {
            let digest = Digest::of(bytes);
            fs::write(blobs.join(digest.hex()), bytes).unwrap();
            digest
        };
        let text = store(b"text");
        let layers: Vec<String> = paths
            .iter()
            .map(|path| {
                format!(
                    r#"{{"mediaType":"text/markdown","digest":"{text}","annotations":{{"org.opencontainers.image.title":"{path}"}}}}"#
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
        manifest
    }

    /// What mounts from the folder `allowed` of this root, onto these domains.
    fn runtime(root: &Path, domains: &Arc<Domains>, limits: Limits) -> Runtime {
        let allowed = root.join("allowed").to_str().unwrap().to_owned();
        let sources = Sources::new(&[allowed]).unwrap();
        Runtime::new(Arc::clone(domains), limits, MAKERS, sources)
    }

    fn request(folder: &Path, digest: &Digest, domain: &str) -> MountRequest {
        MountRequest {
            source: format!("{}@{digest}", folder.display()),
            domain: domain.to_owned(),
            path: None,
            kind: Some("prompts".to_owned()),
        }
    }

    /// The names of the prompts that the domains serve.
    fn served(domains: &Domains) -> Vec<String> {
        let prompts = PromptProvider::prompts(domains);
        prompts.into_iter().map(|prompt| prompt.name).collect()
    }

    /// Domains with one domain of the start, named `fixed`.
    fn with_a_start_up_domain(root: &Path) -> Arc<Domains> {
        let folder = root.join("fixed");
        let digest = layout(&folder, &["first.md"]);
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source={}@{digest},domain=fixed,kind=prompts",
            folder.display()
        ));
        let mount = mounts.check(&Limits::DEFAULT).unwrap().remove(0);
        let (domain, _) = Domain::load(&mount, &Limits::DEFAULT, MAKERS).unwrap();
        let domains = Arc::new(Domains::default());
        domains.add("fixed", domain).unwrap();
        domains
    }

    /// A last check that refuses nothing.
    const ACCEPT: &dyn Fn(&Arc<Domains>) -> Result<(), OciError> = &|_| Ok(());

    #[test]
    fn a_request_adds_a_domain_and_another_removes_it() {
        let root = root("mount");
        let domains = with_a_start_up_domain(&root);
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md", "b.md"]);
        let mounted = runtime
            .mount(&request(&pack, &digest, "pack"), ACCEPT)
            .unwrap();
        assert_eq!((mounted.domain.as_str(), mounted.digest), ("pack", digest));
        assert_eq!((mounted.counts, mounted.skipped), ([2, 0, 0], 0));
        assert_eq!(served(&domains), ["fixed_first", "pack_a", "pack_b"]);
        assert_eq!(runtime.digest("pack"), Some(digest));
        let gone = UnmountRequest::new("pack");
        assert_eq!(runtime.unmount(&gone), Ok(digest));
        assert_eq!(served(&domains), ["fixed_first"]);
        assert_eq!(
            runtime.unmount(&gone),
            Err(OciError::NoSuchDomain {
                domain: "pack".to_owned()
            })
        );
    }

    #[test]
    fn a_request_removes_only_the_artifact_that_its_record_named() {
        let root = root("named");
        let domains = Arc::new(Domains::default());
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let (first, second) = (root.join("allowed/first"), root.join("allowed/second"));
        let (old, new) = (layout(&first, &["a.md"]), layout(&second, &["b.md"]));
        runtime
            .mount(&request(&first, &old, "pack"), ACCEPT)
            .unwrap();
        // The record of the change is written before the change, with the digest of that moment.
        let gone = UnmountRequest::new("pack");
        assert_eq!(runtime.named(&gone), Some(old));
        // Before the change, another request puts another artifact under the same name.
        runtime.unmount(&UnmountRequest::new("pack")).unwrap();
        runtime
            .mount(&request(&second, &new, "pack"), ACCEPT)
            .unwrap();
        assert_eq!(
            runtime.unmount(&gone),
            Err(OciError::DomainChanged {
                domain: "pack".to_owned()
            })
        );
        assert_eq!(served(&domains), ["pack_b"]);
        // The request still names what its record named, however often it is asked.
        assert_eq!(runtime.named(&gone), Some(old));
        // A request that was recorded when there was no such domain removes none that came later.
        let early = UnmountRequest::new("other");
        assert_eq!(runtime.named(&early), None);
        runtime
            .mount(&request(&first, &old, "other"), ACCEPT)
            .unwrap();
        assert!(matches!(
            runtime.unmount(&early),
            Err(OciError::DomainChanged { .. })
        ));
        // A new request names the artifact that is there now, and removes it.
        let again = UnmountRequest::new("pack");
        assert_eq!(runtime.named(&again), Some(new));
        assert_eq!(runtime.unmount(&again), Ok(new));
    }

    #[test]
    fn a_request_for_a_source_off_the_list_is_refused_and_changes_nothing() {
        let root = root("off-list");
        let domains = with_a_start_up_domain(&root);
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        // A layout that every other rule accepts, in a folder that the operator did not allow.
        let outside = root.join("outside");
        let digest = layout(&outside, &["a.md"]);
        let found = runtime.mount(&request(&outside, &digest, "pack"), ACCEPT);
        assert!(
            matches!(found, Err(OciError::SourceNotAllowed { .. })),
            "{found:?}"
        );
        let through = root.join("allowed/../outside");
        let found = runtime.mount(&request(&through, &digest, "pack"), ACCEPT);
        assert!(
            matches!(found, Err(OciError::SourceNotAllowed { .. })),
            "{found:?}"
        );
        assert_eq!(served(&domains), ["fixed_first"]);
    }

    #[test]
    fn a_request_for_a_domain_that_exists_is_refused_and_changes_nothing() {
        let root = root("taken");
        let domains = with_a_start_up_domain(&root);
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md"]);
        for domain in ["fixed", "pack"] {
            if domain == "pack" {
                runtime
                    .mount(&request(&pack, &digest, "pack"), ACCEPT)
                    .unwrap();
            }
            let before = served(&domains);
            let found = runtime.mount(&request(&pack, &digest, domain), ACCEPT);
            let taken = OciError::DomainTaken {
                domain: domain.to_owned(),
            };
            assert_eq!(found, Err(taken));
            assert_eq!(served(&domains), before);
        }
        // The domain of the start still holds what the operator gave it.
        assert_eq!(served(&domains), ["fixed_first", "pack_a"]);
    }

    #[test]
    fn a_domain_of_the_start_cannot_be_removed() {
        let root = root("start-up");
        let domains = with_a_start_up_domain(&root);
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let fixed = UnmountRequest::new("fixed");
        assert_eq!(
            runtime.unmount(&fixed),
            Err(OciError::StartUpDomain {
                domain: "fixed".to_owned()
            })
        );
        assert_eq!(served(&domains), ["fixed_first"]);
    }

    #[test]
    fn a_request_needs_the_signature_that_the_operator_requires() {
        // A layout that cosign saved, with a signature, and the public key beside it.
        let saved = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/cosign-3.1.7"
        ));
        let key = saved.join("cosign.pub").to_str().unwrap().to_owned();
        let root = root("signature");
        let domains = Arc::new(Domains::default());
        let allowed = [
            root.join("allowed").to_str().unwrap().to_owned(),
            saved.to_str().unwrap().to_owned(),
        ];
        let sources = Sources::new(&allowed).unwrap();
        let runtime =
            Runtime::new(Arc::clone(&domains), Limits::DEFAULT, MAKERS, sources).key(Some(key));
        // No signature.
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md"]);
        let found = runtime.mount(&request(&pack, &digest, "pack"), ACCEPT);
        assert!(
            matches!(found, Err(OciError::NotSigned { .. })),
            "{found:?}"
        );
        assert_eq!(served(&domains), [""; 0]);
        // A signature by the key.
        let digest: Digest =
            "sha256:ed6c036cded2bfe1173dac3942b2772a4bc2e9c0b55c12d3cc70e24260dbd506"
                .parse()
                .unwrap();
        let mounted = runtime.mount(&request(saved, &digest, "signed"), ACCEPT);
        assert_eq!(mounted.unwrap().counts, [1, 0, 0]);
    }

    #[test]
    fn a_request_keeps_to_every_rule_of_a_mount_of_the_start() {
        let root = root("rules");
        let domains = Arc::new(Domains::default());
        let runtime = runtime(&root, &domains, Limits::new(16, 2, 64 << 20));
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md"]);
        let good = request(&pack, &digest, "pack");
        let bad_mount = |request: &MountRequest, word: &str| {
            let found = runtime.mount(request, ACCEPT);
            let reason = found.unwrap_err().to_string();
            assert!(reason.contains(word), "{reason}");
        };
        // Without a digest, nobody could tell what was approved.
        let mut no_digest = good.clone();
        no_digest.source = pack.to_str().unwrap().to_owned();
        bad_mount(&no_digest, "no sha256 digest");
        let mut domain = good.clone();
        domain.domain = "Not_A_Domain".to_owned();
        bad_mount(&domain, "lower-case");
        let mut kind = good.clone();
        kind.kind = Some("tools".to_owned());
        bad_mount(&kind, "its kind is");
        let mut path = good;
        path.path = Some("../elsewhere".to_owned());
        bad_mount(&path, "'..'");
        // A digest that the layout does not name.
        let other = request(&pack, &Digest::of(b"another"), "pack");
        let found = runtime.mount(&other, ACCEPT);
        assert!(
            matches!(found, Err(OciError::NoManifest { .. })),
            "{found:?}"
        );
        // More files than the limit.
        let large = root.join("allowed/large");
        let digest = layout(&large, &["a.md", "b.md", "c.md"]);
        let found = runtime.mount(&request(&large, &digest, "large"), ACCEPT);
        assert_eq!(found.map(|_| ()), Err(OciError::TooManyFiles { most: 2 }));
        assert_eq!(served(&domains), [""; 0]);
    }

    #[test]
    fn a_registry_source_is_refused_as_a_source_off_the_list() {
        let root = root("registry");
        let domains = Arc::new(Domains::default());
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let request = MountRequest {
            source: format!("registry.example/team/pack@{}", Digest::of(b"invented")),
            domain: "pack".to_owned(),
            path: None,
            kind: None,
        };
        let found = runtime.mount(&request, ACCEPT);
        assert!(
            matches!(found, Err(OciError::SourceNotAllowed { .. })),
            "{found:?}"
        );
        assert_eq!(served(&domains), [""; 0]);
    }

    #[test]
    fn only_one_request_at_a_time_holds_an_artifact_that_is_not_served_yet() {
        let root = root("one-at-a-time");
        let domains = Arc::new(Domains::default());
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let (inside, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        // The last check has the loaded artifact in memory. It counts how many requests are there at once.
        let slow = |_: &Arc<Domains>| {
            let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(300));
            inside.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        };
        let mount = |name: &str| {
            let pack = root.join("allowed").join(name);
            let digest = layout(&pack, &["a.md"]);
            runtime
                .mount(&request(&pack, &digest, name), &slow)
                .unwrap();
        };
        thread::scope(|scope| {
            scope.spawn(|| mount("one"));
            scope.spawn(|| mount("two"));
            scope.spawn(|| mount("three"));
        });
        assert_eq!(most.load(Ordering::SeqCst), 1);
        assert_eq!(served(&domains).len(), 3);
    }

    #[test]
    fn a_request_past_the_limit_on_mounts_is_refused() {
        let root = root("count");
        let domains = with_a_start_up_domain(&root);
        let runtime = runtime(&root, &domains, Limits::new(2, 100, 64 << 20));
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md"]);
        runtime
            .mount(&request(&pack, &digest, "second"), ACCEPT)
            .unwrap();
        let found = runtime.mount(&request(&pack, &digest, "third"), ACCEPT);
        assert_eq!(
            found.map(|_| ()),
            Err(OciError::TooManyMounts { most: 2, found: 3 })
        );
        assert_eq!(served(&domains), ["fixed_first", "second_a"]);
    }

    #[test]
    fn a_request_with_content_that_cannot_be_served_is_refused_unless_the_operator_skips_it() {
        let root = root("content");
        let domains = Arc::new(Domains::default());
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md", "bad.md", ".env"]);
        let strict = runtime(&root, &domains, Limits::DEFAULT);
        let found = strict.mount(&request(&pack, &digest, "pack"), ACCEPT);
        let said = found.unwrap_err().to_string();
        assert!(said.starts_with("2 files of the artifact"), "{said}");
        assert!(
            said.contains("bad.md: it is bad") && said.contains(".env: "),
            "{said}"
        );
        assert_eq!(served(&domains), [""; 0]);
        let lenient = runtime(&root, &domains, Limits::DEFAULT).skipping(true);
        let mounted = lenient
            .mount(&request(&pack, &digest, "pack"), ACCEPT)
            .unwrap();
        assert_eq!((mounted.counts, mounted.skipped), ([2, 0, 0], 2));
        assert_eq!(served(&domains), ["pack_a"]);
    }

    #[test]
    fn the_last_check_can_refuse_the_domain_and_then_nothing_changes() {
        let root = root("last-check");
        let domains = with_a_start_up_domain(&root);
        let runtime = runtime(&root, &domains, Limits::DEFAULT);
        let pack = root.join("allowed/pack");
        let digest = layout(&pack, &["a.md"]);
        let clash = |alone: &Arc<Domains>| {
            // The check sees the new domain alone, as the server would serve it.
            assert_eq!(served(alone), ["pack_a"]);
            Err(OciError::Clash {
                what: "the prompt 'pack_a'".to_owned(),
            })
        };
        let found = runtime.mount(&request(&pack, &digest, "pack"), &clash);
        assert!(matches!(found, Err(OciError::Clash { .. })), "{found:?}");
        assert_eq!(served(&domains), ["fixed_first"]);
    }
}
