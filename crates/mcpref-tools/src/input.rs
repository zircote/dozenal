//! Turns the arguments of a call into the tool's own input type.

use std::collections::BTreeSet;

use rmcp::model::JsonObject;
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::ToolError;

/// What a tool's input has to be: a struct that derives `Serialize`, `Deserialize`, and
/// `JsonSchema`. The documentation of each field becomes its description in the schema.
///
/// The server refuses an argument that the tool does not have. For the fields of the input itself this
/// needs nothing. For the types inside it, only the type can tell which names it ignores, so the server
/// starts only if each of them follows these rules:
///
/// 1. Every struct and enum has `#[serde(deny_unknown_fields)]`. So does the input, if it holds itself.
///    The exception is a struct that flattens a map to keep any other name: it must not have it.
/// 2. No enum or variant is `#[serde(untagged)]`.
/// 3. `#[serde(flatten)]` is only for such a map, and for a struct with named fields that flattens
///    nothing itself. A variant of an enum never flattens a map: put the map in a struct of its own.
/// 4. In an enum with a tag, a variant holds another type in a field with a name: `Has { value: Other }`.
/// 5. A type from a library, such as `Duration`, becomes a plain field, such as a number of seconds.
///
/// If a library type refuses unknown names itself, as `Duration` does, you can instead give the field a
/// schema of your own with `#[schemars(with = "...")]`. The server trusts that schema.
///
/// The server cannot see these mistakes, because the schema looks the same without them:
///
/// - A variant without fields in an enum with a tag, such as `All`, ignores other names. Write `All {}`.
/// - An untagged choice between one struct and nothing looks like an `Option`. Use an `Option`.
/// - A flattened struct that flattens another one makes `serde` refuse valid calls.
/// - `#[serde(flatten)]` on an `Option` takes a wrong value, or a wrong name deeper inside, as no value.
/// - A struct or a variant that flattens a map and has `deny_unknown_fields` refuses the names that it
///   should keep.
/// - `#[serde(alias)]` gives a name that clients cannot see.
pub trait Input: DeserializeOwned + Serialize + JsonSchema + Send + 'static {}

impl<T: DeserializeOwned + Serialize + JsonSchema + Send + 'static> Input for T {}

/// Makes the schema refuse arguments that it does not name, unless the type accepts any.
///
/// A type that is a choice between forms cannot be used, because its names are not all in one place,
/// and many clients refuse such a schema.
pub fn close(schema: &mut JsonObject) -> Result<(), String> {
    if ["oneOf", "anyOf", "allOf", "$ref"]
        .iter()
        .any(|choice| schema.contains_key(*choice))
    {
        return Err(
            "it is a choice between forms; put the enum in a field of its own, without `flatten`"
                .to_owned(),
        );
    }
    if let Some(name) = find_unclear(schema) {
        return Err(format!("{name}, or a type that it holds, {RULES}"));
    }
    let mut headers = BTreeSet::new();
    let are_good = schema
        .iter()
        .all(|part| are_sound(part, true, &mut headers));
    if schema.contains_key(HEADER) || !are_good {
        return Err(HEADERS.to_owned());
    }
    schema
        .entry("properties")
        .or_insert_with(|| Value::Object(JsonObject::new()));
    schema
        .entry("additionalProperties")
        .or_insert(Value::Bool(false));
    Ok(())
}

const HEADER: &str = "x-mcp-header";

/// What to say about a header that clients would not send.
const HEADERS: &str = "\
clients leave out a tool with such an `x-mcp-header`. It needs a name that no other header of the tool has, of \
    letters, digits, and hyphens. It belongs on a field of the input itself that is a text, a whole number, or \
    a yes or no, and that is always there";

/// Whether each header in this part of a schema is one that clients accept. `is_field` says that the part belongs
/// to the input itself, or to one of its fields.
fn are_sound(
    (key, value): (&String, &Value),
    is_field: bool,
    headers: &mut BTreeSet<String>,
) -> bool {
    let mut each = |schema: &Value, is_field| {
        let Value::Object(schema) = schema else {
            return true;
        };
        let is_plain = matches!(
            schema.get("type").and_then(Value::as_str),
            Some("string" | "integer" | "boolean")
        );
        let is_good = schema.get(HEADER).is_none_or(|header| {
            let name = header.as_str().filter(|name| is_token(name));
            is_field && is_plain && name.is_some_and(|name| headers.insert(name.to_lowercase()))
        });
        is_good && schema.iter().all(|part| are_sound(part, is_field, headers))
    };
    match (key.as_str(), value) {
        ("properties", Value::Object(fields)) => fields.values().all(|one| each(one, is_field)),
        ("$defs", Value::Object(types)) => types.values().all(|one| each(one, false)),
        // These hold values, and not schemas.
        ("default" | "const" | "enum" | "examples", _) => true,
        (_, Value::Array(all)) => all.iter().all(|one| each(one, false)),
        _ => each(value, false),
    }
}

