//! Joins the providers into one server and passes each request to the right one.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rmcp::ErrorData;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CacheScope, CallToolRequestMethod, CallToolRequestParams, CallToolResponse, CancelTaskMethod,
    CancelTaskParams, CompleteRequestMethod, CompleteRequestParams, CompleteResult, ConstString,
    CustomRequest, CustomResult, DiscoverRequestMethod, DiscoverResult, ErrorCode, Extensions,
    GetPromptRequestMethod, GetPromptRequestParams, GetPromptResponse, GetSkillRequestMethod,
    GetSkillRequestParams, GetSkillResult, GetTaskMethod, GetTaskParams, GetTaskResult,
    Implementation, InitializeRequestParams, InitializeResult, InputResponses, JsonObject,
    ListPromptsRequestMethod, ListPromptsResult, ListResourceTemplatesRequestMethod,
    ListResourceTemplatesResult, ListResourcesRequestMethod, ListResourcesResult,
    ListSkillsRequestMethod, ListSkillsResult, ListToolsRequestMethod, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ReadResourceDirectoryRequestMethod,
    ReadResourceDirectoryRequestParams, ReadResourceDirectoryResult, ReadResourceRequestMethod,
    ReadResourceRequestParams, ReadResourceResponse, Reference, SKILLS_EXTENSION_ID,
    ServerCapabilities, ServerConfig, SubscriptionFilter, SubscriptionsListenRequestMethod,
    TASKS_EXTENSION_ID, Tool, UpdateTaskMethod, UpdateTaskParams,
};
use rmcp::service::{RequestContext, RoleServer, SubscriptionContext};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::caught;
use crate::log::{Event, Outcome};
use crate::{
    Background, BuildError, CallContext, Caller, Changes, CompletionProvider, ExtensionProvider,
    Identity, InputProvider, NameHeader, PROTOCOL_VERSION, Page, PromptProvider, ResourceProvider,
    Round, SkillProvider, SubscriptionProvider, TaskProvider, ToolProvider, TraceParent, UserInput,
    page,
};

/// How many items one page of a list holds.
const PAGE_SIZE: usize = 100;

/// How long a client may keep a list: five minutes. Most lists do not change while the server runs, and a
/// client that listens is told when one does.
const FRESH_FOR_MS: u64 = 300_000;

/// The start of every method name that the specification or `rmcp` answers itself. An extension that
/// claimed one would never be asked.
const TAKEN: [&str; 15] = [
    "completion/",
    "elicitation/",
    "initialize",
    "logging/",
    "notifications/",
    "ping",
    "prompts/",
    "resources/",
    "roots/",
    "sampling/",
    "server/",
    "skills/",
    "subscriptions/",
    "tasks/",
    "tools/",
];

/// Collects the parts of a server.
#[derive(Clone)]
pub struct ServerBuilder {
    identity: Identity,
    instructions: Option<String>,
    tools: Option<Arc<dyn ToolProvider>>,
    resources: Vec<Arc<dyn ResourceProvider>>,
    prompts: Vec<Arc<dyn PromptProvider>>,
    skills: Vec<Arc<dyn SkillProvider>>,
    completion: Option<Arc<dyn CompletionProvider>>,
    input: Option<Arc<dyn InputProvider>>,
    subscriptions: Option<Arc<dyn SubscriptionProvider>>,
    tasks: Option<Arc<dyn TaskProvider>>,
    extensions: Vec<Arc<dyn ExtensionProvider>>,
    error: Option<BuildError>,
}

impl ServerBuilder {
    /// Starts a server that offers nothing yet.
    #[must_use]
    pub const fn new(identity: Identity) -> Self {
        Self {
            identity,
            instructions: None,
            tools: None,
            resources: Vec::new(),
            prompts: Vec::new(),
            skills: Vec::new(),
            completion: None,
            input: None,
            subscriptions: None,
            tasks: None,
            extensions: Vec::new(),
            error: None,
        }
    }

    /// Adds a text that tells a model how to use the server.
    #[must_use]
    pub fn instructions(mut self, text: impl Into<String>) -> Self {
        self.instructions = Some(text.into());
        self
    }

    /// Adds the tools.
    #[must_use]
    pub fn tools(mut self, provider: Arc<dyn ToolProvider>) -> Self {
        if self.tools.replace(provider).is_some() {
            self.error.get_or_insert(BuildError::ToolsTwice);
        }
        self
    }

