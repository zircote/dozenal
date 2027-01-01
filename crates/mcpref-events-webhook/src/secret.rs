//! Signs what the server sends, as Standard Webhooks says.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use tokio::time::Instant;

/// What the client signs with. It has no `Debug`, so that it cannot get into a text by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Vec<u8>);

fn mac(key: &[u8], parts: &[&[u8]]) -> Option<Hmac<Sha256>> {
    // A key of any length works, so this never fails.
    let mut mac = Hmac::<Sha256>::new_from_slice(key).ok()?;
    for part in parts {
        mac.update(part);
    }
    Some(mac)
}

impl Secret {
    /// `None` if it is not `whsec_` and the Base64 form of 24 to 64 bytes.
    pub fn read(text: &str) -> Option<Self> {
        let bytes = STANDARD.decode(text.strip_prefix("whsec_")?).ok()?;
        (24..=64).contains(&bytes.len()).then_some(Self(bytes))
    }

    fn sign(&self, id: &str, at: i64, body: &[u8]) -> Option<String> {
        let head = format!("{id}.{at}.");
        let sum = mac(&self.0, &[head.as_bytes(), body])?.finalize();
        Some(format!("v1,{}", STANDARD.encode(sum.into_bytes())))
    }
}

/// The secret of a subscription, and for a while also the one before.
pub struct Secrets {
    now: Secret,
    before: Option<(Secret, Instant)>,
}

impl Secrets {
    pub const fn new(now: Secret) -> Self {
        Self { now, before: None }
    }

    /// Changes the secret. What is on its way can still be checked with the old one until then.
    pub fn replace(&mut self, new: Secret, until: Instant) {
        if self.now != new {
            let old = std::mem::replace(&mut self.now, new);
            self.before = Some((old, until));
        }
    }

    /// The signatures of a message, one for each secret that counts.
    pub fn sign(&self, id: &str, at: i64, body: &[u8]) -> Option<String> {
        let mut text = self.now.sign(id, at, body)?;
        let before = self.before.as_ref();
        if let Some((old, _)) = before.filter(|(_, until)| Instant::now() < *until) {
            text.push(' ');
            text.push_str(&old.sign(id, at, body)?);
        }
        Some(text)
    }
}

/// Compares two texts without telling by the time how much of them is the same.
pub fn same(expected: &str, given: &str) -> bool {
    let sums = mac(&[], &[expected.as_bytes()]).zip(mac(&[], &[given.as_bytes()]));
    sums.is_some_and(|(one, two)| one.verify(&two.finalize().into_bytes()).is_ok())
}

/// Makes texts that nobody can guess, from one random key.
pub struct Names {
    key: [u8; 32],
    count: std::sync::atomic::AtomicU64,
}

impl Names {
    /// `None` if the system gives no random numbers.
    pub fn new() -> Option<Self> {
        let mut key = [0; 32];
        getrandom::fill(&mut key).ok()?;
        let count = std::sync::atomic::AtomicU64::new(0);
        Some(Self { key, count })
    }

    /// A new one each time, of letters and digits.
    pub fn next(&self) -> String {
        let count = self
            .count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let sum = mac(&self.key, &[&count.to_be_bytes()]).map(|mac| mac.finalize().into_bytes());
        sum.map_or_else(String::new, |sum| crate::identity::hex(&sum[..16]))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use tokio::time::Instant;

    use super::{Names, Secret, Secrets, same};

    fn secret(byte: u8, length: usize) -> String {
        format!("whsec_{}", STANDARD.encode(vec![byte; length]))
    }

    #[test]
    fn the_signature_is_that_of_standard_webhooks() {
        // The example in the tests of the Standard Webhooks libraries.
        let secret = Secret::read("whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw").unwrap();
        let body = br#"{"test": 2432232314}"#;
        let signature = secret.sign("msg_p5jXN8AQM9LWM0D4loKWxJek", 1_614_265_330, body);
        let expected = "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=";
        assert_eq!(signature.as_deref(), Some(expected));
    }

    #[test]
    fn only_a_secret_of_the_right_form_counts() {
        for (length, good) in [(23, false), (24, true), (64, true), (65, false)] {
            assert_eq!(Secret::read(&secret(1, length)).is_some(), good, "{length}");
        }
        let good = secret(1, 32);
        let bare = good.trim_start_matches("whsec_").to_owned();
        for bad in ["", "whsec_", "whsec_%%%%", &bare, &good.to_uppercase()] {
            assert!(Secret::read(bad).is_none(), "{bad}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_old_secret_counts_for_a_while() {
        let read = |byte| Secret::read(&secret(byte, 32)).unwrap();
        let mut secrets = Secrets::new(read(1));
        let first = secrets.sign("a", 1, b"").unwrap();
        let minute = Duration::from_secs(60);
        secrets.replace(read(1), Instant::now() + minute);
        assert_eq!(secrets.sign("a", 1, b"").unwrap(), first);
        secrets.replace(read(2), Instant::now() + minute);
        let both = secrets.sign("a", 1, b"").unwrap();
        let (new, old) = both.split_once(' ').unwrap();
        assert_eq!(old, first);
        assert_ne!(new, first);
        tokio::time::advance(minute).await;
        assert_eq!(secrets.sign("a", 1, b"").unwrap(), new);
    }

    #[test]
    fn only_the_same_text_is_the_same() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", ""));
    }

    #[test]
    fn no_name_comes_twice() {
        let (one, two) = (Names::new().unwrap(), Names::new().unwrap());
        let all = [one.next(), one.next(), two.next(), two.next()];
        let different: std::collections::BTreeSet<_> = all.iter().collect();
        assert_eq!(different.len(), 4);
        assert!(all.iter().all(|name| name.len() == 32));
    }
}
