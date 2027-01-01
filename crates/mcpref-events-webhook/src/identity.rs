//! Which subscription a request is about.

use rmcp::model::JsonObject;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The ID of a subscription. It follows from who asks, where the events go, and what they are, so it is the
/// same after a restart. It is no secret and allows nothing.
pub fn identify(owner: &str, url: &str, name: &str, arguments: &JsonObject) -> String {
    let mut text = String::new();
    for part in [owner, url, name] {
        write(&Value::from(part), &mut text);
        text.push('\n');
    }
    write_object(arguments, &mut text);
    format!("sub_{}", hex(&Sha256::digest(text)[..16]))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        for half in [byte >> 4, byte & 15] {
            text.extend(char::from_digit(u32::from(half), 16));
        }
        text
    })
}

/// Writes a value so that equal ones look the same, whatever the order of their names.
fn write(value: &Value, out: &mut String) {
    match value {
        Value::Object(fields) => write_object(fields, out),
        Value::Array(items) => {
            out.push('[');
            for item in items {
                write(item, out);
                out.push(',');
            }
            out.push(']');
        },
        // In JSON, 1 and 1.0 are the same number.
        Value::Number(number) if number.is_f64() => {
            let number = number.as_f64().unwrap_or_default() + 0.0;
            out.push_str(&number.to_string());
        },
        _ => out.push_str(&value.to_string()),
    }
}

fn write_object(fields: &JsonObject, out: &mut String) {
    let mut fields: Vec<(&String, &Value)> = fields.iter().collect();
    fields.sort_by_key(|(name, _)| *name);
    out.push('{');
    for (name, value) in fields {
        write(&Value::from(name.as_str()), out);
        out.push(':');
        write(value, out);
        out.push(',');
    }
    out.push('}');
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::identify;

    fn id(owner: &str, url: &str, name: &str, arguments: Value) -> String {
        let Value::Object(arguments) = arguments else {
            return String::new();
        };
        identify(owner, url, name, &arguments)
    }

    #[test]
    fn equal_arguments_give_the_same_id() {
        let one = id(
            "ana",
            "u",
            "n",
            json!({"a": {"x": 1, "y": [2.0]}, "b": -0.0}),
        );
        let two = id("ana", "u", "n", json!({"b": 0, "a": {"y": [2], "x": 1.0}}));
        assert_eq!(one, two);
        assert_eq!(one.len(), 36);
    }

    #[test]
    fn every_part_counts() {
        let all = [
            id("ana", "u", "n", json!({})),
            id("bo", "u", "n", json!({})),
            id("ana", "v", "n", json!({})),
            id("ana", "u", "m", json!({})),
            id("ana\"\n\"u", "", "n", json!({})),
            id("ana", "u", "n", json!({"a": 1})),
            id("ana", "u", "n", json!({"a": "1"})),
            id("ana", "u", "n", json!({"a": [1, 2]})),
            id("ana", "u", "n", json!({"a": [2, 1]})),
            id("ana", "u", "n", json!({"a": null})),
        ];
        let different: std::collections::BTreeSet<_> = all.iter().collect();
        assert_eq!(different.len(), all.len());
    }
}