/// Whether this can be the name of an HTTP header.
fn is_token(text: &str) -> bool {
    let is_part = |one: char| one.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(one);
    !text.is_empty() && text.chars().all(is_part)
}

/// What to say about any type that the server cannot check. It lists the rules and does not guess which
/// one is broken, because a schema does not always show that.
const RULES: &str = "\
does not make clear which names it takes. Inside an input, every struct and enum needs \
    `#[serde(deny_unknown_fields)]`, except a struct that flattens a map to keep any name. No enum or \
    variant is `untagged`. Only that map, or a struct with named fields, is flattened. A \
    variant of an enum with a tag holds another type in a field with a name. A type from a library \
    becomes a plain field, such as a number of seconds. The comment of `Input` in the tools crate says \
    more";

/// Finds a type inside the input whose schema is not one of the few that the server can check.
fn find_unclear(input: &JsonObject) -> Option<String> {
    let mut schemas = parts(input, "a type inside it");
    while let Some((name, schema)) = schemas.pop() {
        let is_input = schema.get("$ref").is_some_and(|target| target == "#");
        if is_input && !input.contains_key("additionalProperties") {
            return Some("the input itself".to_owned());
        }
        if !is_clear(schema) {
            return Some(name);
        }
        schemas.extend(parts(schema, &name));
    }
    None
}

/// `schemars` writes `additionalProperties` for a type that refuses other names, and for one that keeps
/// them, but not where it cannot list the names that a type flattens. It writes `anyOf` for an `Option`
/// and for an enum without a tag.
fn is_clear(schema: &JsonObject) -> bool {
    let is_open = has_type(schema, "object") && !schema.contains_key("additionalProperties");
    let forms = schema.get("anyOf").and_then(Value::as_array);
    let is_option = forms.is_none_or(|forms| {
        let is_null = |form: &Value| form.get("type").is_some_and(|kind| kind == "null");
        matches!(forms.as_slice(), [form, null] if !is_null(form) && is_null(null))
    });
    !is_open && is_option
}

/// The type of an `Option` can be a list, such as `["object", "null"]`.
fn has_type(schema: &JsonObject, wanted: &str) -> bool {
    schema.get("type").is_some_and(|kind| {
        let mut kinds = kind.as_array().into_iter().flatten().chain([kind]);
        kinds.any(|kind| kind == wanted)
    })
}

/// The schemas directly inside this one, each with the name of the type that it belongs to.
fn parts<'a>(schema: &'a JsonObject, name: &str) -> Vec<(String, &'a JsonObject)> {
    let mut found: Vec<(String, &Value)> = Vec::new();
    for (keyword, part) in schema {
        match (keyword.as_str(), part) {
            // These hold data, not schemas.
            ("default" | "examples" | "const" | "enum", _) => {},
            ("$defs", Value::Object(types)) => {
                let types = types.iter();
                found.extend(types.map(|(name, part)| (format!("the type '{name}'"), part)));
            },
            ("properties" | "patternProperties", Value::Object(fields)) => {
                found.extend(fields.values().map(|part| (name.to_owned(), part)));
            },
            (_, Value::Array(parts)) => {
                found.extend(parts.iter().map(|part| (name.to_owned(), part)));
            },
            _ => found.push((name.to_owned(), part)),
        }
    }
    let found = found.into_iter();
    found
        .filter_map(|(name, part)| Some((name, part.as_object()?)))
        .collect()
}

/// Checks the arguments. The names at the top are compared with the schema. `serde` refuses the others,
/// because `close` made sure that every type inside the input either refuses other names or keeps them.
pub fn parse<T: Input>(arguments: JsonObject, schema: &JsonObject) -> Result<T, ToolError> {
    let known = schema.get("properties").and_then(Value::as_object);
    let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
    let is_unknown = |name: &&String| known.is_none_or(|known| !known.contains_key(*name));
    let unknown = arguments.keys().filter(is_unknown).cloned();
    let unknown: Vec<String> = unknown.collect();
    if unknown.is_empty() || !closed {
        return serde_path_to_error::deserialize(Value::Object(arguments)).map_err(|error| {
            let place = error.path().to_string();
            let place = match place.as_str() {
                "." => String::new(),
                place => format!(" at '{place}'"),
            };
            ToolError::new(format!("invalid arguments{place}: {}", error.inner()))
        });
    }
    let takes = names(schema);
    Err(ToolError::new(format!(
        "unknown argument '{}'; this tool takes {}",
        unknown.join("', '"),
        if takes.is_empty() {
            "no arguments".to_owned()
        } else {
            takes
        }
    )))
}

/// The names of a tool's arguments, as in `cursor, size`.
pub fn names(schema: &JsonObject) -> String {
    let known = schema.get("properties").and_then(Value::as_object);
    let names = known
        .into_iter()
        .flat_map(|known| known.keys().map(String::as_str));
    names.collect::<Vec<_>>().join(", ")
}
