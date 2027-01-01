//! Serves the pages.

use std::collections::BTreeMap;

use mcpref_core::{Answer, CallContext, ExtensionProvider, ResourceProvider};
use mcpref_tools::{Linked, Registry};
use rmcp::ErrorData;
use rmcp::model::{
    CacheScope, JsonObject, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
    Resource, ResourceContents,
};
use serde_json::{Value, json};

/// How long a client may keep a page: five minutes. It changes only with the program.
const FRESH_FOR_MS: u64 = 300_000;

/// Why the pages could not be served.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PageError {
    /// Two different pages have the same address.
    #[error("two pages have the URI '{uri}'; change one of the two")]
    UriTwice {
        /// The address.
        uri: String,
    },
}

/// The pages of all tools, also of those that are off. Add it to the server as resources and as an extension.
#[derive(Debug, Clone, Default)]
pub struct Pages(BTreeMap<String, (Resource, ResourceContents)>);

impl Pages {
    /// Collects the pages that the tools name. Several tools may have the same one.
    pub fn new(registry: &Registry) -> Result<Self, PageError> {
        let mut pages = BTreeMap::new();
        for Linked {
            resource, contents, ..
        } in registry.linked()
        {
            let uri = resource.uri.clone();
            let page = (resource, contents);
            let known = pages.insert(uri.clone(), page.clone());
            if known.is_some_and(|known| known != page) {
                return Err(PageError::UriTwice { uri });
            }
        }
        Ok(Self(pages))
    }
}

impl ResourceProvider for Pages {
    fn resources(&self) -> Vec<Resource> {
        self.0.values().map(|page| page.0.clone()).collect()
    }

    fn owns(&self, uri: &str) -> bool {
        self.0.contains_key(uri)
    }

    fn read(
        &self,
        request: ReadResourceRequestParams,
        _: CallContext,
    ) -> Answer<'_, ReadResourceResponse> {
        let found = self.0.get(&request.uri).map(|page| {
            ReadResourceResult::new(vec![page.1.clone()])
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private)
                .into()
        });
        Box::pin(async move {
            found.ok_or_else(|| {
                let data = json!({"uri": request.uri});
                ErrorData::invalid_params("Resource not found", Some(data))
            })
        })
    }
}

/// It has no methods of its own: clients read the pages as resources.
impl ExtensionProvider for Pages {
    fn identifier(&self) -> &'static str {
        "io.modelcontextprotocol/ui"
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
        let error = ErrorData::invalid_params(format!("no method {method}"), None);
        Box::pin(std::future::ready(Err(error)))
    }
}
