//! The keys that an issuer signs with.

use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use jsonwebtoken::Algorithm;
use jsonwebtoken::jwk::{AlgorithmParameters, EllipticCurve, Jwk, PublicKeyUse};
use mcpref_core::log::Event;
use mcpref_https::Https;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::Instant;

use crate::Issuer;

/// How long keys count as new. After that the server asks for them again.
const FRESH: Duration = Duration::from_hours(1);

/// How long the last keys still count while the issuer cannot be reached.
const USABLE: Duration = Duration::from_hours(24);

/// The shortest time between two looks. Otherwise anyone could make this server call the issuer as often as
/// they like, with tokens that name a key that does not exist.
const PAUSE: Duration = Duration::from_secs(10);

/// Why there is no key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoKey {
    /// The issuer has no such key.
    Unknown,
    /// The issuer cannot be reached, so nobody can say.
    Unreachable,
}

#[derive(Debug)]
struct Known {
    keys: Vec<Jwk>,
    since: Instant,
}

/// One issuer, and what it signs with.
#[derive(Debug)]
pub struct Keys {
    pub issuer: Issuer,
    https: Https,
    known: Arc<RwLock<Option<Arc<Known>>>>,
    /// When the server last looked. Only one request looks at a time, and the others wait for it.
    looked: Arc<Mutex<Option<Look>>>,
}

/// The last time that the server asked the issuer.
#[derive(Debug, Clone, Copy)]
struct Look {
    at: Instant,
    /// Whether the issuer gave its keys.
    answered: bool,
}

/// The right to look, with the last look.
type Turn = OwnedMutexGuard<Option<Look>>;

/// The part of the issuer's metadata that matters here.
#[derive(Deserialize)]
struct Metadata {
    issuer: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Value>,
}

impl Keys {
    pub fn new(issuer: Issuer, https: Https) -> Self {
        Self {
            issuer,
            https,
            known: Arc::default(),
            looked: Arc::default(),
        }
    }

    /// Finds the key that a token names. While the issuer does not answer, only one request at a time waits
    /// for it, and the others go on with the last keys.
    pub async fn find(&self, id: Option<&str>, algorithm: Algorithm) -> Result<Jwk, NoKey> {
        let key = |longest| {
            self.known(longest)
                .and_then(|one| pick(&one.keys, id, algorithm))
        };
        if let Some(key) = key(FRESH) {
            return Ok(key);
        }
        let old = key(USABLE);
        let Some(looked) = self.turn(old.is_some()).await else {
            return old.ok_or(NoKey::Unknown);
        };
        // Another request may have found it while this one waited.
        if let Some(key) = key(FRESH) {
            return Ok(key);
        }
        let answered = self.look(looked).await;
        // An issuer that is away may have a new key that this server cannot know of.
        let why = if answered {
            NoKey::Unknown
        } else {
            NoKey::Unreachable
        };
        key(USABLE).ok_or(why)
    }

    /// The right to look. A request that can go on without it does not wait.
    async fn turn(&self, can_go_on: bool) -> Option<Turn> {
        let looked = Arc::clone(&self.looked);
        match looked.try_lock_owned() {
            Ok(turn) => Some(turn),
            Err(_) if can_go_on => None,
            Err(_) => Some(Arc::clone(&self.looked).lock_owned().await),
        }
    }

    /// The last keys, unless they are older than this.
    fn known(&self, longest: Duration) -> Option<Arc<Known>> {
        let known = self.known.read().unwrap_or_else(PoisonError::into_inner);
        known
            .clone()
            .filter(|known| known.since.elapsed() < longest)
    }

    /// Asks the issuer for its keys, unless someone just did. The last ones stay if that fails. The work ends
    /// by itself, also when the client leaves, and nobody else looks until then.
    /// Says whether the issuer answered the last time.
    async fn look(&self, mut looked: Turn) -> bool {
        if let Some(last) = looked.filter(|last| last.at.elapsed() < PAUSE) {
            return last.answered;
        }
        let (https, issuer) = (self.https.clone(), self.issuer.clone());
        let known = Arc::clone(&self.known);
        let work = tokio::task::spawn_blocking(move || {
            let found = fetch(&https, &issuer);
            let since = Instant::now();
            *looked = Some(Look {
                at: since,
                answered: found.is_some(),
            });
            let Some(keys) = found else {
                Event::new("keys_unavailable").warn();
                return false;
            };
            let count = u64::try_from(keys.len()).unwrap_or(u64::MAX);
            Event::new("keys_loaded").count(count).info();
            *known.write().unwrap_or_else(PoisonError::into_inner) =
                Some(Arc::new(Known { keys, since }));
            true
        });
        work.await.unwrap_or(false)
    }
}

fn fetch(https: &Https, issuer: &Issuer) -> Option<Vec<Jwk>> {
    let mut places = issuer.metadata().into_iter();
    // Metadata that names another issuer is not this one's, whoever sent it.
    let metadata = places.find_map(|place| {
        let found = https.json::<Metadata>(&place);
        found.filter(|found| found.issuer == issuer.as_str())
    })?;
    let set = https.json::<KeySet>(&metadata.jwks_uri)?;
    // One key of a kind that this server does not know must not hide the others.
    let keys = set.keys.into_iter().map(serde_json::from_value);
    Some(keys.filter_map(Result::ok).collect())
}

/// Whether a key of this kind makes such a signature. The issuer need not say it in words.
const fn can_make(key: &Jwk, algorithm: Algorithm) -> bool {
    use Algorithm::{ES256, ES384, EdDSA, PS256, PS384, PS512, RS256, RS384, RS512};
    match &key.algorithm {
        AlgorithmParameters::RSA(_) => {
            matches!(algorithm, RS256 | RS384 | RS512 | PS256 | PS384 | PS512)
        },
        AlgorithmParameters::EllipticCurve(one) => matches!(
            (&one.curve, algorithm),
            (EllipticCurve::P256, ES256) | (EllipticCurve::P384, ES384)
        ),
        AlgorithmParameters::OctetKeyPair(_) => matches!(algorithm, EdDSA),
        _ => false,
    }
}

/// The one key that a token can mean. If a token names none and there are several, there is no answer.
fn pick(keys: &[Jwk], id: Option<&str>, algorithm: Algorithm) -> Option<Jwk> {
    let fits = |key: &&Jwk| {
        let about = &key.common;
        let signs = matches!(about.public_key_use, None | Some(PublicKeyUse::Signature));
        let named = id.is_none_or(|id| about.key_id.as_deref() == Some(id));
        let made_for = about.key_algorithm;
        let suits = made_for.is_none_or(|one| one.to_string() == format!("{algorithm:?}"));
        signs && named && suits && can_make(key, algorithm)
    };
    let mut fitting = keys.iter().filter(fits);
    let key = fitting.next()?;
    fitting.next().is_none().then(|| key.clone())
}
