//! The folders as skills, and their files as resources.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use mcpref_content::{File, Refused, encode, mime_type};
use mcpref_core::{Answer, CallContext, ResourceProvider, SkillProvider};
use rmcp::ErrorData;
use rmcp::model::{
    CacheScope, DIRECTORY_MIME_TYPE, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, Resource, ResourceContents, SKILL_MD, Skill, SkillResource, SkillResources,
};
use serde_json::json;

use crate::header;

/// How long a client may keep a file: five minutes. The files do not change while the server runs.
const FRESH_FOR_MS: u64 = 300_000;

/// What every client has to accept in one skill. It may refuse more.
const MOST_FILES: usize = 512;
const MOST_BYTES: u64 = 16 * 1024 * 1024;

/// The skills of one folder.
#[derive(Debug, Default)]
pub struct Skills {
    /// Each skill with its `SKILL.md`, by the URI of that file.
    entries: BTreeMap<String, (Skill, Resource)>,
    /// Every file of every skill, by URI.
    files: BTreeMap<String, ResourceContents>,
    /// What each folder in a skill holds, by URI.
    folders: BTreeMap<String, BTreeMap<String, Resource>>,
}

impl Skills {
    /// Makes a skill from each folder with a `SKILL.md`. `kind` is the name of the folder that holds them
    /// all, for the reasons. `lost` is what could not be read there: a skill is served whole, or not at all.
    pub fn new(kind: &str, files: &[File], lost: &[Refused]) -> (Self, Vec<Refused>) {
        let mut found = Self::default();
        let mut refused = Vec::new();
        let mut refuse = |path: &str, reason: &str| {
            refused.push(Refused::new(format!("{kind}/{path}"), reason));
        };
        let mut used = BTreeSet::new();
        for file in files.iter().filter(|file| split(&file.path).1 == SKILL_MD) {
            let (folder, _) = split(&file.path);
            let inside = files.iter().filter(|file| is_in(&file.path, folder));
            let inside: Vec<_> = inside.collect();
            used.extend(inside.iter().map(|file| &file.path));
            used.insert(&file.path);
            let shown = Refused::new(format!("{kind}/{folder}"), "").path;
            let is_whole = !lost.iter().any(|one| is_in(&one.path, &shown));
            match skill(folder, file, &inside, is_whole) {
                Ok(skill) => found.add(skill, folder, &inside),
                Err(reason) => refuse(&file.path, &reason),
            }
        }
        for file in files.iter().filter(|file| !used.contains(&file.path)) {
            refuse(
                &file.path,
                "it is in no skill; a skill is a folder with a SKILL.md that can be read",
            );
        }
        (found, refused)
    }

    fn add(&mut self, skill: Skill, folder: &str, files: &[&File]) {
        for file in files {
            let mut about = resource(file);
            let mut path = file.path.as_str();
            // Each folder up to that of the skill lists the one below it.
            while path != folder {
                let (parent, _) = split(path);
                let inside = self.folders.entry(uri(parent)).or_default();
                inside.insert(about.uri.clone(), about);
                about =
                    Resource::new(uri(parent), split(parent).1).with_mime_type(DIRECTORY_MIME_TYPE);
                path = parent;
            }
            self.files.insert(uri(&file.path), contents(file));
        }
        let main = files.iter().find(|file| uri(&file.path) == skill.uri);
        if let Some(main) = main {
            let mut listed = resource(main);
            listed.name.clone_from(&skill.frontmatter.name);
            listed.description = Some(skill.frontmatter.description.clone());
            self.entries.insert(skill.uri.clone(), (skill, listed));
        }
    }
}

/// The entry of a skill, or why there is none.
fn skill(folder: &str, main: &File, files: &[&File], is_whole: bool) -> Result<Skill, String> {
    if folder.is_empty() {
        return Err("a skill needs a folder of its own".to_owned());
    }
    if !is_whole {
        return Err("a file of this skill cannot be served, so the skill cannot either".to_owned());
    }
    let size = files.iter().map(|file| size(file)).sum::<u64>();
    if files.len() > MOST_FILES || size > MOST_BYTES {
        let count = files.len();
        return Err(format!(
            "the skill has {count} files and {size} bytes; use at most {MOST_FILES} files and {MOST_BYTES} bytes"
        ));
    }
    let header = header::read(&main.bytes, split(folder).1)?;
    let files = files.iter();
    let files = files.map(|file| SkillResource::from_bytes(uri(&file.path), &file.bytes));
    let files = SkillResources::Files(files.collect());
    let skill = Skill::new(uri(&main.path), header, files);
    skill.validate().map_err(|error| error.to_string())?;
    Ok(skill)
}

/// The folder that holds a path, and the last name in it.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn is_in(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn uri(path: &str) -> String {
    format!("skill://{}", encode(path))
}

fn size(file: &File) -> u64 {
    u64::try_from(file.bytes.len()).unwrap_or(u64::MAX)
}

fn kind(file: &File) -> &'static str {
    mime_type(&file.path, std::str::from_utf8(&file.bytes).is_ok())
}

fn resource(file: &File) -> Resource {
    Resource::new(uri(&file.path), split(&file.path).1)
        .with_mime_type(kind(file))
        .with_size(size(file))
}

/// The client compares the bytes with the digest, so they go out as they are.
fn contents(file: &File) -> ResourceContents {
    let uri = uri(&file.path);
    let contents = std::str::from_utf8(&file.bytes).map_or_else(
        |_| ResourceContents::blob(BASE64_STANDARD.encode(&file.bytes), &uri),
        |text| ResourceContents::text(text, &uri),
    );
    contents.with_mime_type(kind(file))
}

impl SkillProvider for Skills {
    fn skills(&self) -> Vec<Skill> {
        self.entries
            .values()
            .map(|(skill, _)| skill.clone())
            .collect()
    }

    fn skill(&self, uri: &str) -> Option<Skill> {
        self.entries.get(uri).map(|(skill, _)| skill.clone())
    }

    fn folder(&self, uri: &str) -> Option<Vec<Resource>> {
        let inside = self.folders.get(uri)?;
        Some(inside.values().cloned().collect())
    }
}

/// The list holds each `SKILL.md`, and `resources/read` also gives the other files.
impl ResourceProvider for Skills {
    fn resources(&self) -> Vec<Resource> {
        self.entries
            .values()
            .map(|(_, listed)| listed.clone())
            .collect()
    }

    fn owns(&self, uri: &str) -> bool {
        self.files.contains_key(uri)
    }

    fn read(
        &self,
        request: ReadResourceRequestParams,
        _: CallContext,
    ) -> Answer<'_, ReadResourceResponse> {
        let found = self.files.get(&request.uri).map(|contents| {
            ReadResourceResult::new(vec![contents.clone()])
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
