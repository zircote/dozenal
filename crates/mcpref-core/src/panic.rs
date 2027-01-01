//! Keeps a panic in the code of a feature from taking the answer with it.

use std::future::poll_fn;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;

/// Does the work, and gives `None` if it panics. The log says where that was.
pub async fn caught<T>(work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    poll_fn(|context| {
        // Nobody uses the work again after a panic.
        let step = AssertUnwindSafe(|| work.as_mut().poll(context));
        catch_unwind(step).map_or(Poll::Ready(None), |step| step.map(Some))
    })
    .await
}
