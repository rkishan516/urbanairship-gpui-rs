use std::time::Duration;

use airship_core::{Clock, Error, Result};

/// The longest anyone waits for a refresh, or a refresh for the channel or contact.
pub(crate) const MAX_WAIT: Duration = Duration::from_secs(15);

/// Bounds calls that can otherwise wait for as long as the device is offline.
pub(crate) async fn within_limit<T>(
    clock: &dyn Clock,
    call: impl Future<Output = Result<T>>,
) -> Result<T> {
    within(clock, MAX_WAIT, call).await
}

pub(crate) async fn within<T>(
    clock: &dyn Clock,
    limit: Duration,
    call: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        result = call => result,
        () = clock.sleep(limit) => Err(Error::Timeout),
    }
}

/// What is left of a wait. Over at once if the clock was set back to before it started.
pub(crate) fn time_left(since_ms: i64, wait: Duration, now_ms: i64) -> Duration {
    match u64::try_from(now_ms.saturating_sub(since_ms)) {
        Ok(elapsed_ms) => wait.saturating_sub(Duration::from_millis(elapsed_ms)),
        Err(_) => Duration::ZERO,
    }
}
