// Adds a working sample of a tool, an event, or a feature to this project, with a test.
//
// usage: node scripts/new.mjs tool NAME
//        node scripts/new.mjs event NAME
//        node scripts/new.mjs feature NAME
// exit:  0 ok, 2 usage, 3 it exists already, 4 a file is not as expected
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const KEYWORDS = new Set(('abstract as async await become box break const continue crate do dyn else enum extern false final fn for gen '
  + 'if impl in let loop macro match mod move mut override priv pub ref return self static struct super trait true try type typeof '
  + 'unsafe unsized use virtual where while yield').split(' '));

class Stop extends Error {
  constructor(code, message, fix) {
    super(message);
    this.code = code;
    this.fix = fix;
  }
}

const read = (path) => {
  if (!existsSync(path)) throw new Stop(4, `cannot find ${path}`, 'run this in the root folder of the project');
  return readFileSync(path, 'utf8');
};

// Nothing is written until every change is known to fit.
const changes = new Map();
const created = [];
const text = (path) => changes.get(path) ?? read(path);
function insert(path, pattern, line, why) {
  const old = text(path);
  const match = pattern.exec(old);
  if (!match) throw new Stop(4, `cannot find ${why} in ${path}`, 'put it back as the template has it, or add the lines by hand');
  const at = match.index + match[0].length;
  changes.set(path, old.slice(0, at) + line + old.slice(at));
}
function create(path, content) {
  if (existsSync(path)) throw new Stop(3, `${path} exists already`, 'choose another name');
  changes.set(path, content.trimStart());
  created.push(path);
}

