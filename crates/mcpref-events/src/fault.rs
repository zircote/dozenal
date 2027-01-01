//! The errors that the extension defines.

use rmcp::ErrorData;
use rmcp::model::ErrorCode;
use serde_json::{Value, json};

fn error(code: i32, message: &'static str, data: Value) -> ErrorData {
    ErrorData::new(ErrorCode(code), message, Some(data))
}

/// There is no such `event` or `subscription`.
pub fn not_found(kind: &'static str) -> ErrorData {
    error(-32023, "not found", json!({"kind": kind}))
}

/// The caller may not hear of the event.
pub fn forbidden(reason: &'static str) -> ErrorData {
    error(-32024, "forbidden", json!({"reason": reason}))
}

/// The server has as many of these as it takes.
pub fn exhausted(limit: &'static str, max: usize) -> ErrorData {
    let message = "the limit is reached; try again later";
    error(-32025, message, json!({"limit": limit, "max": max}))
}

/// The event cannot be delivered in this way.
pub fn no_such_delivery(mode: &str) -> ErrorData {
    let data = json!({"feature": "deliveryMode", "value": mode});
    error(-32026, "this delivery mode is not supported", data)
}

/// The client's own endpoint did not answer as it should. `reason` is one of the words of the specification,
/// and never what the endpoint said.
pub fn callback(reason: &'static str) -> ErrorData {
    let message = "the callback endpoint could not be used";
    error(-32027, message, json!({"reason": reason}))
}
