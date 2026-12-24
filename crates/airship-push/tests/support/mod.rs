#![allow(dead_code, reason = "each test binary uses a different part")]
#![allow(clippy::unwrap_used)]

pub mod clock;
pub mod encrypt;
pub mod server;

use std::time::Duration;

use airship_core::EventStream;

/// Fails the test instead of hanging it.
pub async fn soon<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), future)
        .await
        .expect("the test is stuck")
}

pub async fn next<T>(stream: &mut EventStream<T>) -> T {
    soon(stream.recv()).await.expect("the stream ended")
}
