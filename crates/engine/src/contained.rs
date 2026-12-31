//! Work of an agent on other threads and in tasks of its own. A mistake there is one of the agent:
//! it is never taken for an answer.

use std::panic::resume_unwind;

use tokio::task::{JoinError, spawn_blocking};

pub(crate) use blinkcode_api::contained::{break_for_a_test, task, whose_mistake};

/// For work that waits for the disk. A panic there goes on here.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match spawn_blocking(blinkcode_api::contained::like_me(work)).await {
        Ok(done) => done,
        Err(error) => gone(error).await,
    }
}

/// What a task of ours ended with, when it gave nothing.
pub(crate) async fn gone<T>(error: JoinError) -> T {
    match error.try_into_panic() {
        Ok(panic) => resume_unwind(panic),
        // The program ends, and nothing after this counts any more.
        Err(_) => std::future::pending().await,
    }
}
