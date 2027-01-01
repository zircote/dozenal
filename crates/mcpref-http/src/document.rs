//! Documents that anyone may read, such as the server card.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use axum::http::header::{
    CACHE_CONTROL, CONTENT_TYPE, ETAG, HeaderMap, HeaderValue, IF_NONE_MATCH,
};
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{MethodRouter, get};
use tower_http::cors::{Any, CorsLayer};

/// A document that anyone may read without a token, from any web page. Never put anything private in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// Where to find it, such as `/.well-known/ai-catalog.json`.
    pub path: &'static str,
    /// What it is, such as `application/json`.
    pub media_type: &'static str,
    /// The text.
    pub text: String,
}

impl Document {
    /// A mark that changes with the text. Every copy of the same program gives the same one.
    fn tag(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.text.hash(&mut hasher);
        format!("\"{:016x}\"", hasher.finish())
    }

    /// Answers with the document, or says that the reader has it already.
    pub(crate) fn route(self) -> MethodRouter {
        let tag = self.tag();
        let mut about = HeaderMap::new();
        about.insert(CONTENT_TYPE, HeaderValue::from_static(self.media_type));
        about.insert(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=3600"),
        );
        about.extend(HeaderValue::try_from(&tag).map(|tag| (ETAG, tag)));
        let kept = Arc::new((about, self.text, tag));
        let answer = move |headers: HeaderMap| {
            let (about, text, tag) = kept.as_ref();
            std::future::ready(if has(&headers, tag) {
                let mut about = about.clone();
                about.remove(CONTENT_TYPE);
                (StatusCode::NOT_MODIFIED, about).into_response()
            } else {
                (about.clone(), text.clone()).into_response()
            })
        };
        get(answer).layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods([Method::GET])
                .allow_headers([CONTENT_TYPE, IF_NONE_MATCH])
                .expose_headers([ETAG]),
        )
    }
}

/// Whether the reader names the document that it would get.
fn has(headers: &HeaderMap, tag: &str) -> bool {
    let known = headers.get_all(IF_NONE_MATCH).iter();
    let mut known = known
        .filter_map(|value| value.to_str().ok())
        .flat_map(|text| text.split(','))
        .map(str::trim);
    known.any(|one| one == "*" || one.trim_start_matches("W/") == tag)
}
