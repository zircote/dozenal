//! Reads a token, and decides what its owner may do.

use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, dangerous, decode, decode_header};
use mcpref_core::Caller;
use mcpref_core::log::Event;
use mcpref_http::{Checked, Guard, Refusal};
use mcpref_https::Https;
use serde::Deserialize;
use serde_json::json;

use crate::Settings;
use crate::keys::{Keys, NoKey};

/// The signatures that count. Each needs a key that only the issuer has, so a secret that an issuer
/// publishes by mistake signs nothing.
const ALGORITHMS: [Algorithm; 9] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

/// How many seconds the clocks of the issuer and of this server may differ.
const CLOCK_DIFFERENCE: u64 = 30;

/// The longest name of a caller, in bytes. It goes into the audit log.
const LONGEST_NAME: usize = 255;

/// Lets in whoever has a token for this server.
#[derive(Debug)]
pub struct Tokens {
    settings: Settings,
    issuers: Vec<Keys>,
}

/// Why a token does not count. The log gets the word, and the client does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// It is not a signed token of a kind that counts.
    Form,
    /// No configured issuer made it.
    Issuer,
    /// Its key is not one of the issuer's, or its signature is wrong.
    Signature,
    /// It is for another server.
    Audience,
    /// It is too old, or does not count yet.
    Time,
    /// It does not say who the caller is.
    Caller,
    /// The issuer's keys cannot be read.
    Unreachable,
}

impl Fault {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Form => "form",
            Self::Issuer => "issuer",
            Self::Signature => "signature",
            Self::Audience => "audience",
            Self::Time => "time",
            Self::Caller => "caller",
            Self::Unreachable => "unreachable",
        }
    }
}

impl From<jsonwebtoken::errors::Error> for Fault {
    fn from(error: jsonwebtoken::errors::Error) -> Self {
        match error.kind() {
            ErrorKind::MissingRequiredClaim(name) => match name.as_str() {
                "aud" => Self::Audience,
                "exp" => Self::Time,
                _ => Self::Form,
            },
            ErrorKind::InvalidAudience => Self::Audience,
            ErrorKind::InvalidIssuer => Self::Issuer,
            ErrorKind::ExpiredSignature | ErrorKind::ImmatureSignature => Self::Time,
            ErrorKind::InvalidSignature
            | ErrorKind::InvalidAlgorithm
            | ErrorKind::InvalidKeyFormat => Self::Signature,
            _ => Self::Form,
        }
    }
}

/// Who a token says it is from, before anyone has checked that.
#[derive(Deserialize)]
struct Unchecked {
    iss: Option<String>,
}

#[derive(Deserialize)]
struct Claims {
    sub: Option<String>,
    client_id: Option<String>,
    /// What `OpenID` Connect calls the client.
    azp: Option<String>,
    scope: Option<Words>,
    /// What some issuers call the scopes.
    scp: Option<Words>,
}

/// Scopes, as one text or as a list.
#[derive(Deserialize)]
#[serde(untagged)]
enum Words {
    One(String),
    Many(Vec<String>),
}

impl Words {
    fn contain(&self, scope: &str) -> bool {
        match self {
            Self::One(text) => text.split(' ').any(|word| word == scope),
            Self::Many(words) => words.iter().any(|word| word == scope),
        }
    }
}

impl Claims {
    fn allow(&self, scope: &str) -> bool {
        let mut given = [&self.scope, &self.scp].into_iter().flatten();
        given.any(|words| words.contain(scope))
    }
}

impl Tokens {
    /// Reads the issuers' keys through `https`, when the first token comes.
    pub fn new(settings: Settings, https: &Https) -> Self {
        let issuers = settings.issuers.iter().cloned();
        let issuers = issuers.map(|one| Keys::new(one, https.clone())).collect();
        Self { settings, issuers }
    }

    /// What this request needs. The scope for writing includes the other one.
    fn needed(&self, writes: bool) -> Option<&str> {
        let write = Some(&self.settings.write_scope);
        let scope = if writes {
            write
        } else {
            self.settings.scope.as_ref()
        };
        scope.map(crate::Scope::as_str)
    }

    async fn check(&self, headers: &HeaderMap, writes: bool) -> Result<Caller, Refusal> {
        let needed = self.needed(writes);
        let mut sent = headers.get_all(AUTHORIZATION).iter();
        let Some(header) = sent.next() else {
            return Err(self.refusal(StatusCode::UNAUTHORIZED, None, needed));
        };
        let token = header.to_str().ok().and_then(bearer);
        let Some(token) = token.filter(|_| sent.next().is_none()) else {
            return Err(self.refusal(StatusCode::BAD_REQUEST, Some("invalid_request"), needed));
        };
        match self.read(token).await {
            Ok((caller, claims)) => {
                let write = self.settings.write_scope.as_str();
                let allowed = |scope: &str| claims.allow(scope) || claims.allow(write);
                if needed.is_none_or(allowed) {
                    return Ok(caller);
                }
                Event::new("token_refused").subject("scope").info();
                Err(self.refusal(StatusCode::FORBIDDEN, Some("insufficient_scope"), needed))
            },
            Err(fault) => {
                Event::new("token_refused").subject(fault.as_str()).info();
                Err(if fault == Fault::Unreachable {
                    Refusal {
                        status: StatusCode::SERVICE_UNAVAILABLE,
                        challenge: None,
                    }
                } else {
                    self.refusal(StatusCode::UNAUTHORIZED, Some("invalid_token"), needed)
                })
            },
        }
    }

