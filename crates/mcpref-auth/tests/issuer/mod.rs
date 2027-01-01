//! An invented issuer, on this computer.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use jsonwebtoken::jwk::Jwk;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, get_current_timestamp};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer as Authority, KeyPair};
use rustls::pki_types::PrivateKeyDer;
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};

/// The address of the server that the tokens are for.
pub const SERVER: &str = "https://mcp.example.com/mcp";

/// Signs tokens.
pub struct Signer {
    id: &'static str,
    key: EncodingKey,
}

impl Signer {
    pub fn new(id: &'static str) -> Self {
        let pair = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
        let key = EncodingKey::from_ec_der(&pair.serialize_der());
        Self { id, key }
    }

    /// What the issuer publishes about the key.
    pub fn public(&self) -> Value {
        let mut key = Jwk::from_encoding_key(&self.key, Algorithm::ES256).unwrap();
        key.common.key_id = Some(self.id.to_owned());
        serde_json::to_value(key).unwrap()
    }

    pub fn header(&self) -> Header {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.id.to_owned());
        header
    }

    pub fn sign(&self, claims: &Value) -> String {
        self.sign_as(&self.header(), claims)
    }

    pub fn sign_as(&self, header: &Header, claims: &Value) -> String {
        encode(header, claims, &self.key).unwrap()
    }
}

type Pages = Arc<Mutex<BTreeMap<String, Value>>>;

/// Serves the metadata and the keys.
pub struct FakeIssuer {
    pub address: String,
    pages: Pages,
    asked: Arc<AtomicUsize>,
}

impl FakeIssuer {
    /// An issuer at `path`, with this key.
    pub fn start(path: &str, signer: &Signer) -> Self {
        Self::serve("http://127.0.0.1", path, signer, None)
    }

    /// The same over HTTPS, and the certificate of the authority behind it, in PEM form.
    pub fn start_https(signer: &Signer) -> (Self, String) {
        let (config, root) = certificates();
        let issuer = Self::serve("https://localhost", "", signer, Some(Arc::new(config)));
        (issuer, root)
    }

    fn serve(origin: &str, path: &str, signer: &Signer, tls: Option<Arc<ServerConfig>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let issuer = Self {
            address: format!("{origin}:{port}{path}"),
            pages: Pages::default(),
            asked: Arc::default(),
        };
        let metadata = issuer.metadata();
        issuer.publish(
            &format!("/.well-known/oauth-authorization-server{path}"),
            metadata,
        );
        issuer.publish("/keys", json!({ "keys": [signer.public()] }));
        let (pages, asked) = (Arc::clone(&issuer.pages), Arc::clone(&issuer.asked));
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                asked.fetch_add(1, Ordering::SeqCst);
                let config = tls.clone();
                let secure = config.map(|config| ServerConnection::new(config).unwrap());
                match secure {
                    None => answer(stream, &pages),
                    Some(secure) => answer(StreamOwned::new(secure, stream), &pages),
                }
            }
        });
        issuer
    }

    pub fn metadata(&self) -> Value {
        let origin = self.address.splitn(4, '/').take(3).collect::<Vec<_>>();
        json!({ "issuer": self.address, "jwks_uri": format!("{}/keys", origin.join("/")) })
    }

    pub fn publish(&self, path: &str, page: Value) {
        self.pages.lock().unwrap().insert(path.to_owned(), page);
    }

    pub fn remove(&self, path: &str) {
        self.pages.lock().unwrap().remove(path);
    }

    /// How many connections the server made.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    /// What a good token says.
    pub fn claims(&self) -> Value {
        json!({
            "iss": self.address,
            "aud": SERVER,
            "sub": "ana",
            "exp": get_current_timestamp() + 600,
            "scope": "mcp:read",
        })
    }
}

/// Answers one request. A client that gives up, such as one that does not trust the certificate, is no fault.
fn answer(stream: impl Read + Write, pages: &Pages) {
    let mut stream = BufReader::new(stream);
    let mut first = String::new();
    if stream.read_line(&mut first).is_err() {
        return;
    }
    let mut line = String::new();
    while stream.read_line(&mut line).is_ok_and(|read| read > 2) {
        line.clear();
    }
    let path = first.split(' ').nth(1).unwrap_or_default();
    let page = pages.lock().unwrap().get(path).cloned();
    let (status, body) = match page {
        // A page that is only text stands for a redirect to that address.
        Some(Value::String(to)) => (format!("302 Found\r\nLocation: {to}"), String::new()),
        Some(page) => ("200 OK".to_owned(), page.to_string()),
        None => ("404 Not Found".to_owned(), String::new()),
    };
    let length = body.len();
    let text =
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}");
    let _ = stream.get_mut().write_all(text.as_bytes());
    let _ = stream.get_mut().flush();
}

fn certificates() -> (ServerConfig, String) {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let root = params.self_signed(&key).unwrap().pem();
    let authority = Authority::new(params, key);
    let key = KeyPair::generate().unwrap();
    let own = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    let own = own.signed_by(&key, &authority).unwrap();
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
