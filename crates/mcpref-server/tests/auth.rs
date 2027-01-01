//! The program with authorization turned on. `mcpref-auth` tests which tokens count.

#[cfg(test)]
mod auth {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Command, Stdio};

    use mcpref_core::{Identity, ServerBuilder};
    use mcpref_server::features::auth::Extensions;
    use mcpref_server::{App, Feature};
    use rmcp::ServerHandler;
    use serde_json::Value;

    const PUBLIC: [&str; 2] = ["--public-url", "https://mcp.example.com/mcp"];
    const ISSUER: [&str; 2] = ["--issuer", "https://login.example.com"];

    // only: input
    /// Written once, because another test could read it at the same time.
    static KEY: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| {
        let key = concat!(env!("CARGO_TARGET_TMPDIR"), "/key-auth");
        std::fs::write(key, "a".repeat(32)).unwrap();
        key
    });
    // end: input

    fn program(more: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_mcpref-server"));
        command
            .args(["http", "--listen", "127.0.0.1:0"])
            .args(more)
            .stderr(Stdio::piped());
        // only: input
        if cfg!(feature = "input") {
            command.args(["--state-key-file", *KEY]);
        }
        // end: input
        command
    }

    fn send(port: u64, text: &str) -> String {
        let port = u16::try_from(port).unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let end = "Host: mcp.example.com\r\nConnection: close\r\n\r\n";
        write!(stream, "{text} HTTP/1.1\r\n{end}").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn a_caller_without_a_token_learns_where_to_get_one() {
        let options = [&PUBLIC[..], &ISSUER, &["--scope", "mcp:read"]].concat();
        let mut child = program(&options).spawn().unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap()).lines();
        let port = log.find_map(|line| {
            let event: Value = serde_json::from_str(&line.unwrap()).unwrap();
            event["port"].as_u64()
        });
        let port = port.unwrap();
        let refused = send(port, "POST /mcp");
        assert!(refused.starts_with("HTTP/1.1 401 "), "{refused}");
        let place = "https://mcp.example.com/.well-known/oauth-protected-resource/mcp";
        let challenge = format!("Bearer resource_metadata=\"{place}\", scope=\"mcp:read\"");
        assert!(refused.contains(&challenge), "{refused}");
        let metadata = send(port, "GET /.well-known/oauth-protected-resource/mcp");
        assert!(
            metadata.contains("\"https://login.example.com\""),
            "{metadata}"
        );
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// The extensions that a server with these options lists.
    fn listed(options: &[&str]) -> Vec<String> {
        let app = App::new("com.example", "mcpref", "A sample", "1.0.0");
        let matches = app.command().try_get_matches_from(options);
        let matches = matches.unwrap();
        let (_, matches) = matches.subcommand().unwrap();
        let identity = Identity::new("com.example", "test", "1.0.0", "A test").unwrap();
        let builder = Extensions.add(&app, matches, ServerBuilder::new(identity));
        let info = builder.unwrap().build().unwrap().get_info();
        let found = info.capabilities.extensions.unwrap_or_default();
        found.into_keys().collect()
    }

    #[test]
    fn an_extension_is_listed_only_when_it_is_on() {
        let on = [&["mcpref", "http"][..], &PUBLIC, &ISSUER].concat();
        let program = "io.modelcontextprotocol/oauth-client-credentials";
        let company = "io.modelcontextprotocol/enterprise-managed-authorization";
        let with = |more: &[&'static str]| listed(&[&on[..], more].concat());
        assert_eq!(with(&[]), [""; 0]);
        assert_eq!(with(&["--client-credentials"]), [program]);
        assert_eq!(with(&["--enterprise-managed"]), [company]);
        let both = with(&["--client-credentials", "--enterprise-managed"]);
        assert_eq!(both, [company, program]);
        // only: stdio
        #[cfg(feature = "stdio")]
        assert_eq!(listed(&["mcpref", "stdio"]), [""; 0]);
        // end: stdio
    }

    #[test]
    fn options_that_do_not_fit_together_are_refused() {
        let wrong = concat!(env!("CARGO_TARGET_TMPDIR"), "/not-a-certificate");
        std::fs::write(wrong, "no").unwrap();
        let with = |more: [&'static str; 2]| [&PUBLIC[..], &ISSUER, &more].concat();
        let cases = [
            (ISSUER.to_vec(), 2, "#usage-invalid"),
            (vec!["--client-credentials"], 2, "#usage-invalid"),
            (vec!["--enterprise-managed"], 2, "#usage-invalid"),
            (
                [&PUBLIC[..], &["--scope", "a"]].concat(),
                2,
                "#usage-invalid",
            ),
            (with(["--scope", "a b"]), 2, "#usage-invalid"),
            (
                with(["--issuer", "http://login.example.com"]),
                2,
                "#usage-invalid",
            ),
            (with(["--ca-file", wrong]), 4, "#certificates-invalid"),
            (
                with(["--ca-file", "/no/such/file"]),
                4,
                "#certificates-invalid",
            ),
        ];
        for (options, code, kind) in cases {
            let output = program(&options).output().unwrap();
            let text = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(code), "{text}");
            assert!(text.contains(kind), "{text}");
        }
    }
}
