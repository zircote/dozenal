//! Which tokens count, and what a client is told about the others.

#[cfg(test)]
mod issuer;

#[cfg(test)]
mod tokens {
    use std::time::Duration;

    use axum::http::header::AUTHORIZATION;
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode, get_current_timestamp};
    use mcpref_auth::{AuthError, Issuer, Scope, Settings, Tokens};
    use mcpref_core::Caller;
    use mcpref_http::{Guard, Refusal};
    use mcpref_https::Https;
    use serde_json::{Value, json};

    use super::issuer::{FakeIssuer, SERVER, Signer};

    const METADATA: &str = "https://mcp.example.com/.well-known/oauth-protected-resource/mcp";

    fn settings(issuer: &FakeIssuer) -> Settings {
        Settings {
            issuers: vec![issuer.address.parse().unwrap()],
            address: SERVER.parse().unwrap(),
            audience: None,
            scope: Some("mcp:read".parse().unwrap()),
            write_scope: "mcp:write".parse().unwrap(),
        }
    }

    fn guard(settings: Settings) -> Tokens {
        Tokens::new(settings, &Https::new(None).unwrap())
    }

    /// An issuer, its key, and a server that accepts its tokens.
    fn start() -> (FakeIssuer, Signer, Tokens) {
        let signer = Signer::new("one");
        let issuer = FakeIssuer::start("", &signer);
        let tokens = guard(settings(&issuer));
        (issuer, signer, tokens)
    }

    fn sent(header: &str) -> HeaderMap {
        HeaderMap::from_iter([(AUTHORIZATION, HeaderValue::from_str(header).unwrap())])
    }

    async fn send(tokens: &Tokens, token: &str, writes: bool) -> Result<Caller, Refusal> {
        let headers = sent(&format!("Bearer {token}"));
        Guard::check(tokens, &headers, writes).await
    }

    fn challenge(refusal: &Refusal) -> &str {
        refusal.challenge.as_ref().unwrap().to_str().unwrap()
    }

    fn is_forbidden(refusal: &Refusal) -> bool {
        refusal.status == StatusCode::FORBIDDEN
    }

    /// What a client is told when its token lacks this scope.
    fn short_of(scope: &str) -> String {
        format!(
            "Bearer resource_metadata=\"{METADATA}\", error=\"insufficient_scope\", scope=\"{scope}\""
        )
    }

    #[tokio::test]
    async fn a_good_token_names_its_user_and_the_issuer() {
        let (issuer, signer, tokens) = start();
        let caller = send(&tokens, &signer.sign(&issuer.claims()), false).await;
        let name = format!("{} user ana", issuer.address);
        assert_eq!(caller, Ok(Caller::verified(name)));
    }

    #[tokio::test]
    async fn a_token_without_a_user_names_its_client() {
        let (issuer, signer, tokens) = start();
        let long = "a".repeat(256);
        let cases = [
            (json!({"client_id": "robot"}), Some("client robot")),
            (json!({"azp": "robot"}), Some("client robot")),
            // RFC 9068 asks for this form when there is no user.
            (
                json!({"client_id": "robot", "sub": "robot"}),
                Some("client robot"),
            ),
            (json!({"client_id": "app", "sub": "ana"}), Some("user ana")),
            (json!({"client_id": "app", "sub": ""}), None),
            (json!({"client_id": ""}), None),
            (json!({"client_id": long}), None),
            (json!({}), None),
        ];
        for (who, name) in cases {
            let mut claims = issuer.claims();
            let claims = claims.as_object_mut().unwrap();
            claims.remove("sub");
            claims.extend(who.as_object().unwrap().clone());
            let claims = Value::Object(claims.clone());
            let caller = send(&tokens, &signer.sign(&claims), false).await;
            let caller = caller.ok().map(|caller| caller.name().to_owned());
            let expected = name.map(|name| format!("{} {name}", issuer.address));
            assert_eq!(caller, expected, "{who}");
        }
    }

    #[tokio::test]
    async fn a_claim_that_does_not_fit_is_refused() {
        let (issuer, signer, tokens) = start();
        let now = get_current_timestamp();
        let cases = [
            ("iss", json!("https://other.example.com")),
            ("iss", Value::Null),
            ("aud", json!("https://other.example.com/mcp")),
            ("aud", json!([])),
            ("aud", Value::Null),
            ("exp", json!(now - 60)),
            ("exp", Value::Null),
            ("nbf", json!(now + 600)),
            ("sub", Value::Null),
            ("sub", json!("")),
            ("sub", json!("a".repeat(256))),
        ];
        for (name, value) in cases {
            let mut claims = issuer.claims();
            claims[name] = value.clone();
            claims
                .as_object_mut()
                .unwrap()
                .retain(|_, value| !value.is_null());
            let refusal = send(&tokens, &signer.sign(&claims), false).await;
            let refusal = refusal.expect_err(&format!("{name}: {value}"));
            assert_eq!(refusal.status, StatusCode::UNAUTHORIZED, "{name}: {value}");
            assert!(challenge(&refusal).contains("error=\"invalid_token\""));
        }
    }

    #[tokio::test]
    async fn a_signature_that_only_looks_right_is_refused() {
        let (issuer, signer, tokens) = start();
        let claims = issuer.claims();
        let other_key = Signer::new("one").sign(&claims);
        let unknown_key = Signer::new("two").sign(&claims);
        let good = signer.sign(&claims);
        let (rest, signature) = good.rsplit_once('.').unwrap();
        let mut changed = claims.clone();
        changed["sub"] = json!("bob");
        let changed = signer.sign(&changed);
        let swapped = format!("{}.{signature}", changed.rsplit_once('.').unwrap().0);
        // {"alg":"none","typ":"JWT"}
        let none = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0";
        let none = format!("{none}.{}.", rest.split_once('.').unwrap().1);
        for token in [other_key, unknown_key, swapped, none, format!("{rest}.")] {
            let refusal = send(&tokens, &token, false).await.unwrap_err();
            assert_eq!(refusal.status, StatusCode::UNAUTHORIZED, "{token}");
        }
    }

    #[tokio::test]
    async fn a_secret_that_the_issuer_publishes_signs_nothing() {
        let (issuer, _, tokens) = start();
        let secret = json!({ "kty": "oct", "kid": "shared", "k": "c2VjcmV0" });
        issuer.publish("/keys", json!({ "keys": [secret] }));
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some("shared".to_owned());
        let key = EncodingKey::from_secret(b"secret").unwrap();
        let token = encode(&header, &issuer.claims(), &key).unwrap();
        let refusal = send(&tokens, &token, false).await.unwrap_err();
        assert_eq!(refusal.status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            issuer.asked(),
            0,
            "the kind of signature is enough to refuse"
        );
    }

    #[tokio::test]
    async fn only_access_tokens_count() {
        let (issuer, signer, tokens) = start();
        for (kind, counts) in [
            (None, true),
            (Some("at+jwt"), true),
            (Some("application/at+jwt"), true),
            (Some("oauth-id-jag+jwt"), false),
            (Some("logout+jwt"), false),
        ] {
            let mut header = signer.header();
            header.typ = kind.map(str::to_owned);
            let token = signer.sign_as(&header, &issuer.claims());
            let answer = send(&tokens, &token, false).await;
            assert_eq!(answer.is_ok(), counts, "{kind:?}");
        }
    }

    #[tokio::test]
    async fn a_request_without_a_token_learns_where_to_get_one() {
        let (issuer, signer, tokens) = start();
        let refusal = Guard::check(&tokens, &HeaderMap::new(), false).await;
        let refusal = refusal.unwrap_err();
        assert_eq!(refusal.status, StatusCode::UNAUTHORIZED);
        let expected = format!("Bearer resource_metadata=\"{METADATA}\", scope=\"mcp:read\"");
        assert_eq!(challenge(&refusal), expected);
        let good = signer.sign(&issuer.claims());
        let mut twice = sent(&format!("Bearer {good}"));
        twice.append(AUTHORIZATION, HeaderValue::from_static("Bearer other"));
        let basic = sent("Basic YW5hOmFuYQ==");
        for headers in [basic, sent("Bearer"), sent("Bearer a b"), twice] {
            let refusal = Guard::check(&tokens, &headers, false).await.unwrap_err();
            assert_eq!(refusal.status, StatusCode::BAD_REQUEST, "{headers:?}");
        }
        let lower = sent(&format!("bearer {good}"));
        assert!(Guard::check(&tokens, &lower, false).await.is_ok());
    }

    #[tokio::test]
    async fn an_empty_scope_is_no_scope_and_no_mistake() {
        let (issuer, signer, tokens) = start();
        for (empty, full) in [("scope", "scp"), ("scp", "scope")] {
            let mut claims = issuer.claims();
            claims[full] = json!("mcp:read");
            claims[empty] = json!(null);
            let answer = send(&tokens, &signer.sign(&claims), false).await;
            assert!(answer.is_ok(), "{empty}");
        }
    }

    #[tokio::test]
    async fn a_missing_scope_is_named() {
        let (issuer, signer, tokens) = start();
        let read = "mcp:read";
        let write = "mcp:write";
        // The claim, its value, whether the request writes, and the scope that is missing.
        let cases = [
            ("scope", json!(read), false, None),
            ("scope", json!(read), true, Some(write)),
            ("scope", json!("openid mcp:write"), false, None),
            ("scope", json!("openid mcp:write"), true, None),
            ("scope", json!("mcp:reader"), false, Some(read)),
            ("scope", json!("mcp:reader"), true, Some(write)),
            ("scp", json!([read]), false, None),
            ("scp", json!([read]), true, Some(write)),
            ("scp", json!(write), true, None),
            ("other", json!(write), false, Some(read)),
        ];
        for (name, value, writes, missing) in cases {
            let mut claims = issuer.claims();
            claims.as_object_mut().unwrap().remove("scope");
            claims[name] = value.clone();
            let answer = send(&tokens, &signer.sign(&claims), writes).await;
            assert!(answer.as_ref().err().is_none_or(is_forbidden));
            let told = answer.err().map(|refusal| challenge(&refusal).to_owned());
            let expected = missing.map(short_of);
            assert_eq!(told, expected, "{name} {value} {writes}");
        }
    }

    #[tokio::test]
    async fn the_operator_can_give_another_audience() {
        let signer = Signer::new("one");
        let issuer = FakeIssuer::start("", &signer);
        let mut settings = settings(&issuer);
        settings.audience = Some("api://mcp".to_owned());
        settings.scope = None;
        let tokens = guard(settings);
        let mut claims = issuer.claims();
        claims["scope"] = json!("");
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_err());
        claims["aud"] = json!(["api://other", "api://mcp"]);
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
    }

    #[tokio::test]
    async fn the_metadata_names_the_server_and_its_issuers() {
        let (issuer, _, tokens) = start();
        let metadata: Value = serde_json::from_str(&tokens.metadata()).unwrap();
        assert_eq!(
            metadata,
            json!({
                "resource": SERVER,
                "authorization_servers": [issuer.address],
                "bearer_methods_supported": ["header"],
                "scopes_supported": ["mcp:read"],
            })
        );
    }

    #[tokio::test]
    async fn the_issuers_metadata_is_found_at_each_usual_place() {
        let first = "/.well-known/oauth-authorization-server/tenant";
        for place in [
            first,
            "/.well-known/openid-configuration/tenant",
            "/tenant/.well-known/openid-configuration",
        ] {
            let signer = Signer::new("one");
            let issuer = FakeIssuer::start("/tenant", &signer);
            issuer.remove(first);
            issuer.publish(place, issuer.metadata());
            let tokens = guard(settings(&issuer));
            let token = signer.sign(&issuer.claims());
            assert!(send(&tokens, &token, false).await.is_ok(), "{place}");
        }
    }

    #[tokio::test]
    async fn metadata_that_cannot_be_trusted_gives_no_keys() {
        let place = "/.well-known/oauth-authorization-server";
        let signer = Signer::new("one");
        for case in ["issuer", "jwks_uri", "redirect", "missing"] {
            let issuer = FakeIssuer::start("", &signer);
            let mut metadata = issuer.metadata();
            issuer.publish("/moved", metadata.clone());
            // It would answer, but nothing says that this address stays on the computer.
            let open = metadata["jwks_uri"].as_str().unwrap();
            let open = open.replace("127.0.0.1", "0.0.0.0");
            match case {
                "issuer" => metadata["issuer"] = json!("https://other.example.com"),
                "jwks_uri" => metadata["jwks_uri"] = json!(open),
                "redirect" => metadata = json!("/moved"),
                _ => metadata = json!({}),
            }
            issuer.publish(place, metadata);
            let tokens = guard(settings(&issuer));
            let answer = send(&tokens, &signer.sign(&issuer.claims()), false).await;
            let expected = Refusal {
                status: StatusCode::SERVICE_UNAVAILABLE,
                challenge: None,
            };
            assert_eq!(answer, Err(expected), "{case}");
        }
    }

    #[tokio::test]
    async fn a_key_has_to_suit_the_token() {
        let signer = Signer::new("one");
        let key = |name: &str, value: Value| {
            let mut key = signer.public();
            key[name] = value;
            key
        };
        let other = Signer::new("two").public();
        let padding = json!({ "kty": "RSA", "n": "a".repeat(1024 * 1024) });
        let cases = [
            ("any use", true, json!([key("use", Value::Null)])),
            ("signs", true, json!([key("use", json!("sig"))])),
            ("encrypts", false, json!([key("use", json!("enc"))])),
            (
                "other signature",
                false,
                json!([key("alg", json!("ES384"))]),
            ),
            ("one of two", true, json!([other, signer.public()])),
            ("too long", false, json!([signer.public(), padding])),
        ];
        for (name, counts, keys) in cases {
            let issuer = FakeIssuer::start("", &signer);
            issuer.publish("/keys", json!({ "keys": keys }));
            let tokens = guard(settings(&issuer));
            let answer = send(&tokens, &signer.sign(&issuer.claims()), false).await;
            assert_eq!(answer.is_ok(), counts, "{name}");
        }
    }

    #[tokio::test]
    async fn a_token_may_leave_out_its_key_only_if_there_is_one() {
        let (issuer, signer, _) = start();
        let mut header = signer.header();
        header.kid = None;
        let token = signer.sign_as(&header, &issuer.claims());
        let second = Signer::new("two").public();
        for (keys, counts) in [
            (json!([signer.public()]), true),
            (json!([signer.public(), second]), false),
        ] {
            issuer.publish("/keys", json!({ "keys": keys }));
            let tokens = guard(settings(&issuer));
            assert_eq!(send(&tokens, &token, false).await.is_ok(), counts);
        }
    }

    #[tokio::test]
    async fn an_issuer_cannot_speak_for_another() {
        let (first, second) = (Signer::new("one"), Signer::new("one"));
        let one = FakeIssuer::start("", &first);
        let two = FakeIssuer::start("", &second);
        let mut settings = settings(&one);
        settings.issuers.push(two.address.parse().unwrap());
        let tokens = guard(settings);
        for (signer, issuer, counts) in [
            (&first, &one, true),
            (&second, &two, true),
            (&first, &two, false),
            (&second, &one, false),
        ] {
            let answer = send(&tokens, &signer.sign(&issuer.claims()), false).await;
            assert_eq!(answer.is_ok(), counts);
        }
    }

    #[tokio::test]
    async fn a_new_key_is_found_without_a_restart() {
        let (issuer, signer, tokens) = start();
        let claims = issuer.claims();
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
        let next = Signer::new("two");
        // A key of a kind that this server does not know hides nothing.
        let odd = json!({ "kty": "NEW", "kid": 7 });
        issuer.publish("/keys", json!({ "keys": [odd, next.public()] }));
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(11)).await;
        assert!(send(&tokens, &next.sign(&claims), false).await.is_ok());
        let old = send(&tokens, &signer.sign(&claims), false).await;
        assert!(old.is_err(), "the issuer has withdrawn that key");
    }

    #[tokio::test]
    async fn unknown_keys_do_not_make_the_server_ask_again_and_again() {
        let (issuer, signer, tokens) = start();
        let claims = issuer.claims();
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
        let asked = issuer.asked();
        for _ in 0..5 {
            let token = Signer::new("unknown").sign(&claims);
            assert!(send(&tokens, &token, false).await.is_err());
            assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
        }
        assert_eq!(issuer.asked(), asked);
    }

    #[tokio::test]
    async fn clients_that_hang_up_do_not_make_the_server_ask_again_and_again() {
        let (issuer, signer, tokens) = start();
        let claims = issuer.claims();
        let unknown = Signer::new("unknown").sign(&claims);
        for _ in 0..5 {
            let left = send(&tokens, &unknown, false);
            let _ = tokio::time::timeout(Duration::ZERO, left).await;
        }
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
        assert_eq!(
            issuer.asked(),
            2,
            "once for the metadata, once for the keys"
        );
    }

    #[tokio::test]
    async fn a_key_of_another_kind_does_not_stand_in_the_way() {
        let (issuer, signer, tokens) = start();
        let mut header = signer.header();
        header.kid = None;
        let rsa = json!({ "kty": "RSA", "n": "AQAB", "e": "AQAB" });
        issuer.publish("/keys", json!({ "keys": [rsa, signer.public()] }));
        let token = signer.sign_as(&header, &issuer.claims());
        assert!(send(&tokens, &token, false).await.is_ok());
    }

    #[tokio::test]
    async fn the_last_keys_count_for_a_day_when_the_issuer_is_away() {
        let (issuer, signer, tokens) = start();
        let token = signer.sign(&issuer.claims());
        assert!(send(&tokens, &token, false).await.is_ok());
        issuer.remove("/keys");
        tokio::time::pause();
        tokio::time::advance(Duration::from_hours(23)).await;
        assert!(send(&tokens, &token, false).await.is_ok());
        tokio::time::advance(Duration::from_hours(2)).await;
        let refusal = send(&tokens, &token, false).await.unwrap_err();
        assert_eq!(refusal.status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn an_unknown_key_is_no_fault_of_the_token_while_the_issuer_is_away() {
        let (issuer, signer, tokens) = start();
        let claims = issuer.claims();
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
        issuer.remove("/keys");
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(11)).await;
        let new = Signer::new("two").sign(&claims);
        // The second request comes in the pause, when the server does not ask.
        for _ in 0..2 {
            let refusal = send(&tokens, &new, false).await.unwrap_err();
            assert_eq!(refusal.status, StatusCode::SERVICE_UNAVAILABLE);
        }
        assert!(send(&tokens, &signer.sign(&claims), false).await.is_ok());
    }

    #[tokio::test]
    async fn an_added_certificate_makes_a_private_issuer_reachable() {
        let signer = Signer::new("one");
        let (issuer, root) = FakeIssuer::start_https(&signer);
        let token = signer.sign(&issuer.claims());
        for (more, trusted) in [(None, false), (Some(root.as_bytes()), true)] {
            let tokens = Tokens::new(settings(&issuer), &Https::new(more).unwrap());
            let answer = send(&tokens, &token, false).await;
            assert_eq!(answer.is_ok(), trusted);
        }
    }

    #[test]
    fn settings_that_are_not_safe_are_refused() {
        for text in [
            "",
            "login.example.com",
            "http://login.example.com",
            "http://localhost.example.com",
            "https://",
            "https://login.example.com?a",
            "https://login.example.com#a",
            "https://ana@login.example.com",
        ] {
            assert_eq!(text.parse::<Issuer>(), Err(AuthError::Issuer), "{text}");
        }
        for text in ["", "a b", "a\"", "a\\", "a\n", "é"] {
            assert_eq!(text.parse::<Scope>(), Err(AuthError::Scope), "{text}");
        }
    }
}
