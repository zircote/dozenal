//! The files of an artifact, and what is refused. Every archive here is invented.

#[cfg(test)]
mod tree {
    use mcpref_content::File;
    use mcpref_content_oci::{Artifact, Digest, Layer, OciError, Tree, tree};
    use tar::{Builder, EntryType, Header};

    /// More files than any test here has.
    const MOST: usize = 100;

    /// An archive under construction.
    struct Tar(Builder<Vec<u8>>);

    impl Tar {
        fn new() -> Self {
            Self(Builder::new(Vec::new()))
        }

        /// Adds an entry with this exact name, also one that `tar` itself would refuse to write.
        fn entry(mut self, kind: EntryType, name: &[u8], content: &[u8]) -> Self {
            let mut header = Header::new_ustar();
            header.as_old_mut().name[..name.len()].copy_from_slice(name);
            header.set_entry_type(kind);
            header.set_size(content.len().try_into().unwrap());
            header.set_mode(0o644);
            if matches!(kind, EntryType::Symlink | EntryType::Link) {
                header.set_link_name("elsewhere").unwrap();
            }
            header.set_cksum();
            self.0.append(&header, content).unwrap();
            self
        }

        fn file(self, name: &str, content: &str) -> Self {
            self.entry(EntryType::Regular, name.as_bytes(), content.as_bytes())
        }

        fn layer(self) -> Layer {
            Layer::Archive(self.0.into_inner().unwrap())
        }
    }

    fn of(layers: Vec<Layer>) -> Tree {
        tree(&Artifact::new(Digest::of(b"invented"), layers), MOST).unwrap()
    }

    fn paths(tree: &Tree) -> Vec<&str> {
        tree.files.iter().map(|file| file.path.as_str()).collect()
    }

    /// The one reason for which a layer with this entry refuses it.
    fn reason(kind: EntryType, name: &[u8]) -> String {
        let tree = of(vec![
            Tar::new()
                .file("kept.md", "kept")
                .entry(kind, name, b"")
                .layer(),
        ]);
        assert_eq!(paths(&tree), ["kept.md"], "{name:?}");
        assert_eq!(tree.refused.len(), 1, "{name:?}");
        tree.refused[0].reason.clone()
    }

    #[test]
    fn the_files_of_a_layer_are_served_sorted_and_folders_are_not() {
        let layer = Tar::new()
            .entry(EntryType::Directory, b"./", b"")
            .entry(EntryType::Directory, b"resources/", b"")
            .file("./resources/notes.md", "notes")
            .file("resources/guide.md", "a guide")
            .layer();
        let tree = of(vec![layer]);
        let expected = [
            File::new("resources/guide.md", "a guide"),
            File::new("resources/notes.md", "notes"),
        ];
        assert_eq!(tree.files, expected);
        assert_eq!(tree.refused, []);
    }

    #[test]
    fn a_header_for_the_whole_archive_is_no_entry() {
        // `git archive` starts an archive with such a header.
        let layer = Tar::new()
            .entry(
                EntryType::XGlobalHeader,
                b"pax_global_header",
                b"20 comment=invented\n",
            )
            .file("resources/a.md", "a")
            .layer();
        let tree = of(vec![layer]);
        assert_eq!(paths(&tree), ["resources/a.md"]);
        assert_eq!(tree.refused, []);
    }

    #[test]
    fn what_a_later_layer_removes_is_not_served() {
        let first = Tar::new()
            .file("resources/secret.md", "removed later")
            .file("resources/old/a.md", "removed later")
            .file("resources/kept.md", "kept")
            .layer();
        let second = Tar::new()
            .file("resources/.wh.secret.md", "")
            .file("resources/.wh.old", "")
            .layer();
        let tree = of(vec![first, second]);
        assert_eq!(paths(&tree), ["resources/kept.md"]);
        assert_eq!(tree.refused.len(), 2);
    }

    #[test]
    fn a_folder_that_a_later_layer_empties_keeps_only_what_that_layer_adds() {
        let first = Tar::new()
            .file("resources/a.md", "removed later")
            .file("resources/sub/b.md", "removed later")
            .file("other.md", "kept")
            .layer();
        let second = Tar::new()
            .file("resources/.wh..wh..opq", "")
            .file("resources/new.md", "new")
            .layer();
        let tree = of(vec![first, second]);
        assert_eq!(paths(&tree), ["other.md", "resources/new.md"]);
        assert_eq!(tree.refused.len(), 1);
    }

