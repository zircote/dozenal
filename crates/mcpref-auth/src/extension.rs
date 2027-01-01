//! The extensions that change how a client gets its token.

use mcpref_core::{Answer, CallContext, ExtensionProvider};
use rmcp::ErrorData;
use rmcp::model::JsonObject;
use serde_json::Value;

/// Tells clients that the issuers here support a way to get a token. It has no methods, because the server
/// checks each token in the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GrantExtension {
    /// A program gets a token for itself, with no user.
    ClientCredentials,
    /// A company's identity provider decides who gets a token.
    EnterpriseManaged,
}

impl ExtensionProvider for GrantExtension {
    fn identifier(&self) -> &'static str {
        match self {
            Self::ClientCredentials => "io.modelcontextprotocol/oauth-client-credentials",
            Self::EnterpriseManaged => "io.modelcontextprotocol/enterprise-managed-authorization",
        }
    }

    fn methods(&self) -> &'static [&'static str] {
        &[]
    }

    fn handle(
        &self,
        method: &'static str,
        _: Option<Value>,
        _: CallContext,
    ) -> Answer<'_, JsonObject> {
        let error = ErrorData::new(rmcp::model::ErrorCode::METHOD_NOT_FOUND, method, None);
        Box::pin(std::future::ready(Err(error)))
    }
}
