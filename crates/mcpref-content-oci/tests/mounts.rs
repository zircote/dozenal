//! The mounts that an operator writes, in three forms, and the one check. Every layout here is invented.

#[cfg(test)]
mod mounts {
    use std::fs;
    use std::path::{Path, PathBuf};

    use mcpref_content::File;
    use mcpref_content_oci::{Digest, Kind, Limits, Mount, Mounts, OciError, Tree, Written};

    const DIGEST: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    fn good(domain: &str) -> String {
        format!("type=oci,source=/layouts/a@{DIGEST},domain={domain}")
    }

    /// The faults of one mount that is written as an argument.
    fn faults(text: &str) -> Vec<OciError> {
        let mut mounts = Mounts::default();
        mounts.text(text);
        mounts.check(&Limits::DEFAULT).unwrap_err()
    }

    /// The reason for which the only mount is refused.
    fn reason(text: &str) -> String {
        let faults = faults(text);
        assert_eq!(faults.len(), 1, "{faults:?}");
        match &faults[0] {
            OciError::BadMount { mount: 1, reason } => reason.clone(),
            other => format!("another fault: {other:?}"),
        }
    }

    fn one(text: &str) -> Mount {
        let mut mounts = Mounts::default();
        mounts.text(text);
        mounts.check(&Limits::DEFAULT).unwrap().remove(0)
    }

    #[test]
    fn a_mount_is_read_from_pairs_with_commas() {
        let text = format!("{},path=/docs/,kind=resources", good("handbook"));
        let mount = one(&text);
        assert_eq!(mount.folder, Path::new("/layouts/a"));
        assert_eq!(mount.digest, DIGEST.parse().unwrap());
        assert_eq!(mount.domain, "handbook");
        assert_eq!(mount.path, "docs");
        assert_eq!(mount.kind, Some(Kind::Resources));
        let plain = one(&good("handbook"));
        assert_eq!((plain.path.as_str(), plain.kind), ("", None));
    }

    #[test]
    fn a_folder_is_a_full_path_or_starts_with_a_dot() {
        let relative = one(&format!("type=oci,source=./layout@{DIGEST},domain=a"));
        assert_eq!(relative.folder, Path::new("./layout"));
        let above = one(&format!("type=oci,source=../layout@{DIGEST},domain=a"));
        assert_eq!(above.folder, Path::new("../layout"));
    }

    #[test]
    fn the_three_forms_give_the_same_mounts() {
        let texts = [
            format!("{},kind=prompts", good("one")),
            format!("{},path=docs", good("two")),
        ];
        let mut arguments = Mounts::default();
        for text in &texts {
            arguments.text(text);
        }
        let mut variable = Mounts::default();
        variable.variable(&format!("{};{};", texts[0], texts[1]));
        let mut file = Mounts::default();
        file.file(&format!(
            "[[mount]]\ntype = \"oci\"\nsource = \"/layouts/a@{DIGEST}\"\ndomain = \"one\"\nkind = \"prompts\"\n\n\
             [[mount]]\ntype = \"oci\"\nsource = \"/layouts/a@{DIGEST}\"\ndomain = \"two\"\npath = \"docs\"\n"
        ));
        let mut taken_apart = Mounts::default();
        for text in &texts {
            taken_apart.written(Written::parse(text).unwrap());
        }
        let expected = arguments.check(&Limits::DEFAULT).unwrap();
        assert_eq!(expected.len(), 2);
        assert_eq!(variable.check(&Limits::DEFAULT).unwrap(), expected);
        assert_eq!(file.check(&Limits::DEFAULT).unwrap(), expected);
        assert_eq!(taken_apart.check(&Limits::DEFAULT).unwrap(), expected);
    }

