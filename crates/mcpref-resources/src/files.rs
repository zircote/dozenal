//! The files as resources.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use mcpref_content::{File, Refused, mime_type};
use mcpref_core::{Answer, CallContext, ResourceProvider};
use rmcp::ErrorData;
use rmcp::model::{
    CacheScope, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ResourceTemplate,
};
use serde_json::json;

use crate::about::{About, Notes};
use crate::template::Template;
use crate::uri;

/// The file that describes the others. It is not a resource itself.
const NOTES: &str = "resources.toml";

/// How long a client may keep a file: five minutes. The files do not change while the server runs.
const FRESH_FOR_MS: u64 = 300_000;

/// The files of one folder.
#[derive(Debug, Default)]
pub struct Resources {
    /// Each resource with its content, by URI.
    files: BTreeMap<String, (Resource, ResourceContents)>,
    templates: Vec<(ResourceTemplate, Template)>,
    /// The path of each file.
    paths: Vec<String>,
}

impl Resources {
    /// Makes a resource from each file. `kind` is the name of the folder, for the reasons. What
    /// `resources.toml` gets wrong is refused, and the files are still there.
    pub fn new(kind: &str, files: Vec<File>) -> (Self, Vec<Refused>) {
        let mut refused = Vec::new();
        let notes_path = format!("{kind}/{NOTES}");
        let mut refuse = |reason: String| refused.push(Refused::new(&notes_path, reason));
        let mut found = Self::default();

        let (notes, files): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|file| file.path == NOTES);
        let mut notes = notes.first().map_or_else(Notes::default, |file| {
            read_notes(&file.bytes).unwrap_or_else(|reason| {
                refuse(reason);
                Notes::default()
            })
        });
        for file in files {
            let mut about = notes.files.remove(&file.path).unwrap_or_default();
            if let Some(fault) = about.fault() {
                refuse(format!("'{}': {fault}", file.path));
                about.mime_type = None;
            }
            found.paths.push(file.path.clone());
            found.add(file, about);
        }
        for path in notes.files.keys() {
            refuse(format!("'{path}': there is no such file"));
        }
        for (path, about) in notes.templates {
            match template(&path, about, &found.paths) {
                Ok(template) => found.templates.push(template),
                Err(fault) => refuse(format!("the template '{path}': {fault}")),
            }
        }
        (found, refused)
    }

    fn add(&mut self, file: File, about: About) {
        let uri = uri::of(&file.path);
        let size = u64::try_from(file.bytes.len()).unwrap_or(u64::MAX);
        let text = String::from_utf8(file.bytes);
        let kind = about
            .mime_type
            .unwrap_or_else(|| mime_type(&file.path, text.is_ok()).to_owned());
        let contents = match text {
            Ok(text) => ResourceContents::text(text, &uri),
            Err(error) => ResourceContents::blob(BASE64_STANDARD.encode(error.as_bytes()), &uri),
        };
        let mut resource = Resource::new(&uri, file.path)
            .with_mime_type(&kind)
            .with_size(size);
        resource.title = about.title;
        resource.description = about.description;
        self.files
            .insert(uri, (resource, contents.with_mime_type(kind)));
    }
}

fn read_notes(bytes: &[u8]) -> Result<Notes, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8".to_owned())?;
    // The message of this error has several lines, with a drawing of the place.
    toml::from_str(text).map_err(|error| {
        let line = error.span().map_or(1, |span| {
            text.get(..span.start)
                .unwrap_or_default()
                .matches('\n')
                .count()
                + 1
        });
        format!("line {line}: {}", error.message())
    })
}

fn template(
    path: &str,
    about: About,
    files: &[String],
) -> Result<(ResourceTemplate, Template), &'static str> {
    if let Some(fault) = about.fault() {
        return Err(fault);
    }
    let template = Template::parse(path)?;
    if !files.iter().any(|file| template.covers(file)) {
        return Err("it stands for no file");
    }
    let mut shown = ResourceTemplate::new(&template.uri, path);
    shown.title = about.title;
    shown.description = about.description;
    shown.mime_type = about.mime_type;
    Ok((shown, template))
}

impl ResourceProvider for Resources {
    fn resources(&self) -> Vec<Resource> {
        self.files
            .values()
            .map(|(about, _)| about.clone())
            .collect()
    }

    fn templates(&self) -> Vec<ResourceTemplate> {
        self.templates
            .iter()
            .map(|(shown, _)| shown.clone())
            .collect()
    }

    fn owns(&self, uri: &str) -> bool {
        self.files.contains_key(uri)
    }

    /// The values that lead to a file, together with those that the client has already.
    fn values(
        &self,
        template: &str,
        name: &str,
        given: &BTreeMap<String, String>,
    ) -> Option<Vec<String>> {
        let mut templates = self.templates.iter().map(|(_, template)| template);
        let template = templates.find(|one| one.uri == template && one.has(name))?;
        let fits = |found: &BTreeMap<&str, &str>| {
            let mut found = found.iter().filter(|(key, _)| **key != name);
            found.all(|(key, value)| given.get(*key).is_none_or(|given| given == value))
        };
        let read = self.paths.iter().filter_map(|path| template.read(path));
        let values: BTreeSet<&str> = read
            .filter(fits)
            .filter_map(|found| found.get(name).copied())
            .collect();
        Some(values.into_iter().map(str::to_owned).collect())
    }

    fn read(
        &self,
        request: ReadResourceRequestParams,
        _: CallContext,
    ) -> Answer<'_, ReadResourceResponse> {
        let found = self.files.get(&request.uri).map(|(_, contents)| {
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
