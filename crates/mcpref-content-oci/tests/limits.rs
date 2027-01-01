//! The limits on what the server loads. Every layout here is invented.

#[cfg(test)]
mod limits {
    use std::fs;
    use std::path::{Path, PathBuf};

    use mcpref_content::File;
    use mcpref_content_oci::{Digest, Limits, OciError};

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
            .map(|(path, text)| layer(path, &store(text.as_bytes())))
            .collect();
        let manifest =
            store(format!(r#"{{"schemaVersion":2,"layers":[{}]}}"#, layers.join(",")).as_bytes());
        fs::write(root.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
        fs::write(
            root.join("index.json"),
            format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#),
        )
        .unwrap();
        (root, manifest)
    }

    fn layer(path: &str, digest: &Digest) -> String {
        format!(
            r#"{{"mediaType":"text/markdown","digest":"{digest}","annotations":{{"org.opencontainers.image.title":"{path}"}}}}"#
        )
    }

    #[test]
    fn the_limits_start_at_the_numbers_of_the_requirements() {
        assert_eq!(Limits::default(), Limits::new(16, 10_000, 64 << 20));
        assert_eq!(Limits::default(), Limits::DEFAULT);
    }

    #[test]
    fn a_layout_within_the_limits_is_loaded_as_files() {
        let (folder, digest) = layout(
            "within",
            &[("resources/b.md", "b"), ("resources/a.md", "a")],
        );
        let tree = Limits::DEFAULT.load(&folder, &digest).unwrap();
        assert_eq!(
            tree.files,
            [
                File::new("resources/a.md", "a"),
                File::new("resources/b.md", "b")
            ]
        );
        assert_eq!(tree.refused, []);
    }

    #[test]
    fn more_artifacts_than_the_limit_are_refused_and_a_higher_limit_allows_them() {
        assert_eq!(Limits::DEFAULT.check_mounts(16), Ok(()));
        assert_eq!(
            Limits::DEFAULT.check_mounts(17),
            Err(OciError::TooManyMounts {
                most: 16,
                found: 17
            })
        );
        assert_eq!(Limits::new(17, 1, 1).check_mounts(17), Ok(()));
    }

    #[test]
    fn more_files_than_the_limit_are_refused_and_a_higher_limit_allows_them() {
        let (folder, digest) = layout("files", &[("a.md", "a"), ("b.md", "b"), ("c.md", "c")]);
        let low = Limits::new(1, 2, 1 << 20);
        assert_eq!(
            low.load(&folder, &digest),
            Err(OciError::TooManyFiles { most: 2 })
        );
        assert_eq!(
            Limits::new(1, 3, 1 << 20)
                .load(&folder, &digest)
                .unwrap()
                .files
                .len(),
            3
        );
    }

    #[test]
    fn more_bytes_than_the_limit_are_refused_and_a_higher_limit_allows_them() {
        let text = "x".repeat(600);
        let (folder, digest) = layout("bytes", &[("a.md", &text), ("b.md", &text)]);
        let low = Limits::new(1, 10, 1000);
        assert_eq!(
            low.load(&folder, &digest),
            Err(OciError::TooLarge { most: 1000 })
        );
        assert_eq!(
            Limits::new(1, 10, 2000)
                .load(&folder, &digest)
                .unwrap()
                .files
                .len(),
            2
        );
    }
}