    /// Adds resources. There can be several providers.
    #[must_use]
    pub fn resources(mut self, provider: Arc<dyn ResourceProvider>) -> Self {
        self.resources.push(provider);
        self
    }

    /// Adds prompts. There can be several providers.
    #[must_use]
    pub fn prompts(mut self, provider: Arc<dyn PromptProvider>) -> Self {
        self.prompts.push(provider);
        self
    }

    /// Adds skills. There can be several providers. The files of each skill need a provider of resources.
    #[must_use]
    pub fn skills(mut self, provider: Arc<dyn SkillProvider>) -> Self {
        self.skills.push(provider);
        self
    }

    /// Adds suggestions for the arguments of prompts and templates.
    #[must_use]
    pub fn completion(mut self, provider: Arc<dyn CompletionProvider>) -> Self {
        if self.completion.replace(provider).is_some() {
            self.error.get_or_insert(BuildError::CompletionTwice);
        }
        self
    }

    /// Lets the other parts ask the user.
    #[must_use]
    pub fn input(mut self, provider: Arc<dyn InputProvider>) -> Self {
        if self.input.replace(provider).is_some() {
            self.error.get_or_insert(BuildError::InputTwice);
        }
        self
    }

    /// Tells clients what changed.
    #[must_use]
    pub fn subscriptions(mut self, provider: Arc<dyn SubscriptionProvider>) -> Self {
        if self.subscriptions.replace(provider).is_some() {
            self.error.get_or_insert(BuildError::SubscriptionsTwice);
        }
        self
    }

    /// Lets the tools answer with a task.
    #[must_use]
    pub fn tasks(mut self, provider: Arc<dyn TaskProvider>) -> Self {
        if self.tasks.replace(provider).is_some() {
            self.error.get_or_insert(BuildError::TasksTwice);
        }
        self
    }

    /// Adds an extension.
    #[must_use]
    pub fn extension(mut self, provider: Arc<dyn ExtensionProvider>) -> Self {
        self.extensions.push(provider);
        self
    }

    /// Checks that the parts fit together.
    pub fn build(self) -> Result<Server, BuildError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        check_owners(&self.resources)?;
        check_names(&self.prompts)?;
        check_skills(&self.skills, &self.resources)?;
        check_pages(self.tools.as_deref(), &self.resources)?;
        let mut declared = BTreeMap::new();
        if !self.skills.is_empty() {
            let settings = json!({"directoryRead": true}).as_object().cloned();
            declared.insert(SKILLS_EXTENSION_ID.to_owned(), settings.unwrap_or_default());
        }
        if self.tasks.is_some() {
            if self.tools.is_none() {
                return Err(BuildError::TasksWithoutTools);
            }
            declared.insert(TASKS_EXTENSION_ID.to_owned(), JsonObject::new());
        }
        let mut methods = BTreeMap::new();
        for provider in self.extensions {
            let identifier = provider.identifier();
            if !is_identifier(identifier) {
                return Err(BuildError::Identifier { identifier });
            }
            if declared
                .insert(identifier.to_owned(), provider.settings())
                .is_some()
            {
                return Err(BuildError::ExtensionTwice { identifier });
            }
            claim(&mut methods, &provider)?;
        }
        // Without subscriptions, nobody could hear of a change.
        let is_on = self.subscriptions.is_some();
        let kept = |found: Vec<Changes>| if is_on { found } else { Vec::new() };
        let tools = kept(self.tools.iter().filter_map(|one| one.changes()).collect());
        let resources = kept(self.resources.iter().filter_map(|x| x.changes()).collect());
        let prompts = kept(self.prompts.iter().filter_map(|x| x.changes()).collect());
        let mut capabilities = ServerCapabilities::default();
        if self.tools.is_some() {
            let mut shown = rmcp::model::ToolsCapability::default();
            shown.list_changed = (!tools.is_empty()).then_some(true);
            capabilities.tools = Some(shown);
        }
        if !self.resources.is_empty() {
            let mut shown = rmcp::model::ResourcesCapability::default();
            shown.list_changed = (!resources.is_empty()).then_some(true);
            shown.subscribe = shown.list_changed;
            capabilities.resources = Some(shown);
        }
        if !self.prompts.is_empty() {
            let mut shown = rmcp::model::PromptsCapability::default();
            shown.list_changed = (!prompts.is_empty()).then_some(true);
            capabilities.prompts = Some(shown);
        }
        let sources = [tools, resources, prompts].concat();
        if self.completion.is_some() {
            capabilities.completions = Some(JsonObject::new());
        }
        if !declared.is_empty() {
            capabilities.extensions = Some(declared.into_iter().collect());
        }
        let about = Implementation::new(self.identity.name(), self.identity.version())
            .with_description(self.identity.description());
        let mut config = ServerConfig::new(capabilities)
            .with_server_info(about)
            .with_protocol_version(PROTOCOL_VERSION);
        config.instructions = self.instructions;
        Ok(Server(
            Arc::new(Parts {
                config,
                tools: self.tools,
                resources: self.resources,
                prompts: self.prompts,
                skills: self.skills,
                completion: self.completion,
                input: self.input,
                subscriptions: self.subscriptions,
                tasks: self.tasks,
                sources,
                methods,
                count: AtomicU64::new(0),
            }),
            CancellationToken::new(),
            Find {
                caller: |_| None,
                name: |_| None,
            },
        ))
    }
}

