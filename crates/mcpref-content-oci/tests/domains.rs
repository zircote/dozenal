//! The one provider for every domain. Every layout here is invented.

#[cfg(test)]
mod domains {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use mcpref_content::{File, Refused};
    use mcpref_content_oci::{
        Digest, Domain, Domains, Kind, Limits, Make, Mount, Mounts, OciError, Served,
    };
    use mcpref_core::{Answer, CallContext, PromptProvider, ResourceProvider, SkillProvider};
    use rmcp::ErrorData;
    use rmcp::model::{GetPromptRequestParams, GetPromptResponse, Prompt};

    /// Prompts with these names, each with an argument `topic`.
    struct Named(Vec<String>);

    impl PromptProvider for Named {
        fn prompts(&self) -> Vec<Prompt> {
            let prompts = self.0.iter();
            prompts
                .map(|name| Prompt::new(name, None::<String>, None))
                .collect()
        }

        fn get(&self, _: GetPromptRequestParams, _: CallContext) -> Answer<'_, GetPromptResponse> {
            Box::pin(async { Err(ErrorData::invalid_params("not in this test", None)) })
        }

        fn values(
            &self,
            prompt: &str,
            argument: &str,
            _: &BTreeMap<String, String>,
        ) -> Option<Vec<String>> {
            (argument == "topic").then(|| vec![format!("about {prompt}")])
        }
    }

    /// Makes a prompt of each file but `bad.md`, which it refuses.
    fn prompts(kind: &str, files: Vec<File>, lost: &[Refused]) -> (Served, Vec<Refused>) {
        assert_eq!(kind, "");
        assert!(
            lost.iter().all(|file| file.path.starts_with('/')),
            "{lost:?}"
        );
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

    /// A layout with one manifest, whose layers are plain files with these paths.
    fn layout(name: &str, paths: &[&str]) -> (PathBuf, Digest) {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&root);
        let blobs = root.join("blobs/sha256");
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
        fs::write(root.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#);
        fs::write(root.join("index.json"), index).unwrap();
        (root, manifest)
    }

    fn mount(folder: &Path, digest: &Digest, domain: &str, more: &str) -> Mount {
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source={}@{digest},domain={domain}{more}",
            folder.display()
        ));
        mounts.check(&Limits::DEFAULT).unwrap().remove(0)
    }

    #[test]
    fn a_domain_is_loaded_through_the_tree_of_its_mount() {
        let (folder, digest) = layout(
            "domain-load",
            &[
                "pack/prompts/a.md",
                "pack/prompts/bad.md",
                "pack/prompts/.env",
            ],
        );
        let mount = mount(&folder, &digest, "handbook", ",path=pack");
        let (domain, refused) = Domain::load(&mount, &Limits::DEFAULT, MAKERS).unwrap();
        assert_eq!(domain.digest(), digest);
        assert_eq!(domain.count(Kind::Prompts), 2);
        assert_eq!(domain.count(Kind::Skills), 0);
        // Each refusal has its path in the artifact, whoever refused it.
        let refused: Vec<_> = refused
            .iter()
            .map(|file| (file.path.as_str(), file.reason.as_str()))
            .collect();
        assert_eq!(refused.len(), 2);
        assert_eq!(refused[0].0, "pack/prompts/.env");
        assert_eq!(refused[1], ("pack/prompts/bad.md", "it is bad"));
        // What the tree refuses, the domain refuses.
        let small = Limits::new(16, 1, 64 << 20);
        let found = Domain::load(&mount, &small, MAKERS).map(|_| ());
        assert_eq!(found, Err(OciError::TooManyFiles { most: 1 }));
        let resources = self::mount(&folder, &digest, "handbook", ",kind=resources");
        let found = Domain::load(&resources, &Limits::DEFAULT, MAKERS).map(|_| ());
        assert!(
            matches!(
                found,
                Err(OciError::KindNotBuilt {
                    kind: "resources",
                    ..
                })
            ),
            "{found:?}"
        );
    }

    #[test]
    fn a_prompt_has_its_domain_before_its_name() {
        let (folder, digest) = layout(
            "domain-prompts",
            &["prompts/explain.md", "prompts/sum_up.md"],
        );
        let domains = Domains::default();
        for name in ["zeta", "alpha"] {
            let mount = mount(&folder, &digest, name, "");
            let (domain, _) = Domain::load(&mount, &Limits::DEFAULT, MAKERS).unwrap();
            domains.add(name, domain).unwrap();
        }
        let names: Vec<String> = domains
            .prompts()
            .into_iter()
            .map(|prompt| prompt.name)
            .collect();
        assert_eq!(
            names,
            [
                "alpha_explain",
                "alpha_sum_up",
                "zeta_explain",
                "zeta_sum_up"
            ]
        );
        let given = BTreeMap::new();
        // The first `_` ends the domain, and the rest is the name that the file gave.
        let values = PromptProvider::values(&domains, "zeta_sum_up", "topic", &given);
        assert_eq!(values, Some(vec!["about sum_up".to_owned()]));
        assert_eq!(
            PromptProvider::values(&domains, "zeta_sum_up", "other", &given),
            None
        );
        assert_eq!(
            PromptProvider::values(&domains, "sum_up", "topic", &given),
            None
        );
        assert_eq!(
            PromptProvider::values(&domains, "explain", "topic", &given),
            None
        );
        assert_eq!(
            PromptProvider::values(&domains, "other_explain", "topic", &given),
            None
        );
        assert_eq!(
            PromptProvider::values(&domains, "zeta_other", "topic", &given),
            None
        );
        // This test has no resources and no skills.
        assert!(domains.resources().is_empty() && domains.templates().is_empty());
        assert!(!domains.owns("content:///zeta/explain.md"));
        assert_eq!(
            ResourceProvider::values(&domains, "content:///{x}", "x", &given),
            None
        );
        assert!(domains.skills().is_empty() && domains.skill("skill://zeta/a/SKILL.md").is_none());
        assert!(domains.folder("skill://zeta/a").is_none());
    }

    #[test]
    fn a_domain_that_is_there_cannot_be_added_again() {
        let (folder, digest) = layout("domain-twice", &["prompts/first.md"]);
        let (other, other_digest) = layout("domain-twice-other", &["prompts/second.md"]);
        let domains = Domains::default();
        let first = mount(&folder, &digest, "handbook", "");
        let (domain, _) = Domain::load(&first, &Limits::DEFAULT, MAKERS).unwrap();
        domains.add("handbook", domain).unwrap();
        let second = mount(&other, &other_digest, "handbook", "");
        let (domain, _) = Domain::load(&second, &Limits::DEFAULT, MAKERS).unwrap();
        let taken = domains.add("handbook", domain);
        assert_eq!(
            taken,
            Err(OciError::DomainTaken {
                domain: "handbook".to_owned()
            })
        );
        // The first one is still served, and nothing of the second.
        let names: Vec<String> = domains
            .prompts()
            .into_iter()
            .map(|prompt| prompt.name)
            .collect();
        assert_eq!(names, ["handbook_first"]);
    }
}
