//! Where the server goes when a stranger names the address.

#[cfg(test)]
mod outside {
    use std::io::{Read, Write};
    use std::net::{IpAddr, TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use http::{Request, Uri};
    use mcpref_https::{Fault, Outside, is_public};
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    use rustls::pki_types::PrivateKeyDer;
    use rustls::{ServerConfig, ServerConnection, StreamOwned};

    /// A receiver on this computer, and how often somebody connected.
    struct Receiver {
        port: u16,
        root: String,
        asked: Arc<AtomicUsize>,
    }

    fn certificates() -> (ServerConfig, String) {
        let authority_key = KeyPair::generate().unwrap();
        let mut authority = CertificateParams::new(Vec::new()).unwrap();
        authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root = authority.self_signed(&authority_key).unwrap().pem();
        let key = KeyPair::generate().unwrap();
        let own = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
        let own = own
            .signed_by(&key, &Issuer::new(authority, authority_key))
            .unwrap();
        let key = PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![own.der().clone()], key)
            .unwrap();
        (config, root)
    }

    fn serve(config: &Arc<ServerConfig>, stream: TcpStream, answer: &str, count: &AtomicUsize) {
        count.fetch_add(1, Ordering::SeqCst);
        let secure = ServerConnection::new(Arc::clone(config)).unwrap();
        let mut stream = StreamOwned::new(secure, stream);
        // A client that does not trust the certificate leaves here.
        if stream.read(&mut [0; 4096]).is_ok() {
            let _ = stream.write_all(answer.as_bytes());
            stream.conn.send_close_notify();
            let _ = stream.flush();
        }
    }

    impl Receiver {
        /// Gives this answer to everybody.
        fn start(answer: String) -> Self {
            let (config, root) = certificates();
            let config = Arc::new(config);
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let asked = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&asked);
            std::thread::spawn(move || {
                let streams = listener.incoming().map_while(Result::ok);
                streams.for_each(|stream| serve(&config, stream, &answer, &count));
            });
            Self { port, root, asked }
        }

        fn url(&self) -> Uri {
            format!("https://localhost:{}/hook", self.port)
                .parse()
                .unwrap()
        }

        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }
    }

    fn answer(status: &str, headers: &str, body: &str) -> String {
        let length = body.len();
        format!(
            "HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )
    }

    fn post(url: &Uri) -> Request<Vec<u8>> {
        Request::post(url).body(b"{}".to_vec()).unwrap()
    }

    fn anywhere(_: IpAddr) -> bool {
        true
    }

    #[test]
    fn an_address_inside_is_never_connected_to() {
        let inside = Receiver::start(answer("200 OK", "", ""));
        let outside = Outside::new(Some(inside.root.as_bytes()), is_public).unwrap();
        for host in ["localhost", "127.0.0.1", "2130706433", "0x7f.1", "[::1]"] {
            let url = format!("https://{host}:{}/hook", inside.port);
            let url: Uri = url.parse().unwrap();
            assert_eq!(outside.check(&url), Err(Fault::Unreachable), "{host}");
            let sent = outside.send(post(&url));
            assert_eq!(sent, Err(Fault::Unreachable), "{host}");
        }
        assert_eq!(inside.asked(), 0);
    }

    #[test]
    fn an_allowed_address_gets_the_request() {
        let receiver = Receiver::start(answer("202 Accepted", "", "thanks"));
        let outside = Outside::new(Some(receiver.root.as_bytes()), anywhere).unwrap();
        assert_eq!(outside.check(&receiver.url()), Ok(()));
        assert_eq!(receiver.asked(), 0);
        let reply = outside.send(post(&receiver.url())).unwrap();
        assert_eq!((reply.status, reply.body.as_slice()), (202, &b"thanks"[..]));
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let target = Receiver::start(answer("200 OK", "", ""));
        let to = format!("location: {}\r\n", target.url());
        for status in ["302 Found", "307 Temporary Redirect"] {
            let receiver = Receiver::start(answer(status, &to, ""));
            let outside = Outside::new(Some(receiver.root.as_bytes()), anywhere).unwrap();
            let sent = outside.send(post(&receiver.url()));
            assert!(sent.is_ok_and(|reply| status.starts_with(&reply.status.to_string())));
        }
        assert_eq!(target.asked(), 0);
    }

    #[test]
    fn only_a_safe_connection_counts() {
        let receiver = Receiver::start(answer("200 OK", "", ""));
        let outside = Outside::new(None, anywhere).unwrap();
        assert_eq!(outside.send(post(&receiver.url())), Err(Fault::Tls));
        let plain = TcpListener::bind("127.0.0.1:0").unwrap();
        plain.set_nonblocking(true).unwrap();
        let url = format!("http://{}/hook", plain.local_addr().unwrap());
        assert!(outside.send(post(&url.parse().unwrap())).is_err());
        assert!(plain.accept().is_err(), "it connected without encryption");
    }

    #[test]
    fn a_long_answer_is_not_kept() {
        let receiver = Receiver::start(answer("200 OK", "", &"x".repeat(20_000)));
        let outside = Outside::new(Some(receiver.root.as_bytes()), anywhere).unwrap();
        let reply = outside.send(post(&receiver.url())).unwrap();
        assert_eq!((reply.status, reply.body.len()), (200, 0));
    }

    #[test]
    fn a_silent_receiver_does_not_hold_the_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/hook", listener.local_addr().unwrap());
        let outside = Outside::new(None, anywhere).unwrap();
        let sent = outside.send(post(&url.parse().unwrap()));
        assert_eq!(sent, Err(Fault::TimedOut));
    }

    #[test]
    fn only_the_public_internet_is_public() {
        let public = [
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.0",
            "172.15.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "198.17.0.1",
            "223.255.255.255",
            "2606:4700::1111",
            "2001:200::1",
            "::ffff:1.1.1.1",
            "64:ff9b::101:101",
        ];
        let special = [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::7f00:1",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "64:ff9b:1::1",
            "100::1",
            "2001::1",
            "2001:2::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
            "5f00::1",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "ff02::1",
        ];
        for text in public {
            assert!(is_public(text.parse().unwrap()), "{text}");
        }
        for text in special {
            assert!(!is_public(text.parse().unwrap()), "{text}");
        }
    }
}