/// Each listed resource has one owner, which is the provider that lists it.
fn owners(providers: &[Arc<dyn ResourceProvider>], uri: &str) -> usize {
    providers.iter().filter(|one| one.owns(uri)).count()
}

fn check_owners(providers: &[Arc<dyn ResourceProvider>]) -> Result<(), BuildError> {
    let mut seen = BTreeSet::new();
    for provider in providers {
        for uri in provider
            .resources()
            .into_iter()
            .map(|resource| resource.uri)
        {
            if !provider.owns(&uri) {
                return Err(BuildError::ResourceNotOwned { uri });
            }
            if owners(providers, &uri) > 1 || !seen.insert(uri.clone()) {
                return Err(BuildError::ResourceTwice { uri });
            }
        }
    }
    Ok(())
}

/// A client reads the page of a tool as a resource.
fn check_pages(
    tools: Option<&dyn ToolProvider>,
    resources: &[Arc<dyn ResourceProvider>],
) -> Result<(), BuildError> {
    for tool in tools.map(ToolProvider::tools).into_iter().flatten() {
        let page = tool.meta.as_ref().and_then(|meta| meta.get("ui"));
        let page = page.and_then(|ui| ui["resourceUri"].as_str());
        let Some(uri) = page.map(str::to_owned) else {
            continue;
        };
        match owners(resources, &uri) {
            0 => {
                let tool = tool.name.to_string();
                return Err(BuildError::PageNotOwned { tool, uri });
            },
            1 => {},
            _ => return Err(BuildError::ResourceTwice { uri }),
        }
    }
    Ok(())
}

fn check_names(providers: &[Arc<dyn PromptProvider>]) -> Result<(), BuildError> {
    let mut seen = BTreeSet::new();
    let prompts = providers.iter().flat_map(|one| one.prompts());
    for name in prompts.map(|prompt| prompt.name) {
        if !seen.insert(name.clone()) {
            return Err(BuildError::PromptTwice { name });
        }
    }
    Ok(())
}

/// Each skill has a URI of its own, and a provider that serves its `SKILL.md`.
fn check_skills(
    skills: &[Arc<dyn SkillProvider>],
    resources: &[Arc<dyn ResourceProvider>],
) -> Result<(), BuildError> {
    if !skills.is_empty() && resources.is_empty() {
        return Err(BuildError::SkillsWithoutResources);
    }
    let mut seen = BTreeSet::new();
    for uri in skills
        .iter()
        .flat_map(|one| one.skills())
        .map(|one| one.uri)
    {
        match owners(resources, &uri) {
            0 => return Err(BuildError::SkillNotOwned { uri }),
            1 => {},
            _ => return Err(BuildError::ResourceTwice { uri }),
        }
        if !seen.insert(uri.clone()) {
            return Err(BuildError::SkillTwice { uri });
        }
    }
    Ok(())
}

type Methods = BTreeMap<&'static str, Arc<dyn ExtensionProvider>>;

