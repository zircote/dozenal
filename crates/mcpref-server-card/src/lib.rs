//! The Server Cards extension: what a client can read before it connects.
//!
//! The card says who the server is and where to connect. The AI Catalog says where the card is, at an address
//! that is the same for every site. Both are public, so they hold only what `server/discover` tells everyone,
//! and the public address.

use mcpref_core::Server;
use mcpref_http::{Document, PublicUrl};
use rmcp::ServerHandler;
use serde_json::{Value, json};

/// The schema of the card.
const SCHEMA: &str = "https://static.modelcontextprotocol.io/schemas/v1/server-card.schema.json";

/// The type of a card.
const CARD: &str = "application/mcp-server-card+json";

/// The version of the AI Catalog specification that the catalog follows.
const CATALOG_VERSION: &str = "0.9";

/// The card and the catalog of this server, for clients that reach it at `address`.
pub fn documents(server: &Server, address: &PublicUrl) -> Vec<Document> {
    vec![
        Document {
            // `/server-card` below the path of the protocol, which the extension reserves for this.
            path: "/mcp/server-card",
            media_type: CARD,
            text: card(server, address).to_string(),
        },
        Document {
            path: "/.well-known/ai-catalog.json",
            media_type: "application/ai-catalog+json",
            text: catalog(server, address).to_string(),
        },
    ]
}

/// Has the values of `server/discover`, so that the two always agree.
fn card(server: &Server, address: &PublicUrl) -> Value {
    let about = server.get_info().server_info;
    json!({
        "$schema": SCHEMA,
        "name": about.name,
        "version": about.version,
        "description": about.description,
        "remotes": [{
            "type": "streamable-http",
            "url": address.as_str(),
            "supportedProtocolVersions": server.supported_protocol_versions(),
        }],
    })
}

/// Leaves out what the card says itself, because two copies could differ.
fn catalog(server: &Server, address: &PublicUrl) -> Value {
    json!({
        "specVersion": CATALOG_VERSION,
        "entries": [{
            "identifier": identifier(&server.get_info().server_info.name),
            "type": CARD,
            "url": address.below("/server-card"),
        }],
    })
}

/// The name of the server in a catalog: `com.example/weather` becomes `urn:air:example.com:weather:mcp`.
fn identifier(name: &str) -> String {
    let (namespace, project) = name.split_once('/').unwrap_or_default();
    let labels: Vec<&str> = namespace.rsplit('.').collect();
    format!("urn:air:{}:{project}:mcp", labels.join("."))
}
