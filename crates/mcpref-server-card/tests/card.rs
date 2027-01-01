//! The card and the catalog, checked against the published schema.

#[cfg(test)]
mod card {
    use mcpref_core::{Identity, Server, ServerBuilder};
    use mcpref_server_card::documents;
    use rmcp::ServerHandler;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};

    const SCHEMA: &str = include_str!("server-card.schema.json");

    /// The file in the repository of the extension, at the commit that `README.md` names.
    const HASH: &str = "8d17e2236f975a55d06ec2e6ff38f888fe656d51550e0ee4714ead8c3f610128";

    fn is_valid(card: &Value) -> bool {
        let mut schema: Value = serde_json::from_str(SCHEMA).unwrap();
        schema["$ref"] = json!("#/$defs/ServerCard");
        jsonschema::validator_for(&schema).unwrap().is_valid(card)
    }

    fn server() -> Server {
        let identity = Identity::new("com.example.tools", "weather", "1.2.0", "Weather tools");
        ServerBuilder::new(identity.unwrap()).build().unwrap()
    }

    fn read(address: &str) -> [Value; 2] {
        let documents = documents(&server(), &address.parse().unwrap());
        let read = |at: usize| serde_json::from_str(&documents[at].text).unwrap();
        [read(0), read(1)]
    }

    #[test]
    fn the_schema_is_the_published_one() {
        let hash = Sha256::digest(SCHEMA);
        let hash: Vec<String> = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hash.concat(), HASH);
    }

    #[test]
    fn the_card_says_what_the_server_says() {
        let [card, _] = read("https://mcp.example.com/mcp");
        assert!(is_valid(&card), "{card}");
        let about = server().get_info().server_info;
        assert_eq!(card["name"], about.name);
        assert_eq!(card["version"], about.version);
        assert_eq!(card["description"], about.description.unwrap());
        let remote = json!([{
            "type": "streamable-http",
            "url": "https://mcp.example.com/mcp",
            "supportedProtocolVersions": ["2026-07-28"],
        }]);
        assert_eq!(card["remotes"], remote);
    }

    #[test]
    fn the_catalog_leads_to_the_card() {
        for address in [
            "https://mcp.example.com/weather/mcp",
            "https://mcp.example.com/weather/mcp/",
        ] {
            let [_, catalog] = read(address);
            let want = json!({"specVersion": "0.9", "entries": [{
                "identifier": "urn:air:tools.example.com:weather:mcp",
                "type": "application/mcp-server-card+json",
                "url": "https://mcp.example.com/weather/mcp/server-card",
            }]});
            assert_eq!(catalog, want);
        }
    }

    /// The server refuses to start with a value that the schema refuses, because it cannot make one.
    #[test]
    fn an_identity_or_address_is_refused_when_the_schema_would_refuse_it() {
        let long = |length| "é".repeat(length);
        let names = [
            "a",
            "",
            "a b",
            "a/b",
            "é",
            &"a".repeat(198),
            &"a".repeat(199),
        ];
        let identities = names.map(|name| (name.to_owned(), "1".to_owned(), "x".to_owned()));
        let versions = [255, 256].map(|size| ("a".to_owned(), long(size), "x".to_owned()));
        let abouts = [0, 100, 101].map(|size| ("a".to_owned(), "1".to_owned(), long(size)));
        for (name, version, description) in identities.into_iter().chain(versions).chain(abouts) {
            let [mut card, _] = read("https://mcp.example.com/mcp");
            card["name"] = format!("a/{name}").into();
            card["version"] = version.clone().into();
            card["description"] = description.clone().into();
            let made = Identity::new("a", &name, &version, &description).is_ok();
            assert_eq!(made, is_valid(&card), "{card}");
        }
        for address in [
            "HTTPS://mcp.example.com/mcp",
            "ftp://a/mcp",
            "https://a/b c",
        ] {
            let [mut card, _] = read("https://mcp.example.com/mcp");
            card["remotes"][0]["url"] = address.into();
            assert!(!is_valid(&card), "{address}");
            assert!(
                address.parse::<mcpref_http::PublicUrl>().is_err(),
                "{address}"
            );
        }
        // Valid, but a client would ask its user for the tenant.
        let template = "https://example.com/{tenant}/mcp";
        assert!(template.parse::<mcpref_http::PublicUrl>().is_err());
    }
}
