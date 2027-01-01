//! Mounting at run time over HTTP. The operator has to say that one copy of the program runs, and
//! every caller needs a token.

#[cfg(test)]
mod runtime_http {
    use std::fs;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStderr, Command, Stdio};

    use jsonwebtoken::jwk::Jwk;
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, get_current_timestamp};
    use mcpref_content_oci::Digest;
    use rcgen::KeyPair;
    use serde_json::{Value, json};

    /// The address that clients use, which a token names.
    const ADDRESS: &str = "http://localhost:8080/mcp";

    /// A folder for one test.
    fn folder(name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-http-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("allowed")).unwrap();
        fs::write(root.join("state.key"), "0123456789abcdef0123456789abcdef").unwrap();
        root
    }

    /// The program over HTTP with the switch, a source, the tools that write, and what the other
    /// features need, so that only what a test adds or leaves out decides.
    fn program(root: &Path, more: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        command
            .args(["http", "--listen", "127.0.0.1:0"])
            .args(["--public-url", ADDRESS])
            .args(["--allow-writes", "--audit-file"])
            .arg(root.join("audit.jsonl"))
            .args(["--allow-runtime-mounts", "--runtime-source"])
            .arg(root.join("allowed"))
            .args(more)
            .env_remove("MCPREF_MOUNT")
            .env_remove("MCPREF_MOUNTS_FILE")
            .env_remove("MCPREF_ALLOW_RUNTIME_MOUNTS")
            .env_remove("MCPREF_SINGLE_INSTANCE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // only: input
        if cfg!(feature = "input") {
            command.arg("--state-key-file").arg(root.join("state.key"));
        }
        // end: input
        command
    }

    /// How a start ended: the program listens, or it stopped with this exit code and this problem.
    #[derive(Debug, PartialEq, Eq)]
    enum Start {
        Listens,
        Stopped(Option<i32>, String, String),
    }

    /// Starts the program and reads its log until it listens or stops. A program that listens is
    /// stopped here.
    fn start(mut command: Command) -> Start {
        let mut child = command.spawn().unwrap();
        let log = BufReader::new(child.stderr.take().unwrap());
        let mut last = Value::Null;
        for line in log.lines().map_while(Result::ok) {
            last = serde_json::from_str(&line).unwrap_or_default();
            if last["event"] == "http_listening" {
                child.kill().unwrap();
                child.wait().unwrap();
                return Start::Listens;
            }
        }
        let code = child.wait().unwrap().code();
        let kind = last["type"].as_str().unwrap_or_default();
        let kind = kind.rsplit_once('#').unwrap_or_default().1.to_owned();
        let detail = last["detail"].as_str().unwrap_or_default().to_owned();
        Start::Stopped(code, kind, detail)
    }

    /// An issuer that nothing asks, because no request comes.
    const ISSUER: [&str; 2] = ["--issuer", "http://127.0.0.1:9"];

    /// Expects the refusal of the switch, and gives its detail.
    fn refusal(found: Start) -> String {
        let Start::Stopped(code, kind, detail) = found else {
            return "the program listens".to_owned();
        };
        assert_eq!(
            (code, kind.as_str()),
            (Some(2), "runtime-mounts-refused"),
            "{detail}"
        );
        detail
    }

    #[test]
    fn without_the_word_that_one_copy_runs_the_switch_is_refused_over_http() {
        let root = folder("no-word");
        let detail = refusal(start(program(&root, &ISSUER)));
        assert!(detail.contains("several copies"), "{detail}");
        // The refusal names the way out.
        assert!(detail.contains("--single-instance"), "{detail}");
    }

    #[test]
    fn with_that_word_and_without_authorization_the_switch_is_refused_over_http() {
        let root = folder("no-authorization");
        for more in [
            &["--single-instance"][..],
            &["--single-instance", "--allow-no-authorization"][..],
        ] {
            let detail = refusal(start(program(&root, more)));
            assert!(detail.contains("needs authorization"), "{more:?}: {detail}");
            assert!(detail.contains("--issuer"), "{more:?}: {detail}");
        }
    }

    #[test]
    fn with_that_word_and_authorization_the_server_starts_over_http() {
        let root = folder("both");
        let mut more = vec!["--single-instance"];
        more.extend(ISSUER);
        assert_eq!(start(program(&root, &more)), Start::Listens);
    }

    #[test]
    fn the_variable_says_that_one_copy_runs_as_the_option_does() {
        let root = folder("variable");
        // A yes reaches the next rule, which asks for authorization.
        for yes in ["true", "1", "yes"] {
            let mut command = program(&root, &[]);
            command.env("MCPREF_SINGLE_INSTANCE", yes);
            let detail = refusal(start(command));
            assert!(detail.contains("needs authorization"), "{yes}: {detail}");
        }
        for no in ["false", "0", "no"] {
            let mut command = program(&root, &ISSUER);
            command.env("MCPREF_SINGLE_INSTANCE", no);
            let detail = refusal(start(command));
            assert!(detail.contains("several copies"), "{no}: {detail}");
        }
        // A word that is neither never counts as a yes.
        let mut command = program(&root, &ISSUER);
        command.env("MCPREF_SINGLE_INSTANCE", "perhaps");
        let Start::Stopped(code, kind, _) = start(command) else {
            return assert_eq!("the program listens", "");
        };
        assert_eq!((code, kind.as_str()), (Some(2), "usage-invalid"));
    }

    /// An invented issuer on this computer. It signs tokens and serves its metadata and its key.
    struct Issuer {
        address: String,
        key: EncodingKey,
    }

    impl Issuer {
        fn start() -> Self {
            let pair = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
            let key = EncodingKey::from_ec_der(&pair.serialize_der());
            let mut public = Jwk::from_encoding_key(&key, Algorithm::ES256).unwrap();
            public.common.key_id = Some("one".to_owned());
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let metadata = json!({"issuer": address, "jwks_uri": format!("{address}/keys")});
            let keys = json!({"keys": [public]});
            std::thread::spawn(move || {
                let asked = listener.incoming().map_while(Result::ok);
                asked.for_each(|stream| answer(stream, &metadata, &keys));
            });
            Self { address, key }
        }

        /// A token for the server, with these scopes.
        fn token(&self, scope: &str) -> String {
            let mut header = Header::new(Algorithm::ES256);
            header.kid = Some("one".to_owned());
            let claims = json!({
                "iss": self.address,
                "aud": ADDRESS,
                "sub": "ana",
                "exp": get_current_timestamp() + 600,
                "scope": scope,
            });
            encode(&header, &claims, &self.key).unwrap()
        }
    }

    /// Answers one request of the server for the metadata or the keys.
    fn answer(stream: TcpStream, metadata: &Value, keys: &Value) {
        let mut stream = BufReader::new(stream);
        let mut first = String::new();
        if stream.read_line(&mut first).is_err() {
            return;
        }
        let mut line = String::new();
        while stream.read_line(&mut line).is_ok_and(|read| read > 2) {
            line.clear();
        }
        let (status, body) = match first.split(' ').nth(1) {
            Some("/.well-known/oauth-authorization-server") => ("200 OK", metadata.to_string()),
            Some("/keys") => ("200 OK", keys.to_string()),
            _ => ("404 Not Found", String::new()),
        };
        let length = body.len();
        let text = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        );
        let _ = stream.get_mut().write_all(text.as_bytes());
    }

    /// A layout in this folder with one manifest, whose layers are plain files with these paths and
    /// contents. It gives the source of a mount: the folder with the digest.
    fn layout(folder: &Path, files: &[(&str, &str)]) -> String {
        let blobs = folder.join("blobs/sha256");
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
        fs::write(
            folder.join("oci-layout"),
            r#"{"imageLayoutVersion":"1.0.0"}"#,
        )
        .unwrap();
        let index = format!(r#"{{"manifests":[{{"digest":"{manifest}"}}]}}"#);
        fs::write(folder.join("index.json"), index).unwrap();
        format!("{}@{manifest}", folder.display())
    }

    /// The program while it serves, with the one copy and this issuer.
    struct Serving {
        child: Child,
        // The program writes its log here for as long as it runs.
        _log: BufReader<ChildStderr>,
        port: u16,
    }

    impl Serving {
        fn start(root: &Path, issuer: &Issuer) -> Self {
            let more = ["--single-instance", "--issuer", &issuer.address];
            let mut child = program(root, &more).spawn().unwrap();
            let mut log = BufReader::new(child.stderr.take().unwrap());
            let port = listening(&mut log);
            Self {
                child,
                _log: log,
                port: port.try_into().unwrap(),
            }
        }

        /// Sends one request with this token, and gives the status and the whole answer.
        fn post(&self, token: &str, method: &str, mut params: Value) -> (u16, String) {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            let name = params["name"]
                .as_str()
                .map(|name| format!("Mcp-Name: {name}\r\n"));
            let name = name.unwrap_or_default();
            let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
            let body = body.to_string();
            let length = body.len();
            let text = format!(
                "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
                 Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
                 MCP-Protocol-Version: 2026-07-28\r\nAuthorization: Bearer {token}\r\n\
                 Mcp-Method: {method}\r\n{name}Content-Length: {length}\r\n\r\n{body}"
            );
            let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
            stream.write_all(text.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            let status = answer.split(' ').nth(1).unwrap_or_default();
            (status.parse().unwrap_or_default(), answer)
        }

        fn mount(&self, token: &str, source: &str) -> (u16, String) {
            let arguments = json!({"source": source, "domain": "extra"});
            let call = json!({"name": "mount_artifact", "arguments": arguments});
            self.post(token, "tools/call", call)
        }

        /// Whether the list of resources, as a caller who only reads gets it, holds this address.
        fn lists(&self, token: &str, uri: &str) -> bool {
            let (status, answer) = self.post(token, "resources/list", json!({}));
            assert_eq!(status, 200, "{answer}");
            answer.contains(uri)
        }
    }

    /// Reads the log until the program listens, and gives its port.
    fn listening(log: &mut BufReader<ChildStderr>) -> u64 {
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(log.read_line(&mut line).unwrap(), 0, "the program stopped");
            let event: Value = serde_json::from_str(&line).unwrap();
            assert!(event["type"].is_null(), "{event}");
            if event["event"] == "http_listening" {
                return event["port"].as_u64().unwrap();
            }
        }
    }

    impl Drop for Serving {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    const PAGE: &str = "---\ntitle: Travel\ndescription: How to book travel.\n---\n# Travel\n";

    #[test]
    fn over_http_a_caller_with_the_scope_for_writing_mounts_and_each_client_sees_it() {
        let root = folder("mounts");
        let source = layout(
            &root.join("allowed/extra"),
            &[("resources/travel.md", PAGE)],
        );
        let issuer = Issuer::start();
        let serving = Serving::start(&root, &issuer);
        let reader = issuer.token("mcp:read");
        assert!(!serving.lists(&reader, "content:///extra/travel.md"));

        let (status, answer) = serving.mount(&issuer.token("mcp:read mcp:write"), &source);
        assert_eq!(status, 200, "{answer}");
        assert!(answer.contains(r#""isError":false"#), "{answer}");
        // Another client, with another token, asks the one copy and sees the change.
        assert!(serving.lists(&reader, "content:///extra/travel.md"));
        let audit = fs::read_to_string(root.join("audit.jsonl")).unwrap();
        assert!(audit.contains("mount_artifact"), "{audit}");
        assert!(audit.contains("user ana"), "{audit}");
    }

    #[test]
    fn over_http_a_caller_without_the_scope_for_writing_changes_nothing() {
        let root = folder("no-scope");
        let source = layout(
            &root.join("allowed/extra"),
            &[("resources/travel.md", PAGE)],
        );
        let issuer = Issuer::start();
        let serving = Serving::start(&root, &issuer);
        let reader = issuer.token("mcp:read");

        for (tool, arguments) in [
            (
                "mount_artifact",
                json!({"source": source, "domain": "extra"}),
            ),
            ("unmount_artifact", json!({"domain": "extra"})),
        ] {
            let call = json!({"name": tool, "arguments": arguments});
            let (status, answer) = serving.post(&reader, "tools/call", call);
            assert_eq!(status, 403, "{tool}: {answer}");
            assert!(answer.contains("insufficient_scope"), "{tool}: {answer}");
            assert!(answer.contains(r#"scope="mcp:write""#), "{tool}: {answer}");
        }
        assert!(!serving.lists(&reader, "content:///extra/travel.md"));
        // The refusal came before the tool, so the tool wrote no record.
        let audit = fs::read_to_string(root.join("audit.jsonl")).unwrap_or_default();
        assert!(!audit.contains("mount_artifact"), "{audit}");
        // A word that is no token is no caller.
        let (status, answer) = serving.mount("not-a-token", &source);
        assert_eq!(status, 401, "{answer}");
    }
}
