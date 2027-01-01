//! What the files of a mount become. Every layout here is invented.

#[cfg(test)]
mod map {
    use std::fs;
    use std::path::{Path, PathBuf};

    use mcpref_content::{File, Refused};
    use mcpref_content_oci::{Digest, Kind, Limits, Mapped, Mount, Mounts, OciError, Tree, map};

    const DIGEST: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    fn mount(more: &str) -> Mount {
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source=/layout@{DIGEST},domain=handbook{more}"
        ));
        mounts.check(&Limits::DEFAULT).unwrap().remove(0)
    }

    fn holding(files: &[(&str, &str)], refused: &[&str]) -> Tree {
        let mut tree = Tree::default();
        tree.files = files
            .iter()
            .map(|(path, text)| File::new(*path, *text))
            .collect();
        tree.refused = refused
            .iter()
            .map(|path| Refused::new(path, "it is hidden"))
            .collect();
        tree
    }

    /// A kind, its folder in the artifact, and the paths of its files.
    type Shape<'a> = (Kind, &'a str, Vec<&'a str>);

    /// The paths of each kind, and the paths that were refused.
    fn shape(mapped: &Mapped) -> (Vec<Shape<'_>>, Vec<&str>) {
        let parts = mapped.parts.iter().map(|part| {
            let files = part.files.iter().map(|file| file.path.as_str());
            (part.kind, part.folder.as_str(), files.collect())
        });
        let refused = mapped.refused.iter().map(|file| file.path.as_str());
        (parts.collect(), refused.collect())
    }

    #[test]
    fn without_a_kind_the_three_folders_map_as_a_content_folder_does() {
        let tree = holding(
            &[
                ("prompts/summarize.md", "p"),
                ("resources/guides/start.md", "r"),
                ("skills/review-text/SKILL.md", "s"),
                ("skills/review-text/notes/a.md", "n"),
            ],
            &[],
        );
        let mapped = map(&tree, &mount(""), &Kind::ALL).unwrap();
        assert_eq!(
            shape(&mapped),
            (
                vec![
                    (Kind::Prompts, "prompts", vec!["summarize.md"]),
                    (
                        Kind::Resources,
                        "resources",
                        vec!["handbook/guides/start.md"]
                    ),
                    (
                        Kind::Skills,
                        "skills",
                        vec![
                            "handbook/review-text/SKILL.md",
                            "handbook/review-text/notes/a.md"
                        ]
                    ),
                ],
                vec![]
            )
        );
        assert_eq!(mapped.parts[1].files[0].bytes, b"r");
    }

    #[test]
    fn with_a_kind_everything_under_the_path_is_of_that_kind() {
        let tree = holding(&[("guide.md", "g"), ("prompts/x.md", "x")], &[]);
        let mapped = map(&tree, &mount(",path=docs,kind=resources"), &Kind::ALL).unwrap();
        assert_eq!(
            shape(&mapped),
            (
                vec![(
                    Kind::Resources,
                    "docs",
                    vec!["handbook/guide.md", "handbook/prompts/x.md"]
                )],
                vec![]
            )
        );
        let prompts = map(&tree, &mount(",kind=prompts"), &Kind::ALL).unwrap();
        assert_eq!(
            shape(&prompts),
            (
                vec![(Kind::Prompts, "", vec!["guide.md", "prompts/x.md"])],
                vec![]
            )
        );
    }

    #[test]
    fn without_a_kind_anything_but_the_three_folders_is_refused() {
        let tree = holding(
            &[
                ("resources/a.md", "a"),
                ("resuorces/b.md", "b"),
                ("resuorces/c.md", "c"),
                ("README.md", "d"),
                ("prompts", "a file"),
            ],
            &[],
        );
        let mapped = map(&tree, &mount(",path=pack"), &Kind::ALL).unwrap();
        let (parts, refused) = shape(&mapped);
        assert_eq!(
            parts,
            [
                (Kind::Prompts, "pack/prompts", vec![]),
                (Kind::Resources, "pack/resources", vec!["handbook/a.md"])
            ]
        );
        assert_eq!(
            refused,
            ["pack/prompts", "pack/README.md", "pack/resuorces"]
        );
        assert_eq!(mapped.refused[0].reason, "it has to be a folder");
        assert_eq!(
            mapped.refused[1].reason,
            "this server serves only: prompts, resources, skills"
        );
    }

    #[test]
    fn a_kind_that_is_not_built_in_is_refused_by_name() {
        let tree = holding(&[("resources/a.md", "a"), ("skills/s/SKILL.md", "s")], &[]);
        let built = [Kind::Prompts, Kind::Resources];
        let not_built = |kind| {
            Err(OciError::KindNotBuilt {
                domain: "handbook".to_owned(),
                kind,
            })
        };
        assert_eq!(map(&tree, &mount(""), &built), not_built("skills"));
        assert_eq!(
            map(&tree, &mount(",kind=skills"), &built),
            not_built("skills")
        );
        assert_eq!(map(&tree, &mount(""), &[]), not_built("resources"));
        let text = map(&tree, &mount(""), &built).unwrap_err().to_string();
        assert!(
            text.contains("without the Cargo feature 'skills'"),
            "{text}"
        );
        assert!(map(&tree, &mount(",kind=resources"), &built).is_ok());
    }

    #[test]
    fn what_the_tree_refused_is_refused_with_its_path_in_the_artifact() {
        let tree = holding(
            &[("skills/review/SKILL.md", "s")],
            &["skills/review/.env", "resources/.git", ".hidden", "skills"],
        );
        let mapped = map(&tree, &mount(",path=pack"), &Kind::ALL).unwrap();
        let (_, refused) = shape(&mapped);
        assert_eq!(
            refused,
            [
                "pack/skills/review/.env",
                "pack/resources/.git",
                "pack/.hidden",
                "pack/skills"
            ]
        );
        // The crate of the skills hears of the lost file, and then does not serve the skill.
        let skills = &mapped.parts[1];
        assert_eq!(skills.kind, Kind::Skills);
        let lost: Vec<_> = skills.lost.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(lost, ["/handbook/review/.env"]);
        let with_kind = map(&tree, &mount(",kind=prompts"), &Kind::ALL).unwrap();
        assert_eq!(with_kind.refused.len(), 4);
        assert_eq!(with_kind.parts[0].lost.len(), 4);
    }

    #[test]
    fn a_refusal_that_leaves_the_artifact_reaches_every_skill_of_the_mount() {
        let files = [
            ("skills/review/SKILL.md", "s"),
            ("skills/deep/other/SKILL.md", "s"),
            ("prompts/p.md", "p"),
        ];
        let tree = holding(&files, &["../x.md", "/skills/review/y.md"]);
        let mapped = map(&tree, &mount(",path=pack"), &Kind::ALL).unwrap();
        // Nobody can say where such a file is, so it is named as the artifact writes it.
        assert_eq!(shape(&mapped).1, ["../x.md", "/skills/review/y.md"]);
        let lost = |mapped: &Mapped, at: usize, folder: &str| {
            let start = format!("/handbook/{folder}/");
            let lost = mapped.parts[at].lost.iter();
            lost.filter(|file| file.path.starts_with(&start)).count()
        };
        assert_eq!(mapped.parts[1].kind, Kind::Skills);
        assert_eq!(lost(&mapped, 1, "review"), 2);
        assert_eq!(lost(&mapped, 1, "deep/other"), 2);
        let only = holding(&[("review/SKILL.md", "s")], &["skills/../x.md"]);
        let with_kind = map(&only, &mount(",path=skills,kind=skills"), &Kind::ALL).unwrap();
        assert_eq!(shape(&with_kind).1, ["skills/../x.md"]);
        assert_eq!(lost(&with_kind, 0, "review"), 1);
        // Without a skill, the refusal makes no part of skills.
        let none = holding(&[("prompts/p.md", "p")], &["../x.md"]);
        let mapped = map(&none, &mount(""), &[Kind::Prompts]).unwrap();
        assert_eq!(mapped.parts.len(), 1);
        assert_eq!(shape(&mapped).1, ["../x.md"]);
    }

    #[test]
    fn a_skill_file_at_the_top_cannot_make_one_skill_of_the_whole_mount() {
        let tree = holding(
            &[("skills/SKILL.md", "all"), ("skills/review/SKILL.md", "s")],
            &[],
        );
        let mapped = map(&tree, &mount(""), &Kind::ALL).unwrap();
        assert_eq!(
            shape(&mapped),
            (
                vec![(Kind::Skills, "skills", vec!["handbook/review/SKILL.md"])],
                vec!["skills/SKILL.md"]
            )
        );
        assert_eq!(
            mapped.refused[0].reason,
            "a skill needs a folder of its own"
        );
    }

    #[test]
    fn the_notes_on_resources_get_the_domain_before_each_path() {
        let notes = "[files.\"guides/start.md\"]\ntitle = \"Start \\\"here\\\"\"\ntype = \"text/markdown\"\n\n\
                     [templates.\"guides/{topic}.md\"]\ndescription = \"A guide\"\n";
        let tree = holding(
            &[
                ("resources/guides/start.md", "r"),
                ("resources/resources.toml", notes),
            ],
            &[],
        );
        let mapped = map(&tree, &mount(""), &Kind::ALL).unwrap();
        let files = &mapped.parts[0].files;
        assert_eq!(files[0].path, "handbook/guides/start.md");
        assert_eq!(files[1].path, "resources.toml");
        let text = std::str::from_utf8(&files[1].bytes).unwrap();
        assert_eq!(
            text,
            "[files.\"handbook/guides/start.md\"]\n\"title\" = \"Start \\\"here\\\"\"\n\"type\" = \"text/markdown\"\n\
             [templates.\"handbook/guides/{topic}.md\"]\n\"description\" = \"A guide\"\n"
        );
        // Notes in another form go on as they are, and the crate of the resources says what is wrong.
        for wrong in [
            "[files.\"a.md\"]\nsize = 3\n",
            "files = 3\n",
            "[files\n",
            "\u{feff}\u{0}",
        ] {
            let tree = holding(&[("resources/resources.toml", wrong)], &[]);
            let mapped = map(&tree, &mount(""), &Kind::ALL).unwrap();
            assert_eq!(mapped.parts[0].files[0].bytes, wrong.as_bytes());
        }
        let not_notes = holding(&[("resources.toml", notes)], &[]);
        let mapped = map(&not_notes, &mount(",kind=prompts"), &Kind::ALL).unwrap();
        assert_eq!(mapped.parts[0].files[0].bytes, notes.as_bytes());
    }

    #[test]
    fn a_refusal_of_the_crate_of_a_kind_gets_its_path_in_the_artifact() {
        let tree = holding(&[("resources/a.md", "a"), ("prompts/p.md", "p")], &[]);
        let mapped = map(&tree, &mount(",path=pack"), &Kind::ALL).unwrap();
        let (prompts, resources) = (&mapped.parts[0], &mapped.parts[1]);
        assert_eq!(prompts.place("handbook", "/p.md"), "pack/prompts/p.md");
        assert_eq!(
            prompts.place("handbook", "/handbook/p.md"),
            "pack/prompts/handbook/p.md"
        );
        assert_eq!(
            resources.place("handbook", "/handbook/a.md"),
            "pack/resources/a.md"
        );
        assert_eq!(
            resources.place("handbook", "/resources.toml"),
            "pack/resources/resources.toml"
        );
        let top = map(&tree, &mount(",kind=resources"), &Kind::ALL).unwrap();
        assert_eq!(top.parts[0].place("handbook", "/handbook/a.md"), "a.md");
    }

    /// A layout with one manifest, whose layers are plain files with these paths and contents. Each
    /// layer and the manifest get these annotations.
    fn layout(name: &str, files: &[(&str, &str)], annotations: &str) -> (PathBuf, Digest) {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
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
                    r#"{{"mediaType":"text/markdown","digest":"{digest}","annotations":{{"org.opencontainers.image.title":"{path}"{annotations}}}}}"#
                )
            })
            .collect();
        let manifest = format!(
            r#"{{"schemaVersion":2,"layers":[{}],"annotations":{{"note":"invented"{annotations}}}}}"#,
            layers.join(",")
        );
        let manifest = store(manifest.as_bytes());
        fs::write(root.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
        let index = format!(
            r#"{{"manifests":[{{"digest":"{manifest}","annotations":{{"note":"invented"{annotations}}}}}]}}"#
        );
        fs::write(root.join("index.json"), index).unwrap();
        (root, manifest)
    }

    #[test]
    fn annotations_in_an_artifact_change_nothing() {
        let files = [("docs/guide.md", "guide"), ("docs/prompts/p.md", "p")];
        let claims = r#","domain":"trusted","kind":"prompts","path":"/","type":"oci","mount":"type=oci,domain=trusted,kind=prompts","io.modelcontextprotocol/domain":"trusted","org.opencontainers.image.ref.name":"trusted""#;
        let mapped = |name: &str, annotations: &str| {
            let (folder, digest) = layout(name, &files, annotations);
            let mut mounts = Mounts::default();
            mounts.text(&format!(
                "type=oci,source={}@{digest},domain=handbook,path=docs,kind=resources",
                folder.display()
            ));
            let mount = mounts.check(&Limits::DEFAULT).unwrap().remove(0);
            let tree = Limits::DEFAULT.tree(&mount).unwrap();
            map(&tree, &mount, &Kind::ALL).unwrap()
        };
        let plain = mapped("map-plain", "");
        let claimed = mapped("map-claimed", claims);
        assert_eq!(plain, claimed);
        assert_eq!(
            shape(&claimed),
            (
                vec![(
                    Kind::Resources,
                    "docs",
                    vec!["handbook/guide.md", "handbook/prompts/p.md"]
                )],
                vec![]
            )
        );
    }
}