// `prefix` is the project's name, which its own crates and tools carry. `kit` is the name that the
// template's crates keep in every project.
function tool(prefix, snake, kit) {
  if (snake === 'register') throw new Stop(2, "'register' is used by the list of tools", 'choose another name');
  const name = `${prefix.replaceAll('-', '_')}_${snake}`;
  if (name.length > 128) throw new Stop(2, `the tool's name would have ${name.length} characters`, 'use at most 128');
  const list = `crates/${prefix}-custom/src/lib.rs`;
  if (!existsSync(list)) throw new Stop(4, 'this project was generated without tools', 'generate it again with the feature tools');
  create(`crates/${prefix}-custom/src/${snake}.rs`, `
//! The tool \`${name}\`.

use ${kit}_core::CallContext;
use ${kit}_tools::{ReadTool, Registry, Text, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Adds the tool to the server.
pub fn register(registry: &mut Registry) {
    registry.read(Tool);
}

struct Tool;

/// What the tool takes. The comment of each field tells the client what to put in it.
#[derive(Serialize, Deserialize, JsonSchema)]
struct Input {
    /// The text to give back.
    text: String,
}

// For a tool that changes something, implement \`WriteTool\` and add it with \`registry.write\`.
impl ReadTool for Tool {
    const NAME: &'static str = "${name}";
    const DESCRIPTION: &'static str = "Gives a text back. Replace this with when to use the tool, \\
        and what it returns.";
    // Set this to \`true\` when the tool reaches systems outside this server.
    const OPEN_WORLD: bool = false;
    type Input = Input;
    type Output = Text;

    fn sample() -> Input {
        Input {
            text: "sample".to_owned(),
        }
    }

    async fn run(&self, input: Input, _: CallContext) -> Result<Text, ToolError> {
        if input.text.is_empty() {
            return Err(ToolError::new("the text is empty; give it some words"));
        }
        Ok(Text(input.text))
    }
}

#[cfg(test)]
mod tests {
    use ${kit}_core::Caller;

    use super::*;

    async fn run(text: &str) -> Result<Text, ToolError> {
        let input = Input {
            text: text.to_owned(),
        };
        let context = CallContext::detached(1, Caller::claimed("test"));
        Tool.run(input, context).await
    }

    #[tokio::test]
    async fn the_text_comes_back() {
        assert_eq!(run("hello").await.unwrap(), Text("hello".to_owned()));
    }

    #[tokio::test]
    async fn an_empty_text_is_refused() {
        assert!(run("").await.unwrap_err().to_string().contains("empty"));
    }
}
`);
  insert(list, /_tools::tools! \{\n(?: {4}(?:\/\/.*|\w+,)\n)*/, `    ${snake},\n`, 'the list of tools');
  return `The tool is ${name}. Edit crates/${prefix}-custom/src/${snake}.rs, then run: just check`;
}

function event(prefix, snake, kit) {
  if (snake === 'register') throw new Stop(2, "'register' is used by the list of events", 'choose another name');
  const list = `crates/${prefix}-custom-events/src/lib.rs`;
  if (!existsSync(list)) throw new Stop(4, 'this project was generated without events', 'generate it again with the feature events');
  create(`crates/${prefix}-custom-events/src/${snake}.rs`, `
//! The event \`${snake}\`.

use std::sync::LazyLock;

use ${kit}_core::Caller;
use ${kit}_events::{Access, Event, Feed, Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Publish here what happens: \`FEED.publish(id, time, Payload { .. })\`. It keeps the latest 1,000.
pub static FEED: LazyLock<Feed<Happened>> = LazyLock::new(|| Feed::new(Happened, 1_000));

/// Adds the event to the server. To ask another system for its news, start a thread here.
pub fn register(registry: &mut Registry) {
    registry.add(&FEED);
}

/// The type of event.
pub struct Happened;

/// What a client can choose. The comment of each field tells the client what to put in it.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    /// Only what has this subject. Leave it out for everything.
    pub subject: Option<String>,
}

// Clients see the comments below. Keep the payload small: enough to know what happened, and nothing private.
/// What happened.
#[derive(Serialize, JsonSchema)]
pub struct Payload {
    /// What it is about.
    pub subject: String,
}

impl Event for Happened {
    const NAME: &'static str = "${snake}";
    const DESCRIPTION: &'static str = "Something happened. Replace this with what the event is, and when \\
        it happens.";
    type Arguments = Arguments;
    type Payload = Payload;

    /// Nobody may hear of the event until you say who may. Ask the other system what this caller may see.
    /// Trust the name of the caller only if \`caller.is_verified()\` is true.
    async fn access(&self, _caller: &Caller, _arguments: &Arguments) -> Access {
        Access::Refused
    }

    fn matches(&self, arguments: &Arguments, payload: &Payload) -> bool {
        let wanted = arguments.subject.as_ref();
        wanted.is_none_or(|subject| *subject == payload.subject)
    }
}

#[cfg(test)]
mod tests {
    use ${kit}_events::Timestamp;

    use super::*;

    fn wants(subject: Option<&str>) -> bool {
        let arguments = Arguments {
            subject: subject.map(str::to_owned),
        };
        let subject = "water".to_owned();
        Happened.matches(&arguments, &Payload { subject })
    }

    #[test]
    fn a_client_hears_only_of_its_subject() {
        assert!(wants(None) && wants(Some("water")) && !wants(Some("fire")));
    }

    #[test]
    fn the_feed_takes_what_happened() {
        let subject = "water".to_owned();
        let told = FEED.publish("1", Timestamp::now(), Payload { subject });
        assert_eq!(told, Ok(()));
    }

    #[tokio::test]
    async fn nobody_hears_of_it_until_you_say_who_may() {
        let arguments = Arguments { subject: None };
        let caller = Caller::claimed("test");
        let access = Happened.access(&caller, &arguments).await;
        assert_eq!(access, Access::Refused);
    }
}
`);
  insert(list, /_events::events! \{\n(?: {4}(?:\/\/.*|\w+,)\n)*/, `    ${snake},\n`, 'the list of events');
  return `The event is ${snake}. Edit crates/${prefix}-custom-events/src/${snake}.rs, then run: just check`;
}

function feature(prefix, snake, kit) {
  const kebab = snake.replaceAll('_', '-');
  const lib = prefix.replaceAll('-', '_');
  const pascal = snake.split('_').map((part) => part[0].toUpperCase() + part.slice(1)).join('');
  // With this ending, no name is that of a type that the files use, such as Value.
  const type = `${pascal}Extension`;
  const root = `crates/${prefix}-${kebab}`;
  const program = `crates/${prefix}`;
  if (existsSync(root)) throw new Stop(3, `${root} exists already`, 'choose another name');
  const taken = /const TAKEN: [^=]+= \[([^\]]+)\]/.exec(read(`crates/${kit}-core/src/server.rs`));
  if (!taken) throw new Stop(4, 'cannot find the list of protocol methods', 'put TAKEN back as the template has it');
  if (kebab === 'default' || taken[1].includes(`"${kebab}/"`) || taken[1].includes(`"${kebab}"`)) {
    throw new Stop(2, `'${kebab}' is used by the protocol or by Cargo`, 'choose another name');
  }
  // A crate of the template keeps the template's name, and its feature may be one that this project left out.
  // The server crate lists every feature of the template. The two crates for the developer's own code have their
  // names also where the project left them out.
  const listed = (toml) => /^\[features\]\n(?:[^\n]+\n)*/m.exec(read(toml))?.[0] ?? '';
  const features = listed(`crates/${kit}-server/Cargo.toml`) + listed(`${program}/Cargo.toml`);
  if (['custom', 'custom-events'].includes(kebab) || existsSync(`crates/${kit}-${kebab}`) || features.includes(`\n${kebab} = `)) {
    throw new Stop(3, `'${kebab}' is taken by a crate or a feature of the server`, 'choose another name');
  }
  const namespace = /NAMESPACE: &str = "([^"]+)"/.exec(read(`${program}/src/lib.rs`))?.[1];
  if (!namespace) throw new Stop(4, `cannot find NAMESPACE in ${program}/src/lib.rs`, 'put it back as the template has it');

  create(`${root}/Cargo.toml`, `
[package]
name = "${prefix}-${kebab}"
description = "The ${kebab} extension"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true
readme = "../../README.md"
keywords = ["mcp", "server", "protocol"]
categories = ["network-programming"]
publish = false

[lints]
workspace = true

[dependencies]
${kit}-core.workspace = true
rmcp.workspace = true
serde_json.workspace = true

[dev-dependencies]
tokio = { workspace = true, features = ["macros"] }
`);
  create(`${root}/src/lib.rs`, `
//! The \`${kebab}\` extension, with one sample method.

use ${kit}_core::{Answer, CallContext, ExtensionProvider};
use rmcp::ErrorData;
use rmcp::model::JsonObject;
use serde_json::Value;

/// Answers the methods of the extension.
#[derive(Debug, Clone, Copy, Default)]
pub struct ${type};

impl ExtensionProvider for ${type} {
    fn identifier(&self) -> &'static str {
        "${namespace}/${kebab}"
    }

    fn methods(&self) -> &'static [&'static str] {
        &["${kebab}/echo"]
    }

    fn handle(
        &self,
        _: &'static str,
        params: Option<Value>,
        _: CallContext,
    ) -> Answer<'_, JsonObject> {
        Box::pin(async move {
            let text = params.as_ref().and_then(|params| params.get("text")).cloned();
            let text = text.ok_or_else(|| ErrorData::invalid_params("give a 'text'", None))?;
            Ok(JsonObject::from_iter([("text".to_owned(), text)]))
        })
    }
}
`);
  create(`${root}/tests/${snake}.rs`, `
//! The \`${kebab}\` extension.

#[cfg(test)]
mod ${snake} {
    use ${lib}_${snake}::${type};
    use ${kit}_core::{CallContext, Caller, ExtensionProvider};
    use serde_json::json;

    #[tokio::test]
    async fn the_text_comes_back_and_a_missing_one_is_refused() {
        let method = ${type}.methods()[0];
        let context = || CallContext::detached(1, Caller::claimed("test"));
        let params = Some(json!({"text": "hello"}));
        let answer = ${type}.handle(method, params, context()).await.unwrap();
        assert_eq!(answer["text"], "hello");
        let error = ${type}.handle(method, None, context()).await.unwrap_err();
        assert!(error.message.contains("text"));
    }
}
`);
  // The file that joins the feature to the program is the project's too, so it is in the program's crate.
  create(`${program}/src/${snake}.rs`, `
//! Joins the \`${kebab}\` extension to the program.

use std::sync::Arc;

use ${kit}_server::{App, ArgMatches, Feature, ServerBuilder, StartError};

/// The extension.
pub struct ${type};

impl Feature for ${type} {
    fn add(
        &self,
        _: &App,
        _: &ArgMatches,
        builder: ServerBuilder,
    ) -> Result<ServerBuilder, StartError> {
        Ok(builder.extension(Arc::new(${lib}_${snake}::${type})))
    }
}
`);
  insert('Cargo.toml', /^members = \[\n(?: {4}"[^"]+",\n)*/m, `    "${root}",\n`, 'the list of crates');
  // A project's checks name its own crates. The template's checks take the whole workspace.
  // The name has to end there: `-p ${prefix}-custom` names another crate.
  const checked = new RegExp(`-p ${prefix}(?![-\\w])`, 'g');
  if (checked.test(text('justfile'))) changes.set('justfile', text('justfile').replaceAll(checked, `$& -p ${prefix}-${kebab}`));
  insert('Cargo.toml', /^\[workspace\.dependencies\]\n(?:[^\n]+\n)+/m, `\n[workspace.dependencies.${prefix}-${kebab}]\npath = "${root}"\nversion = "${version()}"\n`, 'the dependencies');
  insert(`${program}/Cargo.toml`, /^\[features\]\n(?:[^\n]+\n)*/m, `${kebab} = ["dep:${prefix}-${kebab}"]\n`, 'the features');
  insert(`${program}/Cargo.toml`, /^\[dependencies\]\n/m, `${prefix}-${kebab} = { workspace = true, optional = true }\n`, 'the dependencies');
  const list = `${program}/src/lib.rs`;
  // The modules of the features come first, each with a line that turns it off with its feature.
  insert(list, /^use \w+::App;\n\n(?:#\[cfg\(feature = "[\w-]+"\)\]\nmod \w+;\n)*/m, `#[cfg(feature = "${kebab}")]\nmod ${snake};\n`, 'the modules');
  changes.set(list, text(list).replace(/^(mod \w+;\n)(?=\/\/\/ )/m, '$1\n'));
  // A list with nothing in it is on one line.
  changes.set(list, text(list).replace(/^(const OWN: [^=]+= &\[)\];$/m, '$1\n];'));
  // At the end, because the first ones may prepare something for the others.
  insert(list, /^const OWN: [^=]+= &\[\n(?: {4}[^\n]+\n)*/m, `    #[cfg(feature = "${kebab}")]\n    |app| app.feature(&${snake}::${type}),\n`, 'the list of what the project adds');
  return `The Cargo feature ${kebab} is off by default. Edit ${root}/src/lib.rs, then run: just check`;
}

const version = () => /^version = "([^"]+)"/m.exec(read('Cargo.toml'))?.[1] ?? '0.1.0';

// Formats the files, or the text if there is one.
function rustfmt(files, input) {
  const format = spawnSync('rustfmt', ['--edition', '2024', ...files], { encoding: 'utf8', input });
  if (format.status !== 0) throw new Stop(4, `rustfmt could not format the code: ${format.stderr ?? format.error}`, 'install rustfmt, then run: just fmt');
  return format.stdout;
}

function main([kind, name, ...rest]) {
  const make = { tool, event, feature }[kind];
  if (!make || !name || rest.length > 0) throw new Stop(2, 'usage: just new tool NAME, just new event NAME, or just new feature NAME', 'give one kind and one name');
  const snake = name.replaceAll('-', '_');
  if (!/^[a-z][a-z0-9]*(?:_[a-z0-9]+)*$/.test(snake) || snake.length > 40) {
    throw new Stop(2, `'${name}' is not a name that can be used`, 'use at most 40 lower-case letters, digits, and single underscores, and start with a letter');
  }
  if (['main', 'std'].includes(snake)) throw new Stop(2, `'${name}' has a meaning for Cargo or Rust`, 'choose another name');
  if (KEYWORDS.has(snake)) throw new Stop(2, `'${name}' is a word of the Rust language`, 'choose another name');
  read('Cargo.toml');
  // The workspace names the program's crate, which has the name that the project got when it was generated. So
  // do the project's other crates. The name that clients see, in that crate, is the developer's to change.
  const own = /^default-members = \["crates\/([^"]+)"\]/m.exec(read('Cargo.toml'))?.[1];
  if (!own) throw new Stop(4, 'cannot find the crate of the program in Cargo.toml', 'put default-members back as the template has it');
  // The crates of the template keep its name in every project. The program names the server among them.
  const kit = /^([\w-]+)-server\.workspace = true$/m.exec(read(`crates/${own}/Cargo.toml`))?.[1];
  if (!kit) throw new Stop(4, `cannot find the server in crates/${own}/Cargo.toml`, 'put the dependency back as the template has it');
  const done = make(own, snake, kit.replaceAll('-', '_'));
  // The formatter also wants the modules in order, so a list gets its new line in the right place.
  for (const [path, content] of changes) {
    if (path.endsWith('.rs') && !created.includes(path)) changes.set(path, rustfmt([], content));
  }
  for (const [path, content] of changes) {
    mkdirSync(dirname(join('.', path)), { recursive: true });
    writeFileSync(path, content);
    console.log(`wrote ${path}`);
  }
  // The order of imports and the length of lines depend on the names.
  rustfmt(created.filter((path) => path.endsWith('.rs')));
  console.log(done);
}

try {
  main(process.argv.slice(2));
} catch (error) {
  if (!(error instanceof Stop)) throw error;
  console.error(`Error: ${error.message}\n  Fix: ${error.fix}`);
  process.exitCode = error.code;
}