/// Whether the identifier of an extension has the form that the specification gives the keys of `_meta`, with a
/// prefix: labels with dots between them, a slash, and a name.
fn is_identifier(text: &str) -> bool {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric();
    let is_label = |label: &str| {
        label.starts_with(|first: char| first.is_ascii_alphabetic())
            && label.ends_with(is_plain)
            && label.chars().all(|one| is_plain(one) || one == '-')
    };
    let is_name = |name: &str| {
        name.starts_with(is_plain)
            && name.ends_with(is_plain)
            && name.chars().all(|one| is_plain(one) || "-_.".contains(one))
    };
    let parts = text.split_once('/');
    parts.is_some_and(|(prefix, name)| prefix.split('.').all(is_label) && is_name(name))
}

/// Gives each of an extension's methods to it, unless the method already has an owner.
fn claim(methods: &mut Methods, provider: &Arc<dyn ExtensionProvider>) -> Result<(), BuildError> {
    for method in provider.methods().iter().copied() {
        let taken = TAKEN
            .iter()
            .any(|taken| method == *taken || (taken.ends_with('/') && method.starts_with(taken)));
        if taken || methods.insert(method, Arc::clone(provider)).is_some() {
            return Err(BuildError::MethodTaken {
                identifier: provider.identifier(),
                method,
            });
        }
    }
    Ok(())
}

struct Parts {
    config: ServerConfig,
    tools: Option<Arc<dyn ToolProvider>>,
    resources: Vec<Arc<dyn ResourceProvider>>,
    prompts: Vec<Arc<dyn PromptProvider>>,
    skills: Vec<Arc<dyn SkillProvider>>,
    completion: Option<Arc<dyn CompletionProvider>>,
    input: Option<Arc<dyn InputProvider>>,
    subscriptions: Option<Arc<dyn SubscriptionProvider>>,
    tasks: Option<Arc<dyn TaskProvider>>,
    /// Where the providers report changes. Empty without subscriptions.
    sources: Vec<Changes>,
    methods: Methods,
    count: AtomicU64,
}

/// A server that is ready for a transport. A copy shares everything with the original.
#[derive(Clone)]
pub struct Server(Arc<Parts>, CancellationToken, Find);

/// Finds what a transport keeps beside each request.
#[derive(Clone, Copy)]
struct Find {
    caller: fn(&Extensions) -> Option<Caller>,
    name: fn(&Extensions) -> Option<NameHeader>,
}

impl Server {
    /// The transport cancels this when no more requests can come, so that subscriptions end with a result.
    /// Without a token, they have no end of their own.
    pub const fn closing(&self) -> &CancellationToken {
        &self.1
    }

    /// The same server for one connection. Its [`Self::closing`] can be cancelled without an end to the
    /// subscriptions of the others, and is cancelled with that of the original.
    #[must_use]
    pub fn connection(&self) -> Self {
        Self(Arc::clone(&self.0), self.1.child_token(), self.2)
    }

    /// Whether this is a task of the caller whose work may change something. A transport asks before it passes
    /// on a reply to the task. If the provider cannot tell, this says yes, so that a fault lets nobody in.
    pub async fn task_writes(&self, id: &str, caller: &Caller) -> bool {
        match &self.0.tasks {
            Some(provider) => match provider.writes(id, caller).await {
                Ok(writes) => writes,
                Err(error) => error.code != ErrorCode::INVALID_PARAMS,
            },
            None => false,
        }
    }

    /// Tells the server where a transport keeps the caller that it has verified. Without this, a caller is
    /// only who it says it is.
    #[must_use]
    pub const fn with_callers(mut self, find: fn(&Extensions) -> Option<Caller>) -> Self {
        self.2.caller = find;
        self
    }

    /// Tells the server where a transport keeps the header `Mcp-Name`. Without this, there is none to check.
    #[must_use]
    pub const fn with_names(mut self, find: fn(&Extensions) -> Option<NameHeader>) -> Self {
        self.2.name = find;
        self
    }

