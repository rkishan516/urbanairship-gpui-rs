//! The background lanes that deliver queued work.
//!
//! The channel lane sends registration and channel edits. The contact lane sends contact
//! operations strictly in the order they were queued.

use std::{sync::Arc, time::Duration};

use airship_core::{ApiRequest, Error, HttpResponse, Result, clock::parse_iso8601};
use parking_lot::Mutex;

use crate::engine::Engine;

const FIRST_RETRY: Duration = Duration::from_secs(5);
const LAST_RETRY: Duration = Duration::from_secs(600);
/// The longest pause a server can ask for.
const LONGEST_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy)]
pub(crate) enum Lane {
    Channel,
    Contact,
}

/// What a lane did in one pass.
pub(crate) enum Step {
    /// Something was settled. Look again at once.
    Worked,
    /// Nothing to do until the state changes or the time passes.
    Idle(Option<Duration>),
    /// Try the same thing again later.
    Failed,
    /// The server refused something that cannot be dropped. Try again much later.
    Refused,
}

/// The pause each lane was asked for in the last answer it got.
#[derive(Default)]
pub(crate) struct Pauses(Mutex<[Duration; 2]>);

impl Engine {
    /// Sends a request on behalf of a lane, which waits as long as the server asks if it fails.
    pub(crate) async fn send(&self, lane: Lane, request: ApiRequest) -> Result<HttpResponse> {
        self.pauses.0.lock()[lane as usize] = Duration::ZERO;
        let response = self.core.api.send(request).await?;
        let pause = retry_after(&response, self.now_ms()).unwrap_or_default();
        self.pauses.0.lock()[lane as usize] = pause.min(LONGEST_PAUSE);
        response.into_success()
    }
}

/// Reads `Retry-After`, which is a number of seconds or an ISO 8601 date.
fn retry_after(response: &HttpResponse, now_ms: i64) -> Option<Duration> {
    let value = response.header("Retry-After")?.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let wait_ms = parse_iso8601(value)?.saturating_sub(now_ms);
    Some(Duration::from_millis(wait_ms.try_into().unwrap_or(0)))
}

pub(crate) async fn run_lane(engine: Arc<Engine>, lane: Lane) {
    let mut changed = engine.changed.subscribe();
    let mut urgent = engine.urgent.subscribe();
    let mut retry = FIRST_RETRY;
    loop {
        changed.mark_unchanged();
        urgent.mark_unchanged();
        let step = match lane {
            Lane::Channel => engine.channel_step().await,
            Lane::Contact => engine.contact_step().await,
        };
        let delay = match step {
            Step::Worked => {
                retry = FIRST_RETRY;
                continue;
            }
            Step::Idle(wake_in) => {
                retry = FIRST_RETRY;
                tokio::select! {
                    _ = changed.changed() => {}
                    () = sleep_or_forever(&engine, wake_in) => {}
                }
                continue;
            }
            Step::Failed => {
                let delay = retry;
                retry = (retry * 2).min(LAST_RETRY);
                delay
            }
            Step::Refused => LAST_RETRY,
        };
        let asked = engine.pauses.0.lock()[lane as usize];
        tokio::select! {
            _ = urgent.changed() => {}
            () = engine.core.clock.sleep(delay.max(asked)) => {}
        }
    }
}

async fn sleep_or_forever(engine: &Engine, duration: Option<Duration>) {
    match duration {
        Some(duration) => engine.core.clock.sleep(duration).await,
        None => std::future::pending().await,
    }
}

/// Whether the server turned the request down for good. Anything else is worth repeating,
/// including an unreadable answer, which is what a captive portal produces.
pub(crate) fn is_refusal(error: &Error) -> bool {
    const REQUEST_TIMEOUT: u16 = 408;
    error.is_client_error() && !error.is_retryable() && error.status() != Some(REQUEST_TIMEOUT)
}
