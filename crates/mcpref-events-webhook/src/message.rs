//! What the server sends.

use rmcp::ErrorData;
use rmcp::model::JsonObject;
use serde_json::{Value, json};

use crate::secret::Names;

/// One message. It keeps its ID when it is sent again.
pub struct Message {
    pub id: String,
    pub body: Vec<u8>,
}

impl Message {
    fn new(id: String, body: &Value) -> Self {
        let body = body.to_string().into_bytes();
        Self { id, body }
    }

    /// Something that happened. The ID does not come from that of the event, which may not fit in a header.
    pub fn event(names: &Names, mut event: JsonObject, cursor: String) -> Self {
        event.insert("cursor".to_owned(), cursor.into());
        Self::new(format!("msg_{}", names.next()), &Value::Object(event))
    }

    /// The client missed something.
    pub fn gap(names: &Names, cursor: &str) -> Self {
        let id = format!("msg_gap_{}", names.next());
        Self::new(id, &json!({"type": "gap", "cursor": cursor}))
    }

    /// The subscription is over.
    pub fn terminated(names: &Names, error: &ErrorData) -> Self {
        let id = format!("msg_terminated_{}", names.next());
        Self::new(id, &json!({"type": "terminated", "error": error}))
    }

    /// Asks the address whether it wants the events.
    pub fn verification(names: &Names, challenge: &str) -> Self {
        let id = format!("msg_verification_{}", names.next());
        Self::new(id, &json!({"type": "verification", "challenge": challenge}))
    }
}
