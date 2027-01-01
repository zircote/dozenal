//! Reading an OCI layout. Every layout here is invented, and written by the test itself.

#[cfg(test)]
mod layout {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use mcpref_content_oci::{Artifact, Digest, Layer, OciError, read};

    const TAR: &str = "application/vnd.oci.image.layer.v1.tar";
    const GZIP: &str = "application/vnd.oci.image.layer.v1.tar+gzip";
    const MARKDOWN: &str = "text/markdown";
    const MOST: u64 = 1 << 20;

    /// A layout folder that a test fills.
    struct Layout(PathBuf);

    impl Layout {
        fn new(name: &str) -> Self {
            let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("blobs/sha256")).unwrap();
            fs::write(root.join("oci-layout"), r#"{"imageLayoutVersion":"1.0.0"}"#).unwrap();
            Self(root)
        }

        /// Stores a blob under the digest of its bytes.
        fn blob(&self, bytes: &[u8]) -> Digest {
            let digest = Digest::of(bytes);
            fs::write(self.0.join("blobs/sha256").join(digest.hex()), bytes).unwrap();
            digest
        }

        /// Stores a manifest with these layers, each a media type, its bytes, and its title.
        fn manifest(&self, layers: &[(&str, &[u8], Option<&str>)]) -> Digest {
            let layers: Vec<String> = layers
                .iter()
                .map(|(kind, bytes, title)| {
                    let digest = self.blob(bytes);
                    let title = title.map_or_else(String::new, annotation);
                    format!(
                        r#"{{"mediaType":"{kind}","digest":"{digest}","size":{}{title}}}"#,
                        bytes.len()
                    )
                })
                .collect();
            let manifest = format!(r#"{{"schemaVersion":2,"layers":[{}]}}"#, layers.join(","));
            self.blob(manifest.as_bytes())
        }

        /// Writes the index, with these manifests and this platform for each.
        fn index(&self, manifests: &[Digest], platform: &str) {
            let entries: Vec<String> = manifests
                .iter()
                .map(|digest| format!(r#"{{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{digest}","size":1{platform}}}"#))
                .collect();
            let index = format!(
                r#"{{"schemaVersion":2,"manifests":[{}]}}"#,
                entries.join(",")
            );
            fs::write(self.0.join("index.json"), index).unwrap();
        }

        /// Stores an index that names these manifests, as a build for several platforms makes
        /// it. Each entry is a digest and what follows it in the entry.
        fn nested(&self, manifests: &[(Digest, &str)]) -> Digest {
            let entries: Vec<String> = manifests
                .iter()
                .map(|(digest, more)| format!(r#"{{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{digest}","size":1{more}}}"#))
                .collect();
            let index = format!(
                r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[{}]}}"#,
                entries.join(",")
            );
            self.blob(index.as_bytes())
        }

        fn read(&self, digest: &Digest) -> Result<Artifact, OciError> {
            read(&self.0, digest, MOST)
        }
    }

    /// The annotation that gives a blob its path.
    fn annotation(title: &str) -> String {
        format!(r#","annotations":{{"org.opencontainers.image.title":"{title}"}}"#)
    }

    /// A tar archive with one file.
    fn archive(path: &str, content: &[u8]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_ustar();
        header.set_size(content.len().try_into().unwrap());
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, path, content).unwrap();
        builder.into_inner().unwrap()
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn a_tar_layer_is_read_with_and_without_gzip() {
        let layout = Layout::new("tar-layers");
        let plain = archive("resources/guide.md", b"an invented guide");
        let packed = archive("resources/notes.md", b"invented notes");
        let digest = layout.manifest(&[(TAR, &plain, None), (GZIP, &gzip(&packed), None)]);
        layout.index(&[digest], "");
        let artifact = layout.read(&digest).unwrap();
        assert_eq!(artifact.digest, digest);
        assert_eq!(
            artifact.layers,
            [Layer::Archive(plain), Layer::Archive(packed)]
        );
    }

    #[test]
    fn a_gzip_layer_in_several_members_is_read_to_its_end() {
        let layout = Layout::new("gzip-members");
        let whole = archive("resources/guide.md", &[b'a'; 3000]);
        let (first, second) = whole.split_at(1024);
        let packed = [gzip(first), gzip(second)].concat();
        let digest = layout.manifest(&[(GZIP, &packed, None)]);
        layout.index(&[digest], "");
        assert_eq!(
            layout.read(&digest).unwrap().layers,
            [Layer::Archive(whole)]
        );
    }

    const ARM: &str = r#","platform":{"architecture":"arm64","os":"linux"}"#;
    const AMD: &str = r#","platform":{"architecture":"amd64","os":"linux"}"#;
    const ATTESTATION: &str =
        r#","annotations":{"vnd.docker.reference.type":"attestation-manifest"}"#;

    #[test]
    fn an_index_for_several_platforms_with_the_same_layers_is_read() {
        let layout = Layout::new("nested-index");
        let layer = archive("resources/guide.md", b"an invented guide");
        let manifest = layout.manifest(&[(TAR, &layer, None)]);
        let proof = layout.manifest(&[("application/vnd.in-toto+json", b"{}", None)]);
        let digest = layout.nested(&[(manifest, ARM), (manifest, AMD), (proof, ATTESTATION)]);
        layout.index(&[digest], "");
        let artifact = layout.read(&digest).unwrap();
        assert_eq!(artifact.digest, digest);
        assert_eq!(artifact.layers, [Layer::Archive(layer)]);
    }

    #[test]
    fn an_index_whose_platforms_hold_different_layers_is_refused() {
        let layout = Layout::new("nested-index-differs");
        let one = layout.manifest(&[(TAR, &archive("a.md", b"one"), None)]);
        let other = layout.manifest(&[(TAR, &archive("a.md", b"other"), None)]);
        let digest = layout.nested(&[(one, ARM), (other, AMD)]);
        layout.index(&[digest], "");
        let error = layout.read(&digest).unwrap_err().to_string();
        assert_eq!(
            error,
            "the layout is not usable: 'the index': its manifests hold different layers: name the digest of one \
             manifest"
        );
    }

    #[test]
    fn an_index_without_a_manifest_of_content_is_refused() {
        let layout = Layout::new("nested-index-empty");
        let proof = layout.manifest(&[("application/vnd.in-toto+json", b"{}", None)]);
        let digest = layout.nested(&[(proof, ATTESTATION)]);
        layout.index(&[digest], "");
        let error = layout.read(&digest).unwrap_err().to_string();
        assert_eq!(
            error,
            "the layout is not usable: 'the index': it names no manifest with content"
        );
    }

    #[test]
    fn an_index_inside_an_index_is_refused() {
        let layout = Layout::new("nested-index-twice");
        let manifest = layout.manifest(&[(TAR, &archive("a.md", b"one"), None)]);
        let inner = layout.nested(&[(manifest, ARM)]);
        let digest = layout.nested(&[(inner, ARM)]);
        layout.index(&[digest], "");
        let error = layout.read(&digest).unwrap_err().to_string();
        assert_eq!(
            error,
            "the layout is not usable: 'the manifest': it names no layers"
        );
    }

    #[test]
    fn a_blob_that_is_one_file_is_read_with_its_title() {
        let layout = Layout::new("plain-blob");
        let digest = layout.manifest(&[(MARKDOWN, b"# An invented page", Some("docs/page.md"))]);
        layout.index(&[digest], "");
        let file = Layer::File {
            path: "docs/page.md".to_owned(),
            bytes: b"# An invented page".to_vec(),
        };
        assert_eq!(layout.read(&digest).unwrap().layers, [file]);
    }

    #[test]
    fn a_file_that_oras_pushed_with_the_tar_media_type_is_one_file() {
        let layout = Layout::new("oras-file");
        // ORAS gives a file the media type of a tar layer unless it is told another one.
        let digest = layout.manifest(&[
            (TAR, b"# An invented page", Some("guide.md")),
            (GZIP, b"not gzip at all", Some("notes.tgz")),
        ]);
        layout.index(&[digest], "");
        let files = [
            Layer::File {
                path: "guide.md".to_owned(),
                bytes: b"# An invented page".to_vec(),
            },
            Layer::File {
                path: "notes.tgz".to_owned(),
                bytes: b"not gzip at all".to_vec(),
            },
        ];
        assert_eq!(layout.read(&digest).unwrap().layers, files);
    }

    #[test]
    fn a_folder_that_oras_pushed_with_another_media_type_is_an_archive() {
        let layout = Layout::new("oras-folder-typed");
        let folder = archive("pages/guide.md", b"an invented guide");
        let title = r#"pages","io.deis.oras.content.unpack":"true"#;
        let digest =
            layout.manifest(&[("application/vnd.invented.docs", &gzip(&folder), Some(title))]);
        layout.index(&[digest], "");
        assert_eq!(
            layout.read(&digest).unwrap().layers,
            [Layer::Archive(folder)]
        );
    }

    #[test]
    fn an_index_whose_platforms_describe_one_blob_in_two_ways_is_refused() {
        let layout = Layout::new("nested-index-titles");
        let one = layout.manifest(&[(MARKDOWN, b"one blob", Some("guide.md"))]);
        let other = layout.manifest(&[(MARKDOWN, b"one blob", Some("notes.md"))]);
        let digest = layout.nested(&[(one, ARM), (other, AMD)]);
        layout.index(&[digest], "");
        let error = layout.read(&digest).unwrap_err().to_string();
        assert!(error.contains("different layers"), "{error}");
    }

    #[test]
    fn content_just_below_the_limit_is_read_with_its_manifest() {
        let layout = Layout::new("near-limit");
        let most = 64 << 10;
        let content = vec![b'a'; (64 << 10) - 16];
        let digest = layout.manifest(&[(MARKDOWN, &content, Some("a.md"))]);
        layout.index(&[digest], "");
        assert_eq!(read(&layout.0, &digest, most).unwrap().layers.len(), 1);
    }

    #[test]
    fn a_folder_with_the_tar_media_type_that_is_not_packed_is_an_archive() {
        let layout = Layout::new("oras-folder-plain");
        let folder = archive("pages/guide.md", b"an invented guide");
        let title = r#"pages","land.oras.content.unpack":"true"#;
        let digest = layout.manifest(&[(TAR, &folder, Some(title))]);
        layout.index(&[digest], "");
        assert_eq!(
            layout.read(&digest).unwrap().layers,
            [Layer::Archive(folder)]
        );
    }

    #[test]
    fn an_index_whose_platforms_differ_in_a_note_only_is_read() {
        let layout = Layout::new("nested-index-notes");
        let one = layout.manifest(&[(MARKDOWN, b"one blob", Some("guide.md"))]);
        let noted = r#"guide.md","org.invented.note":"for arm"#;
        let other = layout.manifest(&[(MARKDOWN, b"one blob", Some(noted))]);
        let digest = layout.nested(&[(one, ARM), (other, AMD)]);
        layout.index(&[digest], "");
        assert_eq!(layout.read(&digest).unwrap().layers.len(), 1);
    }

    #[test]
    fn one_blob_past_the_limit_is_not_read_although_more_is_left_for_all() {
        let layout = Layout::new("one-large-blob");
        let most = 64 << 10;
        let large = vec![b'a'; (64 << 10) + 1];
        let digest = layout.manifest(&[(MARKDOWN, &large, Some("a.md"))]);
        layout.index(&[digest], "");
        // Other bytes of the same size: the file is refused by its size, before its digest.
        let blob = layout.0.join("blobs/sha256").join(Digest::of(&large).hex());
        fs::write(&blob, vec![b'b'; large.len()]).unwrap();
        assert_eq!(
            read(&layout.0, &digest, most),
            Err(OciError::TooLarge { most })
        );
    }

    #[test]
    fn an_error_about_text_of_control_characters_stays_short() {
        let layout = Layout::new("version-escapes");
        let digest = layout.manifest(&[(MARKDOWN, b"x", Some("a.md"))]);
        layout.index(&[digest], "");
        let version = format!(r#"{{"imageLayoutVersion":"{}"}}"#, "\\u001b".repeat(500));
        fs::write(layout.0.join("oci-layout"), version).unwrap();
        let error = layout.read(&digest).unwrap_err().to_string();
        assert!(error.len() < 150, "{error}");
        let text = format!("sha256:{}", "\u{1b}".repeat(500));
        let error = text.parse::<Digest>().unwrap_err().to_string();
        assert!(error.len() < 200 && !error.contains("\\'"), "{error}");
    }

    #[test]
    fn a_folder_that_oras_pushed_is_an_archive() {
        for (name, key) in [
            ("oras-folder", "land.oras.content.unpack"),
            ("oras-folder-old", "io.deis.oras.content.unpack"),
        ] {
            let layout = Layout::new(name);
            let folder = archive("pages/guide.md", b"an invented guide");
            let title = format!(r#"pages","{key}":"true"#);
            let digest = layout.manifest(&[(GZIP, &gzip(&folder), Some(&title))]);
            layout.index(&[digest], "");
            assert_eq!(
                layout.read(&digest).unwrap().layers,
                [Layer::Archive(folder)]
            );
        }
    }

    #[test]
    fn a_layer_with_changed_data_under_its_old_digest_is_refused() {
        let layout = Layout::new("changed-layer");
        let layer = archive("resources/guide.md", b"what was approved");
        let digest = layout.manifest(&[(TAR, &layer, None)]);
        layout.index(&[digest], "");
        let changed = archive("resources/guide.md", b"what was put there");
        let expected = Digest::of(&layer);
        fs::write(layout.0.join("blobs/sha256").join(expected.hex()), &changed).unwrap();
        let found = Digest::of(&changed);
        assert_eq!(
            layout.read(&digest),
            Err(OciError::WrongDigest { expected, found })
        );
    }

    #[test]
    fn a_changed_manifest_is_refused() {
        let layout = Layout::new("changed-manifest");
        let digest = layout.manifest(&[(MARKDOWN, b"approved", Some("a.md"))]);
        layout.index(&[digest], "");
        let other = layout.manifest(&[(MARKDOWN, b"not approved", Some("a.md"))]);
        fs::copy(
            layout.0.join("blobs/sha256").join(other.hex()),
            layout.0.join("blobs/sha256").join(digest.hex()),
        )
        .unwrap();
        assert_eq!(
            layout.read(&digest),
            Err(OciError::WrongDigest {
                expected: digest,
                found: other
            })
        );
    }

    #[test]
    fn a_digest_that_the_index_does_not_name_is_refused() {
        let layout = Layout::new("not-in-index");
        let listed = layout.manifest(&[(MARKDOWN, b"listed", Some("a.md"))]);
        let hidden = layout.manifest(&[(MARKDOWN, b"not listed", Some("a.md"))]);
        layout.index(&[listed], "");
        assert_eq!(
            layout.read(&hidden),
            Err(OciError::NoManifest { digest: hidden })
        );
    }

    #[test]
    fn the_platform_of_an_entry_is_ignored() {
        let layout = Layout::new("other-platform");
        let digest = layout.manifest(&[(MARKDOWN, b"content has no platform", Some("a.md"))]);
        layout.index(
            &[digest],
            r#","platform":{"architecture":"s390x","os":"plan9"}"#,
        );
        assert_eq!(layout.read(&digest).unwrap().layers.len(), 1);
    }

    #[test]
    fn the_manifest_is_chosen_by_its_digest_among_several() {
        let layout = Layout::new("two-manifests");
        let first = layout.manifest(&[(MARKDOWN, b"first", Some("a.md"))]);
        let second = layout.manifest(&[(MARKDOWN, b"second", Some("a.md"))]);
        layout.index(&[first, second], "");
        let file = Layer::File {
            path: "a.md".to_owned(),
            bytes: b"second".to_vec(),
        };
        assert_eq!(layout.read(&second).unwrap().layers, [file]);
    }

    #[cfg(unix)]
    #[test]
    fn a_layout_that_is_read_only_is_read_and_left_as_it_was() {
        use std::os::unix::fs::PermissionsExt;

        let layout = Layout::new("read-only");
        let digest = layout.manifest(&[(MARKDOWN, b"read only", Some("a.md"))]);
        layout.index(&[digest], "");
        let folders = [
            layout.0.join("blobs/sha256"),
            layout.0.join("blobs"),
            layout.0.clone(),
        ];
        for folder in &folders {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
        }
        let before = names(&layout.0);
        let read = layout.read(&digest);
        let after = names(&layout.0);
        for folder in &folders {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(read.unwrap().layers.len(), 1);
        assert_eq!(before, after);
    }

    #[cfg(unix)]
    #[test]
    fn a_blob_that_is_a_link_is_refused() {
        let layout = Layout::new("linked-blob");
        let digest = layout.manifest(&[(MARKDOWN, b"linked", Some("a.md"))]);
        layout.index(&[digest], "");
        let blob = layout.0.join("blobs/sha256").join(digest.hex());
        let elsewhere = layout.0.join("elsewhere");
        fs::rename(&blob, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &blob).unwrap();
        let error = layout.read(&digest).unwrap_err();
        assert!(
            matches!(&error, OciError::BadLayout { reason, .. } if reason.contains("regular file")),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_the_layout_that_is_a_link_is_refused() {
        let layout = Layout::new("linked-folder");
        let digest = layout.manifest(&[(MARKDOWN, b"linked", Some("a.md"))]);
        layout.index(&[digest], "");
        let blobs = layout.0.join("blobs/sha256");
        let elsewhere = layout.0.join("elsewhere");
        fs::rename(&blobs, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &blobs).unwrap();
        let error = layout.read(&digest).unwrap_err();
        assert!(
            matches!(&error, OciError::BadLayout { reason, .. } if reason.contains("a link")),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_layout_that_is_reached_through_a_link_is_read() {
        let layout = Layout::new("linked-layout");
        let digest = layout.manifest(&[(MARKDOWN, b"reached", Some("a.md"))]);
        layout.index(&[digest], "");
        let link = layout.0.with_file_name("linked-layout-link");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&layout.0, &link).unwrap();
        assert_eq!(read(&link, &digest, MOST).unwrap().layers.len(), 1);
    }

    #[test]
    fn blobs_that_are_too_large_together_as_they_are_stored_are_refused() {
        let layout = Layout::new("large-stored");
        let manifest = layout.manifest(&[(TAR, &archive("a.md", b"small"), None)]);
        // Each blob is far below the limit. An index that names one manifest many times would
        // still make the server read and hash it each time.
        let digest = layout.nested(&[(manifest, ARM); 40]);
        layout.index(&[digest], "");
        let most = 8 << 10;
        assert_eq!(
            read(&layout.0, &digest, most),
            Err(OciError::TooLarge { most })
        );
        assert!(read(&layout.0, &digest, MOST).is_ok());
    }

    #[test]
    fn an_error_about_the_version_shows_no_control_character_and_is_short() {
        let layout = Layout::new("version-text");
        let digest = layout.manifest(&[(MARKDOWN, b"x", Some("a.md"))]);
        layout.index(&[digest], "");
        let version = format!(
            r#"{{"imageLayoutVersion":"\u001b[31m{}"}}"#,
            "9".repeat(500)
        );
        fs::write(layout.0.join("oci-layout"), version).unwrap();
        let error = layout.read(&digest).unwrap_err().to_string();
        assert!(!error.contains('\u{1b}') && error.len() < 200, "{error}");
    }

    #[test]
    fn a_layout_without_its_files_is_refused() {
        let layout = Layout::new("no-index");
        let digest = layout.manifest(&[(MARKDOWN, b"x", Some("a.md"))]);
        let error = layout.read(&digest).unwrap_err();
        assert!(
            matches!(&error, OciError::BadLayout { file, .. } if file == "index.json"),
            "{error}"
        );
        fs::remove_file(layout.0.join("oci-layout")).unwrap();
        let error = layout.read(&digest).unwrap_err();
        assert!(
            matches!(&error, OciError::BadLayout { file, .. } if file == "oci-layout"),
            "{error}"
        );
    }

    #[test]
    fn a_layout_of_another_version_is_refused() {
        let layout = Layout::new("other-version");
        let digest = layout.manifest(&[(MARKDOWN, b"x", Some("a.md"))]);
        layout.index(&[digest], "");
        fs::write(
            layout.0.join("oci-layout"),
            r#"{"imageLayoutVersion":"2.0.0"}"#,
        )
        .unwrap();
        let error = layout.read(&digest).unwrap_err();
        assert!(error.to_string().contains("2.0.0"), "{error}");
    }

    #[test]
    fn an_error_about_json_does_not_repeat_the_file() {
        let layout = Layout::new("bad-json");
        let digest = layout.manifest(&[(MARKDOWN, b"x", Some("a.md"))]);
        fs::write(
            layout.0.join("index.json"),
            r#"{"manifests": "a marked secret"}"#,
        )
        .unwrap();
        let error = layout.read(&digest).unwrap_err().to_string();
        assert!(error.contains("index.json"), "{error}");
        assert!(!error.contains("marked secret"), "{error}");
    }

    #[test]
    fn a_layer_that_is_neither_tar_nor_a_named_file_is_refused() {
        let layout = Layout::new("unknown-layers");
        for (kind, bytes, word) in [
            (MARKDOWN, b"no title".to_vec(), "annotation"),
            (
                "application/vnd.oci.image.layer.v1.tar+zstd",
                b"zstd".to_vec(),
                "zstd",
            ),
            (GZIP, b"not gzip at all".to_vec(), "gzip"),
        ] {
            let digest = layout.manifest(&[(kind, &bytes, None)]);
            layout.index(&[digest], "");
            let error = layout.read(&digest).unwrap_err();
            assert!(
                matches!(&error, OciError::BadLayer { reason, .. } if reason.contains(word)),
                "{error}"
            );
        }
    }

    #[test]
    fn a_small_layer_that_unpacks_past_the_limit_is_refused() {
        let layout = Layout::new("unpacks-large");
        let packed = gzip(&vec![0; 4 << 20]);
        assert!(packed.len() < 1 << 16, "{}", packed.len());
        let digest = layout.manifest(&[(GZIP, &packed, None)]);
        layout.index(&[digest], "");
        assert_eq!(layout.read(&digest), Err(OciError::TooLarge { most: MOST }));
    }

    #[test]
    fn layers_that_are_too_large_together_are_refused() {
        let layout = Layout::new("large-together");
        let half = vec![b'a'; 600 << 10];
        let other = vec![b'b'; 600 << 10];
        let digest = layout.manifest(&[
            (MARKDOWN, &half, Some("a.md")),
            (MARKDOWN, &other, Some("b.md")),
        ]);
        layout.index(&[digest], "");
        assert!(matches!(
            layout.read(&digest),
            Err(OciError::TooLarge { .. })
        ));
    }

    #[test]
    fn a_file_of_the_layout_past_the_limit_is_not_read() {
        let layout = Layout::new("large-blob");
        let digest = layout.manifest(&[(MARKDOWN, &vec![b'a'; 2 << 20], Some("a.md"))]);
        layout.index(&[digest], "");
        assert_eq!(layout.read(&digest), Err(OciError::TooLarge { most: MOST }));
    }

    /// Every path under a folder, sorted.
    #[cfg(unix)]
    fn names(folder: &Path) -> Vec<PathBuf> {
        let mut found = vec![folder.to_owned()];
        let mut at = 0;
        while at < found.len() {
            if found[at].is_dir() {
                let inside = fs::read_dir(&found[at]).unwrap();
                found.extend(inside.map(|entry| entry.unwrap().path()));
            }
            at += 1;
        }
        found.sort();
        found
    }
}