    /// Runs one request and logs how it ended.
    async fn answer<T, F>(
        &self,
        method: &'static str,
        request: RequestContext<RoleServer>,
        work: impl FnOnce(CallContext) -> F,
    ) -> Result<T, ErrorData>
    where
        F: Future<Output = Result<T, ErrorData>>,
    {
        let number = self.0.count.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let started = Instant::now();
        let trace = request.meta.get_traceparent();
        let trace = trace.and_then(TraceParent::parse);
        let context = CallContext::new(number, request, self.2.caller, self.1.clone());
        let (progress, notices) = (context.progress.clone(), context.notices.clone());
        let result = caught(async { work(context).await }).await;
        notices.end();
        progress.end().await;
        let outcome = match &result {
            Some(Ok(_)) => Outcome::Ok,
            Some(Err(_)) => Outcome::Error,
            None => Outcome::Panicked,
        };
        Event::new("request_finished")
            .request(number)
            .method(method)
            .outcome(outcome)
            .took(started.elapsed())
            .trace(trace)
            .info();
        result.unwrap_or_else(|| {
            let message = "the server failed; its log says where";
            Err(ErrorData::internal_error(message, None))
        })
    }

    /// Refuses a method that no provider covers.
    async fn missing<M: ConstString, T>(
        &self,
        request: RequestContext<RoleServer>,
    ) -> Result<T, ErrorData> {
        self.answer(M::VALUE, request, |_| async {
            Err(ErrorData::method_not_found::<M>())
        })
        .await
    }
}

impl Parts {
    /// Gives a request the means to ask the user. `about` is its method and what it asks for.
    fn with_input(
        &self,
        mut call: CallContext,
        about: &Value,
        responses: &mut Option<InputResponses>,
        state: &mut Option<String>,
    ) -> Result<CallContext, ErrorData> {
        if let Some(provider) = &self.input {
            let caller = json!([call.caller.name(), call.caller.is_verified()]);
            let questions = provider.begin(Round {
                subject: json!([about, caller]),
                capabilities: call.capabilities.clone(),
                responses: responses.take(),
                state: state.take(),
            })?;
            call.input = UserInput::new(questions);
        }
        Ok(call)
    }

    /// The values that the providers offer for an argument, or a name in a template.
    fn values(&self, request: &CompleteRequestParams) -> Option<Vec<String>> {
        let name = &request.argument.name;
        let given = request
            .context
            .iter()
            .filter_map(|one| one.arguments.as_ref());
        let given: BTreeMap<String, String> = given
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        match &request.r#ref {
            Reference::Prompt(prompt) => {
                let mut all = self.prompts.iter();
                all.find_map(|one| one.values(&prompt.name, name, &given))
            },
            Reference::Resource(template) => {
                let mut all = self.resources.iter();
                all.find_map(|one| one.values(&template.uri, name, &given))
            },
            _ => None,
        }
    }
}

/// Whoever passes a request on decides by its header, so the header has to name what the request names.
fn check_name(header: Option<NameHeader>, params: Option<&Value>) -> Result<(), ErrorData> {
    let name = params.and_then(|params| params["name"].as_str());
    let message = match (header, name) {
        (None, _) | (Some(NameHeader::Missing), None) => return Ok(()),
        (Some(NameHeader::Is(header)), Some(name)) if header == name => return Ok(()),
        (Some(NameHeader::Missing), Some(_)) => "the header Mcp-Name is missing",
        (Some(NameHeader::Unreadable), _) => "the header Mcp-Name cannot be read",
        (Some(NameHeader::Is(_)), _) => "the header Mcp-Name does not match the request",
    };
    Err(ErrorData::header_mismatch(message, None))
}

/// The page of a list that a request asks for.
fn requested<T>(
    items: Vec<T>,
    request: Option<PaginatedRequestParams>,
    name: impl Fn(&T) -> &str,
) -> Result<Page<T>, ErrorData> {
    let cursor = request.and_then(|request| request.cursor);
    page(items, cursor.as_deref(), PAGE_SIZE, name)
}

/// How long a subscription lasts if the caller has a token. Its token may have expired or been withdrawn meanwhile, so
/// the client has to come back with a valid one.
const LONGEST_SUBSCRIPTION: Duration = Duration::from_secs(3600);

