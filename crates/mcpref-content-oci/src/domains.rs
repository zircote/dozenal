//! One provider for every domain, so that the server has one place to add a mount to.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use mcpref_content::{File, Refused};
use mcpref_core::{
    Answer, CallContext, Change, Changes, PromptProvider, ResourceProvider, SkillProvider,
};
use rmcp::ErrorData;
use rmcp::model::{
    GetPromptRequestParams, GetPromptResponse, Prompt, ReadResourceRequestParams,
    ReadResourceResponse, Resource, ResourceTemplate, Skill,
};
use serde_json::json;

use crate::{Digest, Kind, Limits, Mount, OciError, map};

/// What serves the files of one kind. A skill is served twice: as a skill, and as the resources
/// that are its files.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct Served {
    /// Serves resources.
    pub resources: Option<Arc<dyn ResourceProvider>>,
    /// Serves prompts, each under the name of its file.
    pub prompts: Option<Arc<dyn PromptProvider>>,
    /// Serves skills.
    pub skills: Option<Arc<dyn SkillProvider>>,
}

impl Served {
    /// Resources.
    pub fn resources(provider: Arc<dyn ResourceProvider>) -> Self {
        Self {
            resources: Some(provider),
            ..Self::default()
        }
    }

    /// Prompts.
    pub fn prompts(provider: Arc<dyn PromptProvider>) -> Self {
        Self {
            prompts: Some(provider),
            ..Self::default()
        }
    }

    /// Skills, and their files as resources.
    pub fn skills<T: SkillProvider + ResourceProvider + 'static>(provider: Arc<T>) -> Self {
        Self {
            resources: Some(Arc::clone(&provider) as _),
            prompts: None,
            skills: Some(provider),
        }
    }
}

/// Makes what serves the files of one kind, and says which files it refused. It gets the name of
/// the folder for its reasons, the files, and what could not be read among them.
pub type Make = fn(&str, Vec<File>, &[Refused]) -> (Served, Vec<Refused>);

/// One mount, loaded: what it serves under its domain.
#[derive(Clone)]
pub struct Domain {
    digest: Digest,
    resources: Vec<Arc<dyn ResourceProvider>>,
    prompts: Vec<Arc<dyn PromptProvider>>,
    skills: Vec<Arc<dyn SkillProvider>>,
    /// How many files the mount holds of each kind.
    counts: BTreeMap<Kind, usize>,
    /// Whether a request made it while the server ran. Only such a domain can be removed.
    at_run_time: bool,
}

impl Domain {
    /// Loads a mount: reads its files with [`Limits::tree`], maps them, and gives the files of each
    /// kind to the crate that serves it. `makers` holds each kind that is built in. The second
    /// result is what cannot be served, with its path in the artifact.
    ///
    /// # Errors
    ///
    /// What [`Limits::tree`] and [`map`] return.
    pub fn load(
        mount: &Mount,
        limits: &Limits,
        makers: &[(Kind, Make)],
    ) -> Result<(Self, Vec<Refused>), OciError> {
        let built: Vec<Kind> = makers.iter().map(|(kind, _)| *kind).collect();
        let mapped = map(&limits.tree(mount)?, mount, &built)?;
        let mut domain = Self {
            digest: mount.digest,
            resources: Vec::new(),
            prompts: Vec::new(),
            skills: Vec::new(),
            counts: BTreeMap::new(),
            at_run_time: false,
        };
        let mut refused = mapped.refused;
        for mut part in mapped.parts {
            let make = makers.iter().find(|(kind, _)| *kind == part.kind);
            let Some((_, make)) = make else {
                continue;
            };
            domain.counts.insert(part.kind, part.files.len());
            let files = std::mem::take(&mut part.files);
            // With no name for the folder, each refusal starts at the path that the file was given.
            let (served, more) = make("", files, &part.lost);
            domain.resources.extend(served.resources);
            domain.prompts.extend(served.prompts);
            domain.skills.extend(served.skills);
            refused.extend(more.into_iter().map(|file| Refused {
                path: part.place(&mount.domain, &file.path),
                reason: file.reason,
            }));
        }
        Ok((domain, refused))
    }

    /// The digest of the manifest of the artifact.
    pub const fn digest(&self) -> Digest {
        self.digest
    }

    /// How many files of a kind the mount holds.
    pub fn count(&self, kind: Kind) -> usize {
        self.counts.get(&kind).copied().unwrap_or_default()
    }
}