    #[test]
    fn an_entry_that_is_refused_takes_the_place_of_an_earlier_file() {
        let first = Tar::new()
            .file("resources/x.md", "replaced by a link")
            .layer();
        let second = Tar::new()
            .entry(EntryType::Symlink, b"resources/x.md", b"")
            .layer();
        let tree = of(vec![first, second]);
        assert_eq!(paths(&tree), [""; 0]);
        assert_eq!(tree.refused.len(), 1);
    }

    #[test]
    fn a_refused_entry_takes_away_a_file_however_its_path_is_written() {
        for name in [
            &b"././docs/x.md"[..],
            b"docs//x.md",
            b"docs/./x.md",
            b"./docs/x.md/",
        ] {
            let first = Tar::new().file("docs/x.md", "replaced by a link").layer();
            let second = Tar::new().entry(EntryType::Symlink, name, b"").layer();
            assert_eq!(paths(&of(vec![first, second])), [""; 0], "{name:?}");
        }
        let first = Tar::new().file("docs/x.md", "removed later").layer();
        let second = Tar::new().file("././docs/.wh.x.md", "").layer();
        assert_eq!(paths(&of(vec![first, second])), [""; 0]);
    }

    #[test]
    fn a_whiteout_removes_only_what_the_layers_below_it_hold() {
        let first = Tar::new()
            .file("resources/old.md", "removed")
            .file("top.md", "kept")
            .layer();
        let second = Tar::new()
            .file("resources/-first.md", "of this layer")
            .file("resources/.wh..wh..opq", "")
            .file("resources/new.md", "of this layer")
            .file(".wh.", "")
            .layer();
        let tree = of(vec![first, second]);
        assert_eq!(
            paths(&tree),
            ["resources/-first.md", "resources/new.md", "top.md"]
        );
    }