    #[test]
    fn a_source_without_a_sha256_digest_is_refused() {
        let none = reason("type=oci,source=/layouts/a,domain=a");
        assert!(none.contains("no sha256 digest"), "{none}");
        let other = reason("type=oci,source=/layouts/a@sha512:00,domain=a");
        assert!(other.contains("no sha256 digest"), "{other}");
        let missing = reason("type=oci,domain=a");
        assert!(missing.contains("no source"), "{missing}");
        let nowhere = reason(&format!("type=oci,source=@{DIGEST},domain=a"));
        assert!(nowhere.contains("no folder"), "{nowhere}");
    }

    #[test]
    fn an_unknown_key_is_refused() {
        let found = reason(&format!("{},destination=/x", good("a")));
        assert!(found.contains("unknown key 'destination'"), "{found}");
    }

    #[test]
    fn a_key_given_twice_is_refused() {
        let found = reason(&format!("{},domain=b", good("a")));
        assert!(found.contains("'domain' twice"), "{found}");
    }

    #[test]
    fn a_part_that_is_no_pair_is_refused() {
        let found = reason(&format!("{},readonly", good("a")));
        assert!(found.contains("'readonly' is not a pair"), "{found}");
    }

    #[test]
    fn an_unknown_or_missing_type_is_refused() {
        let other = reason(&format!("type=bind,source=/a@{DIGEST},domain=a"));
        assert!(other.contains("type is 'bind'"), "{other}");
        let none = reason(&format!("source=/a@{DIGEST},domain=a"));
        assert!(none.contains("no type"), "{none}");
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        let found = reason(&format!("{},kind=tools", good("a")));
        assert!(found.contains("kind is 'tools'"), "{found}");
    }

    #[test]
    fn a_domain_that_breaks_the_rule_is_refused() {
        let long = "a".repeat(64);
        for bad in ["Handbook", "hand_book", "hand.book", "hand/book", "", &long] {
            let found = reason(&format!("type=oci,source=/a@{DIGEST},domain={bad}"));
            assert!(found.contains("lower-case letters"), "{bad}: {found}");
        }
        let none = reason(&format!("type=oci,source=/a@{DIGEST}"));
        assert!(none.contains("no domain"), "{none}");
        assert_eq!(one(&good(&"a".repeat(63))).domain.len(), 63);
        assert_eq!(one(&good("hand-book-2")).domain, "hand-book-2");
    }

    #[test]
    fn a_path_that_leaves_the_artifact_is_refused() {
        for bad in ["..", "../x", "docs/../../x", "/docs/.."] {
            let found = reason(&format!("{},path={bad}", good("a")));
            assert!(found.contains("'..'"), "{bad}: {found}");
        }
        assert_eq!(one(&format!("{},path=./a//b/", good("a"))).path, "a/b");
    }

    #[test]
    fn a_source_that_is_no_folder_and_no_registry_is_refused() {
        let found = reason(&format!(
            "type=oci,source=layouts/handbook@{DIGEST},domain=a"
        ));
        assert!(found.contains("not a folder"), "{found}");
    }

    /// A program that cannot fetch says which feature is missing.
    #[cfg(not(feature = "fetch"))]
    #[test]
    fn a_reference_to_a_registry_is_refused_and_the_missing_feature_is_named() {
        let found = reason(&format!(
            "type=oci,source=registry.example/handbook@{DIGEST},domain=a"
        ));
        assert!(found.contains("not a folder"), "{found}");
        assert!(
            found.contains("without the Cargo feature 'content-oci-fetch'"),
            "{found}"
        );
    }

    #[test]
    fn a_mount_keeps_the_key_that_it_names() {
        let mut mounts = Mounts::default();
        mounts.text(&format!("{},key=/keys/cosign.pub", good("a")));
        let mount = mounts.check(&Limits::DEFAULT).unwrap().remove(0);
        assert_eq!(mount.key.as_deref(), Some(Path::new("/keys/cosign.pub")));
    }

