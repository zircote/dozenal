//! What can go wrong in this crate.

/// Why the parts could not be joined into a server.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BuildError {
    /// Two providers were given for the tools.
    #[error("the tools were given twice; join them into one provider")]
    ToolsTwice,
    /// Two providers were given for completion.
    #[error("the completion was given twice; remove one")]
    CompletionTwice,
    /// Two providers were given for questions to the user.
    #[error("the user input was given twice; remove one")]
    InputTwice,
    /// Two providers run tasks.
    #[error("two providers run tasks; add one")]
    TasksTwice,
    /// Only a tool can start a task.
    #[error("tasks need tools; add a provider of tools")]
    TasksWithoutTools,
    /// Two providers were given for subscriptions.
    #[error("the subscriptions were given twice; remove one")]
    SubscriptionsTwice,
    /// Two prompts have the same name.
    #[error("two prompts are named '{name}'; rename one")]
    PromptTwice {
        /// The name.
        name: String,
    },
    /// Two providers own the same resource, or one lists it twice.
    #[error("the resource '{uri}' is offered twice; change one of the two")]
    ResourceTwice {
        /// The URI.
        uri: String,
    },
    /// A provider lists a resource that it would not read.
    #[error("the resource '{uri}' is listed by a provider that does not own it")]
    ResourceNotOwned {
        /// The URI.
        uri: String,
    },
    /// Two skills have the same URI.
    #[error("the skill '{uri}' is offered twice; change one of the two")]
    SkillTwice {
        /// The URI of its `SKILL.md`.
        uri: String,
    },
    /// A client could not read a skill that it finds in the list.
    #[error("no resource provider owns the skill '{uri}'; add one that serves its files")]
    SkillNotOwned {
        /// The URI of its `SKILL.md`.
        uri: String,
    },
    /// Skills were given, and no resources.
    #[error("the skills need a resource provider that serves their files; add one")]
    SkillsWithoutResources,
    /// A tool links to a page that a client could not read.
    #[error(
        "no resource provider owns the page '{uri}' of the tool '{tool}'; turn on the feature 'apps'"
    )]
    PageNotOwned {
        /// The tool.
        tool: String,
        /// The address of the page.
        uri: String,
    },
    /// Two extensions have the same identifier.
    #[error("the extension '{identifier}' was added twice; remove one")]
    ExtensionTwice {
        /// The identifier.
        identifier: &'static str,
    },
    /// The identifier of an extension does not have the form that the specification asks for.
    #[error(
        "'{identifier}' cannot name an extension; use a prefix and a name, such as com.example/orders"
    )]
    Identifier {
        /// The identifier.
        identifier: &'static str,
    },
    /// Two extensions, or an extension and the core protocol, claim the same method.
    #[error("the method '{method}' of the extension '{identifier}' is already taken")]
    MethodTaken {
        /// The extension that was added last.
        identifier: &'static str,
        /// The method.
        method: &'static str,
    },
}

/// Why logging could not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LogError {
    /// Something else already receives this program's events.
    #[error("logging was already started; start it once")]
    AlreadyStarted,
}

/// Why a change was not recorded, and so was not made.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AuditError {
    /// The record could not be written.
    #[error("cannot write the audit record, so nothing was changed: {source}")]
    Write {
        /// The cause.
        source: std::io::Error,
    },
}

/// Why a server's identity was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IdentityError {
    /// The namespace or project name has a character that is not allowed, or is empty.
    #[error(
        "the server name '{name}' must be letters, digits, '.', '-', or '_', as in 'com.example/weather'"
    )]
    Name {
        /// The combined name.
        name: String,
    },
    /// The combined name is too long.
    #[error("the server name has {length} characters; use at most {limit}")]
    NameLength {
        /// How long it is.
        length: usize,
        /// How long it may be.
        limit: usize,
    },
    /// The description is empty or too long.
    #[error("the description has {length} characters; use 1 to {limit}")]
    Description {
        /// How long it is.
        length: usize,
        /// How long it may be.
        limit: usize,
    },
    /// The version is empty or too long.
    #[error("the version has {length} characters; use 1 to {limit}")]
    Version {
        /// How long it is.
        length: usize,
        /// How long it may be.
        limit: usize,
    },
}