/// Ends a subscription as the server does when it stops, once the caller's token was checked too long ago.
async fn until_the_token_is_old(
    caller: &Caller,
    mut listening: Pin<Box<dyn Future<Output = ()> + Send + '_>>,
    closing: CancellationToken,
) {
    if caller.is_verified() {
        let ended = tokio::time::timeout(LONGEST_SUBSCRIPTION, &mut listening).await;
        if ended.is_ok() {
            return;
        }
        closing.cancel();
    }
    listening.await;
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        self.0.config.clone()
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        const SUPPORTED: &[ProtocolVersion] = &[PROTOCOL_VERSION];
        Cow::Borrowed(SUPPORTED)
    }

    /// Older clients open with `initialize`, which revision 2026-07-28 does not have.
    fn initialize(
        &self,
        request: InitializeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<InitializeResult, ErrorData>> + Send + '_ {
        let version = request.protocol_version;
        Event::new("request_refused").method("initialize").info();
        std::future::ready(Err(ErrorData::unsupported_protocol_version(
            version,
            &[PROTOCOL_VERSION],
        )))
    }

    async fn discover(
        &self,
        context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, ErrorData> {
        self.answer(DiscoverRequestMethod::VALUE, context, |_| async {
            let mut result =
                DiscoverResult::from_server_info(vec![PROTOCOL_VERSION], self.get_info());
            result.ttl_ms = FRESH_FOR_MS;
            result.cache_scope = CacheScope::Private;
            Ok(result)
        })
        .await
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let Some(provider) = &self.0.tools else {
            return self.missing::<ListToolsRequestMethod, _>(context).await;
        };
        self.answer(ListToolsRequestMethod::VALUE, context, |_| async {
            let mut tools = provider.tools();
            tools.sort_by(|a, b| a.name.cmp(&b.name));
            let page = requested(tools, request, |tool| &tool.name)?;
            let mut result = ListToolsResult::with_all_items(page.items);
            result.next_cursor = page.next;
            result.ttl_ms = Some(FRESH_FOR_MS);
            result.cache_scope = Some(CacheScope::Private);
            Ok(result)
        })
        .await
    }

    /// Lets the HTTP transport compare the headers that repeat an argument with the call itself.
    fn get_tool(&self, name: &str) -> Option<Tool> {
        let mut tools = self.0.tools.as_ref()?.tools().into_iter();
        tools.find(|tool| tool.name == name)
    }

    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(provider) = &self.0.tools else {
            return self.missing::<CallToolRequestMethod, _>(context).await;
        };
        self.answer(CallToolRequestMethod::VALUE, context, |call| async {
            let about = json!([
                CallToolRequestMethod::VALUE,
                json!([request.name, request.arguments])
            ]);
            let (responses, state) = (&mut request.input_responses, &mut request.request_state);
            let mut call = self.0.with_input(call, &about, responses, state)?;
            call.background = Background::of(self.0.tasks.as_ref(), &call.capabilities);
            provider.call(request, call).await
        })
        .await
    }

    async fn get_task(
        &self,
        request: GetTaskParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetTaskResult, ErrorData> {
        let Some(provider) = &self.0.tasks else {
            return self.missing::<GetTaskMethod, _>(context).await;
        };
        self.answer(GetTaskMethod::VALUE, context, |call| async move {
            let task = provider.get(&request.task_id, &call.caller).await?;
            Ok(GetTaskResult::new(task))
        })
        .await
    }

    async fn update_task(
        &self,
        request: UpdateTaskParams,
        context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        let Some(provider) = &self.0.tasks else {
            return self.missing::<UpdateTaskMethod, _>(context).await;
        };
        self.answer(UpdateTaskMethod::VALUE, context, |call| async move {
            let replies = request.input_responses;
            provider
                .reply(&request.task_id, &call.caller, replies)
                .await
        })
        .await
    }

    async fn cancel_task(
        &self,
        request: CancelTaskParams,
        context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        let Some(provider) = &self.0.tasks else {
            return self.missing::<CancelTaskMethod, _>(context).await;
        };
        self.answer(CancelTaskMethod::VALUE, context, |call| async move {
            provider.cancel(&request.task_id, &call.caller).await
        })
        .await
    }

    fn accepted_subscription_filter(
        &self,
        requested: &SubscriptionFilter,
    ) -> Option<SubscriptionFilter> {
        let provider = self.0.subscriptions.as_ref()?;
        let mut accepted = requested.supported_by(&self.0.config.capabilities);
        if let Some(uris) = &mut accepted.resource_subscriptions {
            let live = |uri: &String| {
                let mut all = self.0.resources.iter();
                all.any(|one| one.changes().is_some() && one.owns(uri))
            };
            uris.retain(live);
        }
        accepted.resource_subscriptions = accepted
            .resource_subscriptions
            .filter(|uris| !uris.is_empty());
        provider.prepare(&accepted, &self.0.sources);
        Some(accepted)
    }

    async fn listen(&self, subscription: SubscriptionContext) -> Result<(), ErrorData> {
        let context = subscription.request_context().clone();
        let Some(provider) = &self.0.subscriptions else {
            return self
                .missing::<SubscriptionsListenRequestMethod, _>(context)
                .await;
        };
        let closing = self.1.child_token();
        self.answer(
            SubscriptionsListenRequestMethod::VALUE,
            context,
            |call| async move {
                let listening = provider.listen(&self.0.sources, subscription, closing.clone());
                until_the_token_is_old(&call.caller, listening, closing).await;
                Ok(())
            },
        )
        .await
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        let Some((method, provider)) = self.0.methods.get_key_value(request.method.as_str()) else {
            return self
                .answer("unknown", context, |_| async {
                    Err(ErrorData::new(
                        ErrorCode::METHOD_NOT_FOUND,
                        request.method,
                        None,
                    ))
                })
                .await;
        };
        let header = (self.2.name)(&context.extensions).filter(|_| provider.named(method));
        self.answer(method, context, |call| async {
            check_name(header, request.params.as_ref())?;
            let mut result = provider.handle(method, request.params, call).await?;
            result
                .entry("resultType")
                .or_insert_with(|| Value::from("complete"));
            Ok(CustomResult::new(Value::Object(result)))
        })
        .await
    }

    async fn complete(
        &self,
        request: CompleteRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CompleteResult, ErrorData> {
        let Some(provider) = &self.0.completion else {
            return self.missing::<CompleteRequestMethod, _>(context).await;
        };
        self.answer(CompleteRequestMethod::VALUE, context, |call| async move {
            provider.check(&call)?;
            let values = self.0.values(&request).ok_or_else(|| {
                ErrorData::invalid_params("no such prompt, template, or argument", None)
            })?;
            let info = provider.complete(&request.argument.value, values, &call)?;
            Ok(CompleteResult::new(info))
        })
        .await
    }

    async fn get_prompt(
        &self,
        mut request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        let providers = &self.0.prompts;
        if providers.is_empty() {
            return self.missing::<GetPromptRequestMethod, _>(context).await;
        }
        self.answer(GetPromptRequestMethod::VALUE, context, |call| async {
            let lists = |one: &&Arc<dyn PromptProvider>| {
                one.prompts()
                    .iter()
                    .any(|prompt| prompt.name == request.name)
            };
            let Some(provider) = providers.iter().find(lists) else {
                return Err(ErrorData::invalid_params("unknown prompt", None));
            };
            let about = json!([
                GetPromptRequestMethod::VALUE,
                json!([request.name, request.arguments])
            ]);
            let (responses, state) = (&mut request.input_responses, &mut request.request_state);
            let call = self.0.with_input(call, &about, responses, state)?;
            provider.get(request, call).await
        })
        .await
    }

    async fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        let providers = &self.0.prompts;
        if providers.is_empty() {
            return self.missing::<ListPromptsRequestMethod, _>(context).await;
        }
        self.answer(ListPromptsRequestMethod::VALUE, context, |_| async {
            let mut all: Vec<_> = providers.iter().flat_map(|one| one.prompts()).collect();
            all.sort_by(|a, b| a.name.cmp(&b.name));
            let page = requested(all, request, |prompt| &prompt.name)?;
            let mut result = ListPromptsResult::with_all_items(page.items);
            result.next_cursor = page.next;
            Ok(result
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private))
        })
        .await
    }

    async fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let providers = &self.0.resources;
        if providers.is_empty() {
            return self.missing::<ListResourcesRequestMethod, _>(context).await;
        }
        self.answer(ListResourcesRequestMethod::VALUE, context, |_| async {
            let mut all: Vec<_> = providers.iter().flat_map(|one| one.resources()).collect();
            all.sort_by(|a, b| a.uri.cmp(&b.uri));
            let page = requested(all, request, |resource| &resource.uri)?;
            let mut result = ListResourcesResult::with_all_items(page.items);
            result.next_cursor = page.next;
            Ok(result
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private))
        })
        .await
    }

    async fn list_skills(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListSkillsResult, ErrorData> {
        let providers = &self.0.skills;
        if providers.is_empty() {
            return self.missing::<ListSkillsRequestMethod, _>(context).await;
        }
        self.answer(ListSkillsRequestMethod::VALUE, context, |_| async {
            let mut all: Vec<_> = providers.iter().flat_map(|one| one.skills()).collect();
            all.sort_by(|a, b| a.uri.cmp(&b.uri));
            let page = requested(all, request, |skill| &skill.uri)?;
            let mut result = ListSkillsResult::with_all_items(page.items);
            result.next_cursor = page.next;
            Ok(result
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private))
        })
        .await
    }

    async fn get_skill(
        &self,
        request: GetSkillRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetSkillResult, ErrorData> {
        let providers = &self.0.skills;
        if providers.is_empty() {
            return self.missing::<GetSkillRequestMethod, _>(context).await;
        }
        self.answer(GetSkillRequestMethod::VALUE, context, |_| async {
            let found = providers.iter().find_map(|one| one.skill(&request.uri));
            let skill = found.ok_or_else(|| {
                ErrorData::invalid_params("no such skill", Some(json!({"uri": request.uri})))
            })?;
            Ok(GetSkillResult::new(skill)
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private))
        })
        .await
    }

    async fn read_resource_directory(
        &self,
        request: ReadResourceDirectoryRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceDirectoryResult, ErrorData> {
        type Method = ReadResourceDirectoryRequestMethod;
        let providers = &self.0.skills;
        if providers.is_empty() {
            return self.missing::<Method, _>(context).await;
        }
        self.answer(Method::VALUE, context, |_| async {
            let found = providers.iter().find_map(|one| one.folder(&request.uri));
            let mut inside = found.ok_or_else(|| {
                ErrorData::invalid_params("no such folder", Some(json!({"uri": request.uri})))
            })?;
            inside.sort_by(|a, b| a.uri.cmp(&b.uri));
            let page = page(inside, request.cursor.as_deref(), PAGE_SIZE, |one| &one.uri)?;
            let mut result = ReadResourceDirectoryResult::with_all_items(page.items);
            result.next_cursor = page.next;
            Ok(result
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private))
        })
        .await
    }

    async fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        type Method = ListResourceTemplatesRequestMethod;
        let providers = &self.0.resources;
        if providers.is_empty() {
            return self.missing::<Method, _>(context).await;
        }
        self.answer(Method::VALUE, context, |_| async {
            let mut all: Vec<_> = providers.iter().flat_map(|one| one.templates()).collect();
            all.sort_by(|a, b| a.uri_template.cmp(&b.uri_template));
            let page = requested(all, request, |template| &template.uri_template)?;
            let mut result = ListResourceTemplatesResult::with_all_items(page.items);
            result.next_cursor = page.next;
            Ok(result
                .with_ttl_ms(FRESH_FOR_MS)
                .with_cache_scope(CacheScope::Private))
        })
        .await
    }

    async fn read_resource(
        &self,
        mut request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let providers = &self.0.resources;
        if providers.is_empty() {
            return self.missing::<ReadResourceRequestMethod, _>(context).await;
        }
        self.answer(ReadResourceRequestMethod::VALUE, context, |call| async {
            let owner = providers.iter().find(|one| one.owns(&request.uri));
            let Some(provider) = owner else {
                let data = json!({"uri": request.uri});
                return Err(ErrorData::invalid_params("Resource not found", Some(data)));
            };
            let is_retry = request.input_responses.is_some() || request.request_state.is_some();
            let about = json!([ReadResourceRequestMethod::VALUE, json!(request.uri)]);
            let (responses, state) = (&mut request.input_responses, &mut request.request_state);
            let call = self.0.with_input(call, &about, responses, state)?;
            let mut response = provider.read(request, call).await?;
            // The specification requires both hints. Without them, a result is stale at once.
            if let ReadResourceResponse::Complete(result) = &mut response {
                // What depends on a user's answers must not be kept for a request without them.
                result.ttl_ms = result.ttl_ms.filter(|_| !is_retry).or(Some(0));
                result.cache_scope.get_or_insert(CacheScope::Private);
            }
            Ok(response)
        })
        .await
    }
}
