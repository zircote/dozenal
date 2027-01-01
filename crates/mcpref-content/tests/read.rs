//! Reading a content folder.

#[cfg(test)]
mod read {
    use std::fs;
    use std::path::{Path, PathBuf};

    use mcpref_content::{Reading, Refused, check, read};

    /// A new folder for one test, with these files.
    fn content(name: &str, files: &[&str]) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
        root
    }

    fn paths(reading: &Reading) -> Vec<&str> {
        reading
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect()
    }

    fn only(refused: &[Refused]) -> (&str, &str) {
        assert_eq!(refused.len(), 1, "{refused:?}");
        (&refused[0].path, &refused[0].reason)
    }

    #[test]
    fn a_refused_file_has_the_name_that_the_operator_knows() {
        let path = |path: &str| mcpref_content::Refused::new(path, "bad").path;
        assert_eq!(path("it's \"new\".md"), "it's \"new\".md");
        assert_eq!(path("a\n\u{202e}b.md"), "a\\n\\u{202e}b.md");
    }

    #[test]
    fn every_file_is_read_whole_and_in_order() {
        let root = content(
            "order",
            &["docs/b/2.md", "docs/a.md", "docs/b/1.md", "other/c.md"],
        );
        let reading = read(&root, "docs");
        assert_eq!(paths(&reading), ["a.md", "b/1.md", "b/2.md"]);
        assert_eq!(reading.files[1].bytes, b"docs/b/1.md");
        assert_eq!(reading.refused, []);
    }

    #[test]
    fn no_folder_means_no_content() {
        let root = content("none", &[]);
        assert_eq!(read(&root, "docs"), Reading::default());
    }

    #[test]
    fn a_hidden_file_or_folder_is_refused() {
        let root = content("hidden", &["docs/.env", "docs/.git/config", "docs/a.md"]);
        let reading = read(&root, "docs");
        assert_eq!(paths(&reading), ["a.md"]);
        let refused: Vec<_> = reading.refused.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(refused, ["docs/.env", "docs/.git"]);
        assert!(reading.refused[0].reason.contains("dot"));
    }

    #[test]
    fn a_file_in_place_of_a_folder_is_refused() {
        let root = content("file", &["docs"]);
        let reading = read(&root, "docs");
        assert_eq!(only(&reading.refused), ("docs", "it has to be a folder"));
    }

    #[test]
    fn a_folder_that_the_server_cannot_serve_is_refused() {
        let root = content("unknown", &["docs/a.md", "dcos/a.md", "README.md"]);
        let refused = check(&root, &["docs", "prompts"]);
        let names: Vec<_> = refused.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(names, ["README.md", "dcos"]);
        assert_eq!(refused[1].reason, "this server serves only: docs, prompts");
        assert_eq!(check(&root, &["docs", "dcos", "README.md"]), []);
    }

    #[test]
    fn a_content_folder_that_does_not_exist_is_refused() {
        let root = content("missing", &[]).join("nothing");
        let refused = check(&root, &["docs"]);
        assert_eq!(only(&refused).0, ".");
    }

    #[cfg(unix)]
    mod unix {
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::process::Command;

        use super::*;

        #[test]
        fn a_link_is_refused_and_not_followed() {
            let root = content("links", &["docs/a.md", "secret/key"]);
            symlink("../secret/key", root.join("docs/file")).unwrap();
            symlink("../secret", root.join("docs/folder")).unwrap();
            symlink("a.md", root.join("docs/inside")).unwrap();
            symlink("nowhere", root.join("docs/z")).unwrap();
            let reading = read(&root, "docs");
            assert_eq!(paths(&reading), ["a.md"]);
            let refused: Vec<_> = reading.refused.iter().map(|x| x.path.as_str()).collect();
            assert_eq!(
                refused,
                ["docs/file", "docs/folder", "docs/inside", "docs/z"]
            );
            assert!(
                reading
                    .refused
                    .iter()
                    .all(|x| x.reason.contains("symbolic link"))
            );
        }

        #[test]
        fn a_kind_that_is_a_link_is_refused() {
            let root = content("top-link", &["secret/key"]);
            symlink("secret", root.join("docs")).unwrap();
            let reading = read(&root, "docs");
            assert_eq!(paths(&reading), Vec::<&str>::new());
            assert!(only(&reading.refused).1.contains("symbolic link"));
        }

        /// Opening a pipe would wait for ever.
        #[test]
        fn a_special_file_is_refused() {
            let root = content("pipe", &["docs/a.md"]);
            let made = Command::new("mkfifo").arg(root.join("docs/pipe")).status();
            assert!(made.unwrap().success());
            let reading = read(&root, "docs");
            assert_eq!(paths(&reading), ["a.md"]);
            assert_eq!(
                only(&reading.refused),
                ("docs/pipe", "it is a special file")
            );
        }

        #[test]
        fn a_name_with_a_control_character_is_refused_and_escaped() {
            let root = content("control", &["docs/a\nb.md"]);
            let reading = read(&root, "docs");
            assert_eq!(paths(&reading), Vec::<&str>::new());
            assert_eq!(only(&reading.refused).0, "docs/a\\nb.md");
        }

        #[test]
        fn a_read_only_folder_is_enough() {
            let root = content("read-only", &["docs/a.md"]);
            let folder = root.join("docs");
            fs::set_permissions(folder.join("a.md"), PermissionsExt::from_mode(0o444)).unwrap();
            fs::set_permissions(&folder, PermissionsExt::from_mode(0o555)).unwrap();
            let reading = read(&root, "docs");
            fs::set_permissions(&folder, PermissionsExt::from_mode(0o755)).unwrap();
            assert_eq!(paths(&reading), ["a.md"]);
            assert_eq!(reading.refused, []);
        }
    }
}