    #[test]
    fn damaged_archives_give_a_tree_or_an_error_and_no_bad_path() {
        let Layer::Archive(good) = Tar::new()
            .file("resources/a.md", "a")
            .file("b.md", "b")
            .layer()
        else {
            return;
        };
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % 65_536).unwrap() % below
        };
        for _ in 0..2000 {
            let mut bytes = good.clone();
            bytes[next(good.len())] = u8::try_from(next(256)).unwrap();
            bytes.truncate(next(good.len()) + 1);
            let changed = Artifact::new(Digest::of(b"invented"), vec![Layer::Archive(bytes)]);
            let Ok(tree) = tree(&changed, MOST) else {
                continue;
            };
            let names = tree.files.iter().flat_map(|file| file.path.split('/'));
            assert!(names.clone().all(is_served_name), "{:?}", paths(&tree));
        }
    }

    #[test]
    fn a_folder_that_is_refused_takes_no_file_below_it_away() {
        let first = Tar::new()
            .file("docs/a.md", "a")
            .file("docs/b.md", "b")
            .layer();
        // `tar -cf layer.tar docs/.` writes the folder with this name.
        let second = Tar::new()
            .entry(EntryType::Directory, b"docs/./", b"")
            .layer();
        let tree = of(vec![first, second]);
        assert_eq!(paths(&tree), ["docs/a.md", "docs/b.md"]);
        assert_eq!(tree.refused.len(), 1);
    }

    #[test]
    fn an_entry_that_is_refused_makes_the_names_above_it_folders() {
        let first = Tar::new().file("a", "a file").layer();
        let second = Tar::new().entry(EntryType::Symlink, b"a/b", b"").layer();
        assert_eq!(paths(&of(vec![first, second])), [""; 0]);
    }

    #[test]
    fn one_path_is_never_a_file_and_a_folder() {
        let below = Tar::new()
            .file("resources/a", "a file")
            .file("resources/a/b", "below")
            .layer();
        assert_eq!(paths(&of(vec![below])), ["resources/a/b"]);
        let above = Tar::new().file("a/b", "below").file("a", "a file").layer();
        assert_eq!(paths(&of(vec![above])), ["a"]);
        let first = Tar::new().file("a", "a file").layer();
        let folder = Tar::new().entry(EntryType::Directory, b"a/", b"").layer();
        assert_eq!(paths(&of(vec![first, folder])), [""; 0]);
    }

    #[test]
    fn a_folder_that_an_old_archive_writes_as_a_file_is_no_file() {
        let layer = Tar::new()
            .file("resources/dir/", "")
            .file("resources/dir/a.md", "a")
            .layer();
        assert_eq!(paths(&of(vec![layer])), ["resources/dir/a.md"]);
    }

    #[test]
    fn a_later_layer_replaces_a_file_of_an_earlier_one() {
        let first = Tar::new()
            .file("a.md", "first")
            .file("b.md", "only here")
            .layer();
        let second = Tar::new().file("a.md", "second").layer();
        let third = Layer::File {
            path: "c.md".to_owned(),
            bytes: b"a plain blob".to_vec(),
        };
        let tree = of(vec![first, second, third]);
        let expected = [
            File::new("a.md", "second"),
            File::new("b.md", "only here"),
            File::new("c.md", "a plain blob"),
        ];
        assert_eq!(tree.files, expected);
    }

    #[test]
    fn more_files_than_the_limit_are_an_error() {
        let layer = Tar::new()
            .file("a.md", "a")
            .file("b.md", "b")
            .file("c.md", "c")
            .layer();
        let artifact = Artifact::new(Digest::of(b"invented"), vec![layer]);
        assert_eq!(tree(&artifact, 2), Err(OciError::TooManyFiles { most: 2 }));
        assert_eq!(tree(&artifact, 3).unwrap().files.len(), 3);
    }

    #[test]
    fn a_file_that_replaces_another_is_counted_once() {
        let first = Tar::new().file("a.md", "first").file("b.md", "b").layer();
        let second = Tar::new().file("a.md", "second").layer();
        let artifact = Artifact::new(Digest::of(b"invented"), vec![first, second]);
        assert_eq!(tree(&artifact, 2).unwrap().files.len(), 2);
    }

    #[test]
    fn a_refused_entry_is_not_counted() {
        let layer = Tar::new()
            .file("a.md", "a")
            .file(".env", "x")
            .file(".git", "x")
            .layer();
        let artifact = Artifact::new(Digest::of(b"invented"), vec![layer]);
        assert_eq!(tree(&artifact, 1).unwrap().refused.len(), 2);
    }

    #[test]
    fn a_symbolic_link_is_refused() {
        assert!(reason(EntryType::Symlink, b"link.md").contains("symbolic link"));
    }

    #[test]
    fn a_hard_link_is_refused() {
        assert!(reason(EntryType::Link, b"link.md").contains("hard link"));
    }

    #[test]
    fn a_device_is_refused() {
        assert!(reason(EntryType::Char, b"device").contains("special file"));
        assert!(reason(EntryType::Block, b"device").contains("special file"));
    }

    #[test]
    fn a_pipe_is_refused() {
        assert!(reason(EntryType::Fifo, b"pipe").contains("special file"));
    }

    #[test]
    fn a_hidden_file_is_refused_and_so_is_a_file_in_a_hidden_folder() {
        assert!(reason(EntryType::Regular, b".env").contains("hidden"));
        assert!(reason(EntryType::Regular, b"resources/.git/config").contains("hidden"));
        assert!(reason(EntryType::Regular, b".wh.guide.md").contains("hidden"));
    }

    #[test]
    fn a_path_that_leaves_the_artifact_is_refused() {
        assert!(reason(EntryType::Regular, b"../escape.md").contains("'..'"));
        assert!(reason(EntryType::Regular, b"resources/../../escape.md").contains("'..'"));
        assert!(reason(EntryType::Directory, b"resources/..").contains("'..'"));
    }

    #[test]
    fn a_path_from_the_root_is_refused() {
        assert!(reason(EntryType::Regular, b"/etc/passwd").contains("starts with '/'"));
    }

    #[test]
    fn a_name_that_is_not_plain_is_refused() {
        assert!(reason(EntryType::Regular, b"a//b.md").contains("empty name"));
        assert!(reason(EntryType::Regular, b"a/./b.md").contains("empty name"));
        assert!(reason(EntryType::Regular, b"a\\b.md").contains("backslash"));
        assert!(reason(EntryType::Regular, b"a\nb.md").contains("control character"));
        assert!(reason(EntryType::Regular, b"a\xffb.md").contains("UTF-8"));
        // In an archive, `./` is the top folder. As the title of a blob, it names nothing.
        let blob = Layer::File {
            path: "./".to_owned(),
            bytes: Vec::new(),
        };
        assert!(of(vec![blob]).refused[0].reason.contains("no name"));
    }

    #[test]
    fn the_title_of_a_plain_blob_is_checked_as_a_path_in_an_archive_is() {
        for path in [
            "../escape.md",
            "/etc/passwd",
            ".env",
            "docs/.hidden/a.md",
            "",
        ] {
            let blob = Layer::File {
                path: path.to_owned(),
                bytes: b"x".to_vec(),
            };
            let tree = of(vec![blob]);
            assert_eq!(tree.files, [], "{path}");
            assert_eq!(tree.refused.len(), 1, "{path}");
        }
    }

    #[test]
    fn a_refusal_names_the_path_as_the_archive_writes_it() {
        let tree = of(vec![
            Tar::new()
                .entry(EntryType::Symlink, b"resources/link.md", b"")
                .layer(),
        ]);
        assert_eq!(tree.refused[0].path, "resources/link.md");
    }

    /// The paths of what one layer with these entries refuses.
    fn refused(entries: &[(EntryType, &[u8])]) -> Vec<String> {
        let mut tar = Tar::new();
        for (kind, name) in entries {
            tar = tar.entry(*kind, name, b"");
        }
        let refused = of(vec![tar.layer()]).refused;
        refused.into_iter().map(|file| file.path).collect()
    }

    #[test]
    fn a_refusal_gets_the_path_that_a_served_file_would_get() {
        // `tar -cf layer.tar -C content .` starts every name with `./`.
        for name in [
            &b"./skills/review/checklist.md"[..],
            b"skills//review/checklist.md",
            b"skills/./review/checklist.md",
            b"././skills/review//checklist.md",
        ] {
            let found = refused(&[(EntryType::Symlink, name)]);
            assert_eq!(found, ["skills/review/checklist.md"], "{name:?}");
        }
        let hidden = refused(&[(EntryType::Regular, b"./skills/review/.env")]);
        assert_eq!(hidden, ["skills/review/.env"]);
        let folder = refused(&[(EntryType::Symlink, b"./skills/review/")]);
        assert_eq!(folder, ["skills/review"]);
        let blob = Layer::File {
            path: "./skills//review/.env".to_owned(),
            bytes: Vec::new(),
        };
        assert_eq!(of(vec![blob]).refused[0].path, "skills/review/.env");
    }

    #[test]
    fn a_refusal_that_leaves_the_artifact_keeps_a_form_that_no_served_file_has() {
        let found = refused(&[
            (EntryType::Regular, b"/skills/./review//x.md"),
            (EntryType::Regular, b"./skills/review/../x.md"),
            (EntryType::Regular, b"../x.md"),
            (EntryType::Symlink, b"./"),
        ]);
        assert_eq!(
            found,
            [
                "/skills/review/x.md",
                "skills/review/../x.md",
                "../x.md",
                "."
            ]
        );
        let blob = Layer::File {
            path: String::new(),
            bytes: Vec::new(),
        };
        assert_eq!(of(vec![blob]).refused[0].path, ".");
    }

    #[test]
    fn an_archive_that_ends_too_soon_is_an_error() {
        let Layer::Archive(mut bytes) = Tar::new().file("a.md", &"long ".repeat(400)).layer()
        else {
            return;
        };
        bytes.truncate(700);
        let broken = Artifact::new(Digest::of(b"invented"), vec![Layer::Archive(bytes)]);
        assert_eq!(tree(&broken, MOST), Err(OciError::BadArchive { layer: 0 }));
    }

    #[test]
    fn bytes_that_are_no_archive_are_an_error() {
        let noise = Artifact::new(Digest::of(b"invented"), vec![Layer::Archive(vec![7; 2048])]);
        assert_eq!(tree(&noise, MOST), Err(OciError::BadArchive { layer: 0 }));
    }

    /// A name that a served file may have: not empty, not hidden, and plain.
    fn is_served_name(name: &str) -> bool {
        !name.is_empty()
            && !name.starts_with('.')
            && !name.contains('\\')
            && !name.contains(char::is_control)
    }

    /// A layer of six entries, each with a name made of parts that a path must not have.
    fn invented(next: &mut impl FnMut(usize) -> usize) -> Layer {
        const PARTS: [&[u8]; 12] = [
            b"a", b"b.md", b"/", b"/", b"..", b".", b".env", b".wh.", b"\\", b"\n", b"\xff", b"./",
        ];
        const KINDS: [EntryType; 5] = [
            EntryType::Regular,
            EntryType::Regular,
            EntryType::Directory,
            EntryType::Symlink,
            EntryType::Link,
        ];
        let mut tar = Tar::new();
        for _ in 0..6 {
            let parts = 0..=next(5);
            let name: Vec<u8> = parts
                .flat_map(|_| PARTS[next(PARTS.len())])
                .copied()
                .collect();
            tar = tar.entry(KINDS[next(KINDS.len())], &name, b"invented");
        }
        tar.layer()
    }

    #[test]
    fn invented_names_of_every_kind_never_give_a_path_that_leaves_or_is_hidden() {
        // A small generator with a fixed start, so that the test is the same on every run.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % 1024).unwrap() % below
        };
        let mut served = 0;
        for _ in 0..500 {
            let tree = of(vec![invented(&mut next), invented(&mut next)]);
            served += tree.files.len();
            for file in &tree.files {
                assert!(file.path.split('/').all(is_served_name), "{:?}", file.path);
            }
        }
        // The names are not all refused, so the test does look at served paths.
        assert!(served > 100, "{served}");
    }
}
