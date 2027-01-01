//! What the operator decides about callers.

use std::fmt;
use std::str::FromStr;

use axum::http::Uri;
use mcpref_http::PublicUrl;
use mcpref_https::is_safe;

/// Why a setting cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AuthError {
    /// The issuer is not an address that can be trusted.
    #[error(
        "give the https address of the issuer, such as https://login.example.com, with no '?' or '#'"
    )]
    Issuer,
    /// The scope holds more than one word, or a mark that a scope cannot have.
    #[error("give one scope, such as mcp:write, without spaces, quotes, or backslashes")]
    Scope,
}

/// An authorization server whose tokens count here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer(String);

impl Issuer {
    /// The address, as tokens name it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Where its metadata can be, best first.
    pub(crate) fn metadata(&self) -> Vec<String> {
        let whole = self.0.trim_end_matches('/');
        let path = self.0.parse::<Uri>().map(|uri| uri.path().to_owned());
        let path = path.unwrap_or_default();
        let path = path.trim_end_matches('/');
        let origin = whole.strip_suffix(path).unwrap_or(whole);
        let mut places = vec![
            format!("{origin}/.well-known/oauth-authorization-server{path}"),
            format!("{origin}/.well-known/openid-configuration{path}"),
        ];
        if !path.is_empty() {
            places.push(format!("{whole}/.well-known/openid-configuration"));
        }
        places
    }
}

impl FromStr for Issuer {
    type Err = AuthError;

    fn from_str(text: &str) -> Result<Self, AuthError> {
        if is_safe(text) && !text.contains(['?', '#', '@']) {
            Ok(Self(text.to_owned()))
        } else {
            Err(AuthError::Issuer)
        }
    }
}

/// Something that a token may allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope(String);

impl Scope {
    /// Its name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Scope {
    type Err = AuthError;

    fn from_str(text: &str) -> Result<Self, AuthError> {
        let fits = |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '\\');
        if !text.is_empty() && text.chars().all(fits) {
            Ok(Self(text.to_owned()))
        } else {
            Err(AuthError::Scope)
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// What the operator decides.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Whose tokens count.
    pub issuers: Vec<Issuer>,
    /// The address of this server. Clients ask for a token for exactly this.
    pub address: PublicUrl,
    /// The name of this server in tokens, where the issuer does not use the address.
    pub audience: Option<String>,
    /// What every request needs. `None` stands for any token that is made for this server.
    pub scope: Option<Scope>,
    /// What a tool that writes needs. It includes [`Self::scope`].
    pub write_scope: Scope,
}
