//! What a feature implements to join the server.

use std::collections::BTreeMap;
use std::pin::Pin;

use rmcp::ErrorData;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CompletionInfo, GetPromptRequestParams,
    GetPromptResponse, JsonObject, Prompt, ReadResourceRequestParams, ReadResourceResponse,
    Resource, ResourceTemplate, Skill, Tool,
};
use serde_json::Value;

use crate::{CallContext, Changes};

/// An answer that is ready later.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, ErrorData>> + Send + 'a>>;

/// Offers tools: `tools/list` and `tools/call`.
pub trait ToolProvider: Send + Sync {
    /// Every tool that is on. The server sorts them by name.
    fn tools(&self) -> Vec<Tool>;

    /// Runs one tool.
    fn call(
        &self,
        request: CallToolRequestParams,
        context: CallContext,
    ) -> Answer<'_, CallToolResponse>;

    /// Where this provider reports changes to its list. `None` if there are none while the server
    /// runs.
    fn changes(&self) -> Option<Changes> {
        None
    }
}

/// Offers resources: `resources/list`, `resources/templates/list`, and `resources/read`. A server can
/// have several of these, and each owns its own URIs.
pub trait ResourceProvider: Send + Sync {
    /// Every resource that a client can find in the list. The server sorts them by URI.
    fn resources(&self) -> Vec<Resource>;

    /// Every template. The server sorts them too.
    fn templates(&self) -> Vec<ResourceTemplate> {
        Vec::new()
    }

    /// Whether this provider answers for a URI, listed or not.
    fn owns(&self, uri: &str) -> bool;

    /// Reads a resource. The server asks only for a URI that this provider owns.
    fn read(
        &self,
        request: ReadResourceRequestParams,
        context: CallContext,
    ) -> Answer<'_, ReadResourceResponse>;

    /// The values to offer for a name in a template, or `None` if there is no such template or name.
    /// `given` holds the other names that the client has a value for already.
    fn values(
        &self,
        template: &str,
        name: &str,
        given: &BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        let _ = (template, name, given);
        None
    }

    /// Where this provider reports changes to its list or to a resource. `None` if there are none while the server
    /// runs.
    fn changes(&self) -> Option<Changes> {
        None
    }
}

/// Offers skills: `skills/list`, `skills/get`, and `resources/directory/read`. A server can have several of
/// these. A [`ResourceProvider`] serves the files, and is often the same type.
pub trait SkillProvider: Send + Sync {
    /// Every skill that a client can find in the list. The server sorts them by URI.
    fn skills(&self) -> Vec<Skill>;

    /// One skill, listed or not, by the URI of its `SKILL.md`.
    fn skill(&self, uri: &str) -> Option<Skill> {
        self.skills().into_iter().find(|skill| skill.uri == uri)
    }

    /// What a folder in a skill holds, without the content of its folders, or `None` if there is no such
    /// folder. The server sorts it by URI.
    fn folder(&self, uri: &str) -> Option<Vec<Resource>>;
}

/// Offers prompts: `prompts/list` and `prompts/get`. A server can have several of these.
pub trait PromptProvider: Send + Sync {
    /// Every prompt. The server sorts them by name.
    fn prompts(&self) -> Vec<Prompt>;

    /// Gives the messages of a prompt. The server asks only for a prompt that this provider lists.
    fn get(
        &self,
        request: GetPromptRequestParams,
        context: CallContext,
    ) -> Answer<'_, GetPromptResponse>;

    /// The values to offer for an argument, or `None` if there is no such prompt or argument.
    /// `given` holds the other arguments that the client has already.
    fn values(
        &self,
        prompt: &str,
        argument: &str,
        given: &BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        let _ = given;
        let prompts = self.prompts();
        let found = prompts.iter().find(|one| one.name == prompt)?;
        let mut arguments = found.arguments.iter().flatten();
        arguments.any(|one| one.name == argument).then(Vec::new)
    }

    /// Where this provider reports changes to its list. `None` if there are none while the server
    /// runs.
    fn changes(&self) -> Option<Changes> {
        None
    }
}

/// Answers `completion/complete`. The values come from the providers of prompts and resources.
pub trait CompletionProvider: Send + Sync {
    /// Refuses a caller that asks too often. It comes first, because it can be costly to collect the values.
    fn check(&self, _context: &CallContext) -> Result<(), ErrorData> {
        Ok(())
    }

    /// Chooses what to suggest for the text that a person has typed so far.
    fn complete(
        &self,
        typed: &str,
        values: Vec<String>,
        context: &CallContext,
    ) -> Result<CompletionInfo, ErrorData>;
}

/// Offers an extension that `rmcp` does not know.
pub trait ExtensionProvider: Send + Sync {
    /// The identifier, such as `io.modelcontextprotocol/events`.
    fn identifier(&self) -> &'static str;

    /// The settings that `server/discover` shows for it.
    fn settings(&self) -> JsonObject {
        JsonObject::new()
    }

    /// The methods it answers.
    fn methods(&self) -> &'static [&'static str];

    /// Whether the parameter `name` of this method is also in the header `Mcp-Name`. The server then refuses a
    /// request over HTTP where the two differ.
    fn named(&self, method: &'static str) -> bool {
        let _ = method;
        false
    }

    /// Answers one of [`Self::methods`]. The result has to be a JSON object.
    fn handle(
        &self,
        method: &'static str,
        params: Option<Value>,
        context: CallContext,
    ) -> Answer<'_, JsonObject>;
}
