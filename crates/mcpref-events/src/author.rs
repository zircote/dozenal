//! Runs the code of an event, which its author wrote. It can panic or hang, and the client still needs an answer.

use std::time::Duration;

use rmcp::ErrorData;

use crate::Access;
use crate::feed::Reader;

/// How long the check of the access may take.
const LONGEST_CHECK: Duration = Duration::from_secs(5);

/// The code panicked. The log says where.
fn failed() -> ErrorData {
    ErrorData::internal_error("the event failed; this is a fault in the server", None)
}

/// Does the work, and gives an error if it panics.
pub async fn caught<T>(work: impl Future<Output = T>) -> Result<T, ErrorData> {
    mcpref_core::caught(work).await.ok_or_else(failed)
}

/// Asks whether the caller may hear of the event. An error means that nobody knows, so nothing may be sent.
pub async fn access(reader: &dyn Reader) -> Result<Access, ErrorData> {
    let access = tokio::time::timeout(LONGEST_CHECK, reader.access()).await;
    access.map_err(|_| {
        let message = "the server could not find out in time who may hear of this; try again later";
        ErrorData::internal_error(message, None)
    })
}

/// Does the work of one request. The client gets an answer, also if the work panics.
pub async fn answered<T>(work: impl Future<Output = Result<T, ErrorData>>) -> Result<T, ErrorData> {
    caught(work).await?
}
