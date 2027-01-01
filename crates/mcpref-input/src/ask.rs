//! What an author calls.

use http::Uri;
use mcpref_core::{AskError, CallContext};
use rmcp::model::{ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationSchema};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use schemars::transform::AddNullable;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

/// What the user did with a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply<T> {
    /// The user agreed, and this is what they filled in.
    Accepted(T),
    /// The user said no.
    Declined,
    /// The user closed the question without a choice.
    Cancelled,
}

/// Shows the user a form with the fields of `T`, and gives what they filled in.
///
/// `T` is a struct whose fields are texts, numbers, booleans, or enums without data. The comment of a
/// field is its description, and the comment of a choice is what the user sees for it. An answer that does
/// not fit `T` is asked for again.
///
/// `key` names the question within the call. An answer counts only for the question that the user saw: if
/// the message or the fields are different when the tool runs again, the user is asked again. The client reads the form's content, so never ask for a
/// password or another secret here: use [`page`].
///
/// # Errors
///
/// [`AskError::Waiting`] until the user has answered. Pass it on with `?`.
pub fn form<T: JsonSchema + DeserializeOwned>(
    context: &CallContext,
    key: &str,
    message: impl Into<String>,
) -> Result<Reply<T>, AskError> {
    let schema = ElicitationSchema::from_json_schema(fields::<T>());
    let question = ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: message.into(),
        requested_schema: schema.map_err(|error| unusable(key, &error))?,
    };
    let fits = |answer: &ElicitResult| {
        answer.action != ElicitationAction::Accept || read::<T>(answer).is_ok()
    };
    let answer = context.input.ask(key, question, &fits)?;
    match answer.action {
        ElicitationAction::Accept => read(&answer)
            .map(Reply::Accepted)
            .map_err(|error| unusable(key, &error)),
        ElicitationAction::Decline => Ok(Reply::Declined),
        _ => Ok(Reply::Cancelled),
    }
}

/// Asks the user to open a page, for example to sign in to another system or to pay.
///
/// [`Reply::Accepted`] says that the user agreed to open it, not that they finished there: check that
/// yourself. The address has to start with `https://` and be encoded, and must not hold a secret or let anyone in who
/// has only the address.
///
/// # Errors
///
/// [`AskError::Waiting`] until the user has answered. Pass it on with `?`.
pub fn page(
    context: &CallContext,
    key: &str,
    message: impl Into<String>,
    url: impl Into<String>,
) -> Result<Reply<()>, AskError> {
    let url = url.into();
    if let Some(reason) = fault(&url) {
        let key = key.to_owned();
        return Err(AskError::Page { key, reason });
    }
    let question = ElicitRequestParams::UrlElicitationParams {
        meta: None,
        message: message.into(),
        url,
        // This revision of the protocol has no such field, but `rmcp` always sends it, so it is empty.
        elicitation_id: String::new(),
    };
    Ok(match context.input.ask(key, question, &|_| true)?.action {
        ElicitationAction::Accept => Reply::Accepted(()),
        ElicitationAction::Decline => Reply::Declined,
        _ => Reply::Cancelled,
    })
}

/// What is wrong with the address of a page.
fn fault(url: &str) -> Option<&'static str> {
    if !url.starts_with("https://") {
        return Some("its address has to start with https://");
    }
    let address: Result<Uri, _> = url.parse();
    let Ok(address) = address else {
        return Some("its address is not valid; encode spaces and special characters");
    };
    let has_host = address.host().is_some_and(|host| !host.is_empty());
    (!has_host).then_some("its address names no host")
}

fn unusable(key: &str, reason: &(impl ToString + ?Sized)) -> AskError {
    AskError::Form {
        key: key.to_owned(),
        reason: reason.to_string(),
    }
}

fn read<T: DeserializeOwned>(answer: &ElicitResult) -> Result<T, serde_json::Error> {
    let content = answer.content.clone();
    serde_json::from_value(content.unwrap_or_else(|| Value::Object(Map::new())))
}

/// The schema of the form. A form has no `$ref`, and leaves a field out where Rust has an `Option`.
fn fields<T: JsonSchema>() -> Map<String, Value> {
    let mut settings = SchemaSettings::draft07();
    settings.inline_subschemas = true;
    settings.transforms = vec![Box::new(AddNullable::default())];
    let mut schema = settings.into_generator().into_root_schema_for::<T>();
    let properties = schema.get_mut("properties").and_then(Value::as_object_mut);
    for field in properties.into_iter().flat_map(Map::values_mut) {
        let choices = choices(field).filter(|choices| !choices.is_empty());
        if let Some(field) = field.as_object_mut() {
            field.remove("nullable");
            if let Some(choices) = choices {
                offer(field, &choices);
            }
        }
    }
    schema.as_object().cloned().unwrap_or_default()
}

/// A value to choose, and its comment if it has one.
type Choice = (String, Option<String>);

/// What an enum without data lets the user choose. `schemars` writes one in several ways: comments and
/// an `Option` each change it. Anything else gives `None`.
fn choices(schema: &Value) -> Option<Vec<Choice>> {
    let several = schema.get("oneOf").or_else(|| schema.get("anyOf"));
    if let Some(parts) = several.and_then(Value::as_array) {
        let parts: Option<Vec<_>> = parts.iter().map(choices).collect();
        return parts.map(|parts| parts.concat());
    }
    let comment = schema.get("title").or_else(|| schema.get("description"));
    let comment = comment.and_then(Value::as_str);
    let one = |value: &Value, comment: Option<&str>| match value {
        // The `None` of an `Option`: the user leaves the field out.
        Value::Null => Some(None),
        Value::String(text) => Some(Some((text.clone(), comment.map(str::to_owned)))),
        _ => None,
    };
    if let Some(value) = schema.get("const") {
        return one(value, comment).map(|choice| choice.into_iter().collect());
    }
    let values = schema.get("enum")?.as_array()?;
    let values: Option<Vec<_>> = values.iter().map(|value| one(value, None)).collect();
    values.map(|values| values.into_iter().flatten().collect())
}

/// Writes the choices in one of the two forms that the protocol has.
fn offer(field: &mut Map<String, Value>, choices: &[Choice]) {
    for old in ["oneOf", "anyOf", "enum", "const"] {
        field.remove(old);
    }
    field.insert("type".to_owned(), json!("string"));
    if choices.iter().all(|(_, comment)| comment.is_none()) {
        let values: Vec<_> = choices.iter().map(|(value, _)| value).collect();
        field.insert("enum".to_owned(), json!(values));
        return;
    }
    let titled = choices.iter().map(|(value, comment)| {
        let title = comment.as_ref().unwrap_or(value);
        json!({"const": value, "title": title})
    });
    field.insert("oneOf".to_owned(), titled.collect());
}