/// Every domain, as one provider of resources, prompts, and skills. A read copies what it needs
/// and lets go, so a mount can be added while the server answers.
#[derive(Default)]
pub struct Domains {
    map: RwLock<BTreeMap<String, Arc<Domain>>>,
    /// Where a change of the domains is reported, if the domains can change while the server runs.
    changes: Option<Changes>,
}

impl Domains {
    /// Adds a domain that is loaded completely. A mount that failed never gets here.
    ///
    /// # Errors
    ///
    /// [`OciError::DomainTaken`] when there is a domain with this name. Nothing changes then.
    pub fn add(&self, name: &str, domain: Domain) -> Result<(), OciError> {
        let domain = Arc::new(domain);
        let mut domains = self.map.write().unwrap_or_else(PoisonError::into_inner);
        let is_taken = domains.contains_key(name);
        if !is_taken {
            domains.insert(name.to_owned(), domain);
        }
        drop(domains);
        if is_taken {
            return Err(OciError::DomainTaken {
                domain: name.to_owned(),
            });
        }
        Ok(())
    }

    /// Domains that can change while the server runs, and that report each change. With
    /// [`Self::default`], the server tells its clients that the lists never change.
    #[must_use]
    pub fn reporting() -> Self {
        Self {
            map: RwLock::default(),
            changes: Some(Changes::default()),
        }
    }

    /// Says which lists a domain changed that was added or removed. A skill has no list that can
    /// report a change, so it counts as its files, which are resources.
    fn report(&self, domain: &Domain) {
        let Some(changes) = &self.changes else {
            return;
        };
        if domain.count(Kind::Prompts) > 0 {
            changes.report(&Change::Prompts);
        }
        if domain.count(Kind::Resources) + domain.count(Kind::Skills) > 0 {
            changes.report(&Change::Resources);
        }
    }

    /// Adds a domain that a request asked for while the server runs, unless its name is taken or
    /// there are `most` domains already. Both are decided in one step, so two requests at once
    /// cannot pass the limit together. Nothing changes when it fails.
    pub(crate) fn admit(
        &self,
        name: &str,
        mut domain: Domain,
        most: usize,
    ) -> Result<(), OciError> {
        domain.at_run_time = true;
        let domain = Arc::new(domain);
        let mut domains = self.map.write().unwrap_or_else(PoisonError::into_inner);
        let fault = if domains.contains_key(name) {
            Some(OciError::DomainTaken {
                domain: name.to_owned(),
            })
        } else if domains.len() >= most {
            Some(OciError::TooManyMounts {
                most,
                found: domains.len() + 1,
            })
        } else {
            domains.insert(name.to_owned(), Arc::clone(&domain));
            None
        };
        drop(domains);
        if let Some(fault) = fault {
            return Err(fault);
        }
        // After the change, so that a client that reads again gets the new lists.
        self.report(&domain);
        Ok(())
    }

    /// Removes a domain that a request added while the server runs, and gives its digest. A domain
    /// of the start stays, whoever asks. When something is in `named`, the domain stays too unless it
    /// holds that: this artifact, or nothing.
    pub(crate) fn remove(
        &self,
        name: &str,
        named: &OnceLock<Option<Digest>>,
    ) -> Result<Digest, OciError> {
        let mut domains = self.map.write().unwrap_or_else(PoisonError::into_inner);
        let held = domains.get(name).map(|domain| domain.digest);
        if held.is_some() && named.get().is_some_and(|named| *named != held) {
            return Err(OciError::DomainChanged {
                domain: name.to_owned(),
            });
        }
        let at_run_time = domains.get(name).map(|domain| domain.at_run_time);
        let removed = match at_run_time {
            Some(true) => domains.remove(name),
            _ => None,
        };
        drop(domains);
        match (removed, at_run_time) {
            (Some(domain), _) => {
                self.report(&domain);
                Ok(domain.digest)
            },
            (None, Some(_)) => Err(OciError::StartUpDomain {
                domain: name.to_owned(),
            }),
            (None, None) => Err(OciError::NoSuchDomain {
                domain: crate::digest::shown(name, 80),
            }),
        }
    }

    /// The digest of the artifact of a domain, if there is such a domain.
    pub fn digest(&self, name: &str) -> Option<Digest> {
        let domains = self.map.read().unwrap_or_else(PoisonError::into_inner);
        let digest = domains.get(name).map(|domain| domain.digest);
        drop(domains);
        digest
    }