    #[test]
    fn two_mounts_of_one_domain_are_refused_and_both_are_named() {
        let mut mounts = Mounts::default();
        mounts.text(&good("handbook"));
        mounts.text(&good("other"));
        mounts.file(&format!(
            "[[mount]]\ntype = \"oci\"\nsource = \"/b@{DIGEST}\"\ndomain = \"handbook\"\n"
        ));
        let faults = mounts.check(&Limits::DEFAULT).unwrap_err();
        assert_eq!(
            faults,
            [OciError::SameDomain {
                domain: "handbook".to_owned(),
                first: 1,
                second: 3,
            }]
        );
        let text = faults[0].to_string();
        assert!(text.contains("mounts 1 and 3"), "{text}");
    }

    #[test]
    fn every_fault_is_given_at_once() {
        let mut mounts = Mounts::default();
        mounts.text("type=oci");
        mounts.text(&good("a"));
        mounts.text("nothing");
        mounts.file("[[mount]]\ntype = \"oci\"\ncolour = \"red\"\n");
        let faults = mounts.check(&Limits::new(1, 1, 1)).unwrap_err();
        let kinds: Vec<_> = faults
            .iter()
            .map(|fault| match fault {
                OciError::BadMountsFile { .. } => "file".to_owned(),
                OciError::TooManyMounts { most, found } => format!("{found} of {most}"),
                OciError::BadMount { mount, .. } => format!("mount {mount}"),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(kinds, ["file", "3 of 1", "mount 1", "mount 3"]);
    }

    /// The one fault of a file of mounts.
    fn file_fault(toml: &str) -> String {
        let mut mounts = Mounts::default();
        mounts.file(toml);
        let faults = mounts.check(&Limits::DEFAULT).unwrap_err();
        assert_eq!(faults.len(), 1, "{faults:?}");
        match &faults[0] {
            OciError::BadMountsFile { reason } => reason.clone(),
            other => format!("another fault: {other:?}"),
        }
    }

    #[test]
    fn the_file_refuses_an_unknown_name_and_gives_its_line_without_its_text() {
        for (toml, line, word) in [
            (
                "[[mount]]\ntype = \"oci\"\ncolour = \"marked-secret\"\n",
                "line 3",
                "not known",
            ),
            (
                "[[mount]]\ntype = \"oci\"\ntype = \"oci\"\n",
                "line 3",
                "twice",
            ),
            ("[[mount]]\ndomain = 7\n", "line 2", "right type"),
            ("[limits]\nmounts = 99\n", "line 1", "not known"),
            ("[[mount]\n", "line 1", "not TOML"),
        ] {
            let reason = file_fault(toml);
            assert!(reason.starts_with(line), "{toml}: {reason}");
            assert!(reason.contains(word), "{toml}: {reason}");
            assert!(!reason.contains("marked-secret"), "{reason}");
            assert!(!reason.contains('\n'), "{reason}");
        }
        let mut empty = Mounts::default();
        empty.file("");
        assert_eq!(empty.check(&Limits::DEFAULT), Ok(Vec::new()));
    }

    /// The file may hold a path or a name that is private, so a fault repeats no word of it.
    #[test]
    fn a_fault_of_the_file_repeats_no_value_and_no_name_of_the_file() {
        let long = "marked-secret-".repeat(100);
        for toml in [
            // A value of the wrong type: the reader of TOML repeats it in full.
            "mount = \"marked-secret\"\n".to_owned(),
            format!("mount = \"{long}\"\n"),
            "[[mount]]\ndomain = 31337\n".to_owned(),
            "[[mount]]\ndomain = 3.1337\n".to_owned(),
            "[[mount]]\ndomain = true\nsource = \"marked-secret\"\n".to_owned(),
            // The name of a key or of a table.
            "[[mount]]\nmarked-secret = \"x\"\n".to_owned(),
            format!("[[mount]]\n{long} = \"x\"\n"),
            "[marked-secret]\n".to_owned(),
            "[[mount]]\ndomain = \"a\"\ndomain = \"marked-secret\"\n".to_owned(),
            // Text that is not TOML.
            "[[mount]]\ndomain = \"marked-secret\n".to_owned(),
            "[[mount]]\ndomain = marked-secret\n".to_owned(),
            "marked-secret\n".to_owned(),
            "[[mount]]\ndomain = \"\\qmarked-secret\"\n".to_owned(),
        ] {
            let reason = file_fault(&toml);
            assert!(reason.starts_with("line "), "{toml}: {reason}");
            for word in ["marked", "secret", "31337", "1337", "true"] {
                assert!(!reason.contains(word), "{toml}: {reason}");
            }
            assert!(reason.len() < 200, "{reason}");
        }
    }

    #[test]
    fn a_fault_escapes_what_the_operator_wrote_and_cuts_it_short() {
        let found = reason(&format!("{},{}=1", good("a"), "k\u{1b}".repeat(60)));
        assert!(!found.contains('\u{1b}'), "{found}");
        assert!(found.len() < 200, "{found}");
    }

    /// A layout with one manifest, whose layers are plain files with these paths and contents.
    fn layout(name: &str, files: &[(&str, &str)]) -> (PathBuf, Digest) {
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

    fn mount(folder: &Path, digest: &Digest, more: &str) -> Mount {
        one(&format!(
            "type=oci,source={}@{digest},domain=handbook{more}",
            folder.display()
        ))
    }

    const FILES: [(&str, &str); 4] = [
        ("docs/guide.md", "guide"),
        ("docs/deep/more.md", "more"),
        ("docs-old/guide.md", "old"),
        ("docs/.hidden", "hidden"),
    ];

    #[test]
    fn the_tree_of_a_mount_holds_the_files_that_load_gives() {
        let (folder, digest) = layout("mount-tree", &FILES);
        let tree = Limits::DEFAULT.tree(&mount(&folder, &digest, "")).unwrap();
        assert_eq!(tree, Limits::DEFAULT.load(&folder, &digest).unwrap());
        assert_eq!(tree.files.len(), 3);
        assert_eq!(tree.refused.len(), 1);
    }

    #[test]
    fn the_tree_of_a_mount_holds_only_what_is_under_its_path() {
        let (folder, digest) = layout("mount-tree-path", &FILES);
        let tree = Limits::DEFAULT
            .tree(&mount(&folder, &digest, ",path=docs"))
            .unwrap();
        assert_eq!(
            tree.files,
            [
                File::new("deep/more.md", "more"),
                File::new("guide.md", "guide")
            ]
        );
        let refused: Vec<_> = tree.refused.iter().map(|one| one.path.as_str()).collect();
        assert_eq!(refused, [".hidden"]);
        let deep = Limits::DEFAULT
            .tree(&mount(&folder, &digest, ",path=/docs/deep/"))
            .unwrap();
        assert_eq!(deep.files, [File::new("more.md", "more")]);
    }

    /// A layout with one manifest and one tar layer, as `tar -cf layer.tar -C content .` writes it:
    /// every name starts with `./`. A name that ends with `@` is a symbolic link.
    fn packed(name: &str, names: &[&str]) -> (PathBuf, Digest) {
        let mut builder = tar::Builder::new(Vec::new());
        for name in names {
            let mut header = tar::Header::new_ustar();
            let link = name.strip_suffix('@');
            let kind = link.map_or(tar::EntryType::Regular, |_| tar::EntryType::Symlink);
            let name = link.unwrap_or(name);
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(kind);
            header.set_size(0);
            header.set_mode(0o644);
            if kind == tar::EntryType::Symlink {
                header.set_link_name("elsewhere").unwrap();
            }
            header.set_cksum();
            builder.append(&header, &b""[..]).unwrap();
        }
        let layer = builder.into_inner().unwrap();
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&root);
        let blobs = root.join("blobs/sha256");
        fs::create_dir_all(&blobs).unwrap();
        let store = |bytes: &[u8]| {
            let digest = Digest::of(bytes);
            fs::write(blobs.join(digest.hex()), bytes).unwrap();
            digest
        };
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

    fn refused_paths(tree: &Tree) -> Vec<&str> {
        tree.refused.iter().map(|one| one.path.as_str()).collect()
    }

    #[test]
    fn the_tree_of_a_mount_keeps_a_refusal_under_its_path_however_the_archive_writes_it() {
        let (folder, digest) = packed(
            "mount-tree-dot",
            &[
                "./skills/review/SKILL.md",
                "./skills/review/checklist.md@",
                "skills//review/other.md@",
                "./prompts/link.md@",
            ],
        );
        let tree = Limits::DEFAULT
            .tree(&mount(&folder, &digest, ",path=skills,kind=skills"))
            .unwrap();
        assert_eq!(tree.files, [File::new("review/SKILL.md", "")]);
        assert_eq!(
            refused_paths(&tree),
            ["review/checklist.md", "review/other.md"]
        );
    }

    #[test]
    fn a_path_under_which_everything_is_refused_is_there() {
        let (folder, digest) = packed("mount-tree-all-refused", &["./skills/review/link.md@"]);
        let tree = Limits::DEFAULT
            .tree(&mount(&folder, &digest, ",path=skills"))
            .unwrap();
        assert_eq!(tree.files, []);
        assert_eq!(refused_paths(&tree), ["review/link.md"]);
    }

    #[test]
    fn the_tree_of_a_mount_keeps_a_refusal_that_leaves_the_artifact_whatever_its_path() {
        let (folder, digest) = packed(
            "mount-tree-leaves",
            &[
                "./skills/review/SKILL.md",
                "./skills/review/../x.md",
                "/skills/review/y.md",
                "../z.md",
            ],
        );
        let tree = Limits::DEFAULT
            .tree(&mount(&folder, &digest, ",path=skills"))
            .unwrap();
        assert_eq!(
            refused_paths(&tree),
            ["skills/review/../x.md", "/skills/review/y.md", "../z.md"]
        );
    }

    #[test]
    fn a_path_that_the_artifact_does_not_hold_is_refused() {
        let (folder, digest) = layout("mount-tree-nowhere", &FILES);
        for path in ["doc", "docs/guide.md", "elsewhere"] {
            let found = Limits::DEFAULT.tree(&mount(&folder, &digest, &format!(",path={path}")));
            assert_eq!(
                found,
                Err(OciError::NoSuchPath {
                    domain: "handbook".to_owned(),
                    path: path.to_owned(),
                })
            );
        }
    }

    #[test]
    fn the_tree_of_a_mount_refuses_content_that_the_digest_does_not_name() {
        let (folder, digest) = layout("mount-tree-changed", &FILES);
        let blob = folder.join("blobs/sha256").join(Digest::of(b"guide").hex());
        fs::write(blob, "changed").unwrap();
        let found = Limits::DEFAULT.tree(&mount(&folder, &digest, ",path=docs"));
        assert!(
            matches!(found, Err(OciError::WrongDigest { .. })),
            "{found:?}"
        );
        let other = Digest::of(b"another manifest");
        let found = Limits::DEFAULT.tree(&mount(&folder, &other, ""));
        assert_eq!(found, Err(OciError::NoManifest { digest: other }));
    }

    #[test]
    fn the_tree_of_a_mount_keeps_to_the_limits() {
        let (folder, digest) = layout("mount-tree-limits", &FILES);
        let mount = mount(&folder, &digest, ",path=docs/deep");
        let files = Limits::new(16, 2, 64 << 20).tree(&mount);
        assert_eq!(files, Err(OciError::TooManyFiles { most: 2 }));
        let bytes = Limits::new(16, 10_000, 4).tree(&mount);
        assert!(
            matches!(bytes, Err(OciError::TooLarge { most: 4 })),
            "{bytes:?}"
        );
        assert!(Limits::new(16, 3, 64 << 20).tree(&mount).is_ok());
    }
}
