//! Joins the server card to the HTTP transport.

use mcpref_core::Server;
use mcpref_http::Settings;

use crate::{NetworkFault, StartError};

/// Adds the card and the catalog. The server cannot know the address that clients use, so it has to be told.
pub fn shown(mut settings: Settings, server: &Server) -> Result<Settings, StartError> {
    let address = settings.public_url.as_ref();
    let address = address.ok_or_else(|| StartError::Network {
        kind: NetworkFault::NoPublicUrl,
        source: "the server card needs the address that clients use".into(),
    })?;
    let documents = mcpref_server_card::documents(server, address);
    settings.documents.extend(documents);
    Ok(settings)
}