    async fn read(&self, token: &str) -> Result<(Caller, Claims), Fault> {
        let header = decode_header(token)?;
        // Other tokens of the same issuer, such as a grant or a logout, have a type of their own.
        let kind = header.typ.as_deref().unwrap_or("JWT").to_ascii_lowercase();
        let is_access = matches!(kind.as_str(), "jwt" | "at+jwt" | "application/at+jwt");
        if !is_access || !ALGORITHMS.contains(&header.alg) {
            return Err(Fault::Form);
        }
        // Only chooses the keys. The signature below proves it.
        let Unchecked { iss } = dangerous::insecure_decode_claims(token)?;
        let iss = iss.ok_or(Fault::Issuer)?;
        let mut issuers = self.issuers.iter();
        let keys = issuers.find(|keys| keys.issuer.as_str() == iss);
        let keys = keys.ok_or(Fault::Issuer)?;
        let key = keys.find(header.kid.as_deref(), header.alg).await;
        let key = key.map_err(|why| match why {
            NoKey::Unknown => Fault::Signature,
            NoKey::Unreachable => Fault::Unreachable,
        })?;
        let mut rules = Validation::new(header.alg);
        rules.set_required_spec_claims(&["exp", "iss", "aud"]);
        rules.set_issuer(&[keys.issuer.as_str()]);
        let audience = self.settings.audience.as_deref();
        rules.set_audience(&[audience.unwrap_or(self.settings.address.as_str())]);
        rules.validate_nbf = true;
        rules.leeway = CLOCK_DIFFERENCE;
        let key = DecodingKey::from_jwk(&key).map_err(|_| Fault::Signature)?;
        let claims = decode::<Claims>(token, &key, &rules)?.claims;
        Ok((caller(&iss, &claims)?, claims))
    }

    /// The answer to a request that may not go on, with what the client needs to do better.
    fn refusal(&self, status: StatusCode, error: Option<&str>, scope: Option<&str>) -> Refusal {
        let metadata = self.settings.address.metadata();
        let mut challenge = format!("Bearer resource_metadata=\"{metadata}\"");
        for (name, value) in [("error", error), ("scope", scope)] {
            if let Some(value) = value {
                challenge = format!("{challenge}, {name}=\"{value}\"");
            }
        }
        Refusal {
            status,
            challenge: HeaderValue::from_str(&challenge).ok(),
        }
    }
}

/// The token in the header `Authorization`.
fn bearer(header: &str) -> Option<&str> {
    let (scheme, token) = header.split_once(' ')?;
    let token = token.trim_start_matches(' ');
    let fits = |c: char| c.is_ascii_alphanumeric() || "-._~+/=".contains(c);
    let is_token = !token.is_empty() && token.chars().all(fits);
    (scheme.eq_ignore_ascii_case("bearer") && is_token).then_some(token)
}

/// Names the caller. Two issuers may know different people by the same name, so the issuer is part of it.
/// A program that got the token for itself has no user: then `sub` is missing or repeats the client.
fn caller(issuer: &str, claims: &Claims) -> Result<Caller, Fault> {
    let client = claims.client_id.as_deref().or(claims.azp.as_deref());
    let user = claims.sub.as_deref().filter(|sub| Some(*sub) != client);
    let (kind, name) = match (user, client) {
        (Some(user), _) => ("user", user),
        (None, Some(client)) => ("client", client),
        (None, None) => return Err(Fault::Caller),
    };
    if name.is_empty() || name.len() > LONGEST_NAME {
        return Err(Fault::Caller);
    }
    Ok(Caller::verified(format!("{issuer} {kind} {name}")))
}

impl Guard for Tokens {
    fn check<'a>(&'a self, headers: &'a HeaderMap, writes: bool) -> Checked<'a> {
        Box::pin(self.check(headers, writes))
    }

    fn metadata(&self) -> String {
        let settings = &self.settings;
        let issuers = settings.issuers.iter().map(crate::Issuer::as_str);
        let mut metadata = json!({
            "resource": settings.address.as_str(),
            "authorization_servers": issuers.collect::<Vec<_>>(),
            "bearer_methods_supported": ["header"],
        });
        // Only what is needed to begin. A tool that writes asks for more when it is called.
        if let Some(scope) = &settings.scope {
            metadata["scopes_supported"] = json!([scope.as_str()]);
        }
        metadata.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{ErrorKind, Fault, Https, Tokens};
    use crate::Settings;

    #[tokio::test]
    async fn the_log_says_that_a_token_names_no_issuer() {
        let settings = Settings {
            issuers: vec!["https://login.example.com".parse().unwrap()],
            address: "https://mcp.example.com/mcp".parse().unwrap(),
            audience: None,
            scope: None,
            write_scope: "mcp:write".parse().unwrap(),
        };
        let tokens = Tokens::new(settings, &Https::new(None).unwrap());
        // {"alg":"ES256","typ":"JWT"} and {"sub":"ana"}
        let (header, claims) = ("eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCJ9", "eyJzdWIiOiJhbmEifQ");
        let answer = tokens.read(&format!("{header}.{claims}.AA")).await;
        assert_eq!(answer.err(), Some(Fault::Issuer));
    }

    #[test]
    fn the_log_says_which_claim_is_missing() {
        for (claim, fault) in [("aud", Fault::Audience), ("exp", Fault::Time)] {
            let error = ErrorKind::MissingRequiredClaim(claim.to_owned());
            assert_eq!(Fault::from(jsonwebtoken::errors::Error::from(error)), fault);
        }
    }
}