    /// How many domains there are.
    pub fn len(&self) -> usize {
        let domains = self.map.read().unwrap_or_else(PoisonError::into_inner);
        let count = domains.len();
        drop(domains);
        count
    }

    /// Whether there is no domain.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Every domain with its name, sorted by name.
    fn all(&self) -> Vec<(String, Arc<Domain>)> {
        let domains = self.map.read().unwrap_or_else(PoisonError::into_inner);
        let all = domains.iter();
        let all = all.map(|(name, domain)| (name.clone(), Arc::clone(domain)));
        let all = all.collect();
        drop(domains);
        all
    }

    fn resource_providers(&self) -> impl Iterator<Item = Arc<dyn ResourceProvider>> {
        let all = self.all().into_iter();
        all.flat_map(|(_, domain)| domain.resources.clone())
    }

    fn skill_providers(&self) -> impl Iterator<Item = Arc<dyn SkillProvider>> {
        let all = self.all().into_iter();
        all.flat_map(|(_, domain)| domain.skills.clone())
    }

    /// What serves a prompt, and the name that it has there. The domain ends at the first `_`,
    /// because a domain has none.
    fn prompt(&self, name: &str) -> Option<(Arc<dyn PromptProvider>, String)> {
        let (domain, name) = name.split_once('_')?;
        let domains = self.map.read().unwrap_or_else(PoisonError::into_inner);
        let domain = domains.get(domain).map(Arc::clone);
        drop(domains);
        let domain = domain?;
        let providers = domain.prompts.iter();
        let mut providers = providers.filter(|one| one.prompts().iter().any(|p| p.name == name));
        let provider = providers.next()?;
        Some((Arc::clone(provider), name.to_owned()))
    }
}

impl ResourceProvider for Domains {
    fn changes(&self) -> Option<Changes> {
        self.changes.clone()
    }

    fn resources(&self) -> Vec<Resource> {
        self.resource_providers()
            .flat_map(|one| one.resources())
            .collect()
    }

    fn templates(&self) -> Vec<ResourceTemplate> {
        self.resource_providers()
            .flat_map(|one| one.templates())
            .collect()
    }

    fn owns(&self, uri: &str) -> bool {
        self.resource_providers().any(|one| one.owns(uri))
    }

    fn read(
        &self,
        request: ReadResourceRequestParams,
        context: CallContext,
    ) -> Answer<'_, ReadResourceResponse> {
        let owner = self.resource_providers().find(|one| one.owns(&request.uri));
        Box::pin(async move {
            let Some(owner) = owner else {
                let data = json!({"uri": request.uri});
                return Err(ErrorData::invalid_params("Resource not found", Some(data)));
            };
            owner.read(request, context).await
        })
    }

    fn values(
        &self,
        template: &str,
        name: &str,
        given: &BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        self.resource_providers()
            .find_map(|one| one.values(template, name, given))
    }
}

impl SkillProvider for Domains {
    fn skills(&self) -> Vec<Skill> {
        self.skill_providers()
            .flat_map(|one| one.skills())
            .collect()
    }

    fn skill(&self, uri: &str) -> Option<Skill> {
        self.skill_providers().find_map(|one| one.skill(uri))
    }

    fn folder(&self, uri: &str) -> Option<Vec<Resource>> {
        self.skill_providers().find_map(|one| one.folder(uri))
    }
}

/// Each prompt has the domain before its name: `summarize` in `handbook` is `handbook_summarize`.
impl PromptProvider for Domains {
    fn changes(&self) -> Option<Changes> {
        self.changes.clone()
    }

    fn prompts(&self) -> Vec<Prompt> {
        let mut prompts = Vec::new();
        for (name, domain) in self.all() {
            let found = domain.prompts.iter().flat_map(|one| one.prompts());
            prompts.extend(found.map(|mut prompt| {
                prompt.name = format!("{name}_{}", prompt.name);
                prompt
            }));
        }
        prompts
    }

    fn get(
        &self,
        mut request: GetPromptRequestParams,
        context: CallContext,
    ) -> Answer<'_, GetPromptResponse> {
        let found = self.prompt(&request.name);
        Box::pin(async move {
            let Some((provider, name)) = found else {
                return Err(ErrorData::invalid_params("unknown prompt", None));
            };
            request.name = name;
            provider.get(request, context).await
        })
    }

    fn values(
        &self,
        prompt: &str,
        argument: &str,
        given: &BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        let (provider, name) = self.prompt(prompt)?;
        provider.values(&name, argument, given)
    }
}
