//! The check of a cosign signature in a layout.

#[cfg(test)]
mod signatures {
    use std::fs;
    use std::path::{Path, PathBuf};

    use aws_lc_rs::rand::SystemRandom;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use mcpref_content_oci::{Digest, Key, Limits, Mount, Mounts, OciError, Tree};

    /// A layout that cosign 3.1.7 saved, with a signature that it made. Its public key is beside it.
    const SAVED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cosign-3.1.7");
    /// The digest of the artifact in that layout.
    const SAVED_DIGEST: &str =
        "sha256:ed6c036cded2bfe1173dac3942b2772a4bc2e9c0b55c12d3cc70e24260dbd506";

    /// What every public key on the curve P-256 starts with, in DER.
    const P256: [u8; 26] = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08,
        0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
    ];

    /// A key pair that is made for one test and never stored.
    struct Signer(EcdsaKeyPair);

    impl Signer {
        fn new() -> Self {
            Self(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap())
        }

        /// The public key as `cosign generate-key-pair` writes it.
        fn pem(&self) -> String {
            let der = [&P256[..], self.0.public_key().as_ref()].concat();
            format!(
                "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
                STANDARD.encode(der)
            )
        }

        /// The signature over these bytes, as cosign writes it into an annotation.
        fn sign(&self, bytes: &[u8]) -> String {
            let signature = self.0.sign(&SystemRandom::new(), bytes).unwrap();
            STANDARD.encode(signature.as_ref())
        }
    }

    /// The payload that cosign signs for an artifact with this digest.
    fn payload(digest: &str) -> String {
        format!(
            r#"{{"critical":{{"identity":{{"docker-reference":"registry.example/team/pack"}},"image":{{"docker-manifest-digest":"{digest}"}},"type":"cosign container image signature"}},"optional":null}}"#
        )
    }

    /// A layout under construction, in a folder for one test.
    struct Layout {
        folder: PathBuf,
        /// The entries of `index.json`.
        entries: Vec<String>,
    }

    impl Layout {
        fn new(name: &str) -> Self {
            let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("signatures-{name}"));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("blobs/sha256")).unwrap();
            fs::write(
                folder.join("oci-layout"),
                r#"{"imageLayoutVersion":"1.0.0"}"#,
            )
            .unwrap();
            Self {
                folder,
                entries: Vec::new(),
            }
        }

        fn store(&self, bytes: &[u8]) -> Digest {
            let digest = Digest::of(bytes);
            fs::write(self.folder.join("blobs/sha256").join(digest.hex()), bytes).unwrap();
            digest
        }

        /// Adds an artifact with one file, and gives its digest.
        fn artifact(&mut self) -> Digest {
            let text = self.store(b"Start with the guide.");
            let manifest = format!(
                r#"{{"schemaVersion":2,"layers":[{{"mediaType":"text/markdown","digest":"{text}","annotations":{{"org.opencontainers.image.title":"resources/start.md"}}}}]}}"#
            );
            let digest = self.store(manifest.as_bytes());
            self.entries.push(format!(
                r#"{{"digest":"{digest}","annotations":{{"kind":"dev.cosignproject.cosign/image"}}}}"#
            ));
            self.write();
            digest
        }

        /// Adds a manifest of signatures as `cosign save` writes one: each layer is a payload, with
        /// its signature in an annotation.
        fn signatures(&mut self, signed: &[(&str, String)]) {
            let layers: Vec<String> = signed
                .iter()
                .map(|(payload, signature)| {
                    let digest = self.store(payload.as_bytes());
                    format!(
                        r#"{{"mediaType":"application/vnd.dev.cosign.simplesigning.v1+json","digest":"{digest}","annotations":{{"dev.cosignproject.cosign/signature":"{signature}"}}}}"#
                    )
                })
                .collect();
            let manifest = format!(r#"{{"schemaVersion":2,"layers":[{}]}}"#, layers.join(","));
            let digest = self.store(manifest.as_bytes());
            self.entries.push(format!(
                r#"{{"digest":"{digest}","annotations":{{"kind":"dev.cosignproject.cosign/sigs"}}}}"#
            ));
            self.write();
        }

        fn write(&self) {
            let index = format!(r#"{{"manifests":[{}]}}"#, self.entries.join(","));
            fs::write(self.folder.join("index.json"), index).unwrap();
        }

        /// Writes a key file beside the layout, and gives its path.
        fn key(&self, pem: &str) -> PathBuf {
            let path = self.folder.join("cosign.pub");
            fs::write(&path, pem).unwrap();
            path
        }
    }

    /// The mount of an artifact with a key, as the operator writes it.
    fn mount(folder: &Path, digest: &str, key: &Path) -> Mount {
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source={}@{digest},domain=pack,key={}",
            folder.display(),
            key.display()
        ));
        mounts.check(&Limits::DEFAULT).unwrap().remove(0)
    }

    /// What the one way from a mount to its files gives.
    fn tree(layout: &Layout, digest: &Digest, key: &Path) -> Result<Tree, OciError> {
        Limits::DEFAULT.tree(&mount(&layout.folder, &digest.to_string(), key))
    }

    /// Why an artifact counts as not signed.
    fn reason(found: Result<Tree, OciError>) -> String {
        let fault = found.map(|tree| tree.files.len()).unwrap_err();
        assert!(matches!(fault, OciError::NotSigned { .. }), "{fault:?}");
        fault.to_string()
    }

    #[test]
    fn an_artifact_with_a_signature_by_the_key_is_read() {
        let signer = Signer::new();
        let mut layout = Layout::new("signed");
        let digest = layout.artifact();
        let payload = payload(&digest.to_string());
        layout.signatures(&[(&payload, signer.sign(payload.as_bytes()))]);
        let key = layout.key(&signer.pem());
        let tree = tree(&layout, &digest, &key).unwrap();
        assert_eq!(tree.files.len(), 1);
        assert_eq!(tree.files[0].path, "resources/start.md");
    }

    #[test]
    fn a_signature_that_cosign_made_is_accepted() {
        let saved = Path::new(SAVED);
        let found = Limits::DEFAULT.tree(&mount(saved, SAVED_DIGEST, &saved.join("cosign.pub")));
        assert_eq!(found.unwrap().files.len(), 1);
    }

    #[test]
    fn an_artifact_without_a_signature_is_refused() {
        let signer = Signer::new();
        let mut layout = Layout::new("unsigned");
        let digest = layout.artifact();
        let key = layout.key(&signer.pem());
        let found = reason(tree(&layout, &digest, &key));
        assert!(found.contains("holds no cosign signature"), "{found}");
        // A manifest of signatures without one is the same.
        layout.signatures(&[]);
        let found = reason(tree(&layout, &digest, &key));
        assert!(found.contains("holds no cosign signature"), "{found}");
    }

    #[test]
    fn a_signature_by_another_key_is_refused() {
        let (signer, other) = (Signer::new(), Signer::new());
        let mut layout = Layout::new("other-key");
        let digest = layout.artifact();
        let payload = payload(&digest.to_string());
        layout.signatures(&[(&payload, other.sign(payload.as_bytes()))]);
        let key = layout.key(&signer.pem());
        let found = reason(tree(&layout, &digest, &key));
        assert!(
            found.contains("no signature in its layout was made with the key"),
            "{found}"
        );
    }

    #[test]
    fn a_signature_for_another_digest_is_refused() {
        let signer = Signer::new();
        let mut layout = Layout::new("other-digest");
        let digest = layout.artifact();
        let payload = payload(&Digest::of(b"another artifact").to_string());
        layout.signatures(&[(&payload, signer.sign(payload.as_bytes()))]);
        let key = layout.key(&signer.pem());
        let found = reason(tree(&layout, &digest, &key));
        assert!(found.contains("signed something else"), "{found}");
    }

    #[test]
    fn a_signature_counts_only_for_the_bytes_and_the_type_that_were_signed() {
        let signer = Signer::new();
        let key_of = |layout: &Layout| layout.key(&signer.pem());
        // The payload was changed after it was signed.
        let mut layout = Layout::new("changed");
        let digest = layout.artifact();
        let original = payload(&Digest::of(b"another artifact").to_string());
        let shown = payload(&digest.to_string());
        layout.signatures(&[(&shown, signer.sign(original.as_bytes()))]);
        let found = reason(tree(&layout, &digest, &key_of(&layout)));
        assert!(
            found.contains("no signature in its layout was made with the key"),
            "{found}"
        );
        // The key signed the digest as something that is not a cosign signature of an artifact.
        let mut layout = Layout::new("other-type");
        let digest = layout.artifact();
        let other = payload(&digest.to_string()).replace("cosign container", "another");
        layout.signatures(&[(&other, signer.sign(other.as_bytes()))]);
        let found = reason(tree(&layout, &digest, &key_of(&layout)));
        assert!(found.contains("signed something else"), "{found}");
        // The signature is not base64, or is not a signature.
        let mut layout = Layout::new("no-signature-text");
        let digest = layout.artifact();
        let payload = payload(&digest.to_string());
        layout.signatures(&[(&payload, "***".to_owned()), (&payload, "AAAA".to_owned())]);
        let found = reason(tree(&layout, &digest, &key_of(&layout)));
        assert!(
            found.contains("no signature in its layout was made with the key"),
            "{found}"
        );
    }

    #[test]
    fn one_good_signature_among_others_is_enough() {
        let (signer, other) = (Signer::new(), Signer::new());
        let mut layout = Layout::new("several");
        let digest = layout.artifact();
        let payload = payload(&digest.to_string());
        layout.signatures(&[
            (&payload, other.sign(payload.as_bytes())),
            (&payload, signer.sign(payload.as_bytes())),
        ]);
        let key = layout.key(&signer.pem());
        assert_eq!(tree(&layout, &digest, &key).unwrap().files.len(), 1);
    }

    #[test]
    fn a_layout_with_too_many_signatures_is_refused() {
        let signer = Signer::new();
        let mut layout = Layout::new("many");
        let digest = layout.artifact();
        let payload = payload(&digest.to_string());
        let many: Vec<(&str, String)> = (0..65)
            .map(|_| (payload.as_str(), "AAAA".to_owned()))
            .collect();
        layout.signatures(&many);
        let key = layout.key(&signer.pem());
        let found = tree(&layout, &digest, &key).map(|tree| tree.files.len());
        let said = found.unwrap_err().to_string();
        assert!(said.contains("more than 64 signatures"), "{said}");
    }

    #[test]
    fn a_key_that_is_not_a_public_p256_key_is_refused_and_not_repeated() {
        let signer = Signer::new();
        let good = signer.pem();
        assert!(Key::pem(&good).is_ok());
        // The same key with spaces around it and other ends of lines.
        assert!(Key::pem(&format!("\r\n{}\r\n", good.replace('\n', "\r\n"))).is_ok());
        let body = |der: &[u8]| {
            format!(
                "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
                STANDARD.encode(der)
            )
        };
        // The identifier of the curve P-384 in place of P-256, and a point that is too short.
        let mut other_curve = [&P256[..], &[4; 65][..]].concat();
        other_curve[23] = 0x22;
        let short = [&P256[..], &[4; 64][..]].concat();
        let faults = [
            ("", "not a public key in PEM"),
            ("marked-secret", "not a public key in PEM"),
            (
                "-----BEGIN ENCRYPTED SIGSTORE PRIVATE KEY-----\nmarked-secret\n-----END ENCRYPTED SIGSTORE PRIVATE KEY-----\n",
                "not a public key in PEM",
            ),
            (
                "-----BEGIN PUBLIC KEY-----\nmarked-secret!\n-----END PUBLIC KEY-----\n",
                "not base64",
            ),
            (&body(&other_curve), "not an ECDSA key on the curve P-256"),
            (&body(&short), "not an ECDSA key on the curve P-256"),
            (
                &body(b"marked-secret"),
                "not an ECDSA key on the curve P-256",
            ),
        ];
        for (text, word) in faults {
            let said = Key::pem(text).unwrap_err().to_string();
            assert!(said.contains(word), "{said}");
            assert!(!said.contains("marked"), "{said}");
        }
    }

    #[test]
    fn a_key_file_that_cannot_be_read_stops_the_mount() {
        let mut layout = Layout::new("no-key-file");
        let digest = layout.artifact();
        let missing = layout.folder.join("missing.pub");
        let found = tree(&layout, &digest, &missing).map(|tree| tree.files.len());
        let said = found.unwrap_err().to_string();
        assert!(said.contains("its file cannot be read"), "{said}");
        assert!(!said.contains("missing.pub"), "{said}");
    }

    #[test]
    fn a_mount_with_a_key_that_names_no_file_is_refused() {
        let mut mounts = Mounts::default();
        let digest = Digest::of(b"invented");
        mounts.text(&format!(
            "type=oci,source=/packs/a@{digest},domain=pack,key= "
        ));
        let faults = mounts.check(&Limits::DEFAULT).unwrap_err();
        assert!(
            faults[0].to_string().contains("its key names no file"),
            "{faults:?}"
        );
    }

    #[test]
    fn a_mount_without_a_key_needs_no_signature() {
        let mut layout = Layout::new("no-key");
        let digest = layout.artifact();
        let mut mounts = Mounts::default();
        mounts.text(&format!(
            "type=oci,source={}@{digest},domain=pack",
            layout.folder.display()
        ));
        let mount = mounts.check(&Limits::DEFAULT).unwrap().remove(0);
        assert_eq!(mount.key, None);
        assert_eq!(Limits::DEFAULT.tree(&mount).unwrap().files.len(), 1);
    }
}
