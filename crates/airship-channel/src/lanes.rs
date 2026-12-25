//! The background lanes that deliver queued work.
//!
//! The channel lane sends registration and channel edits. The contact lane sends contact
//! operations strictly in the order they were queued.

use std::{sync::Arc, time::Duration};

use airship_core::{ApiRequest, Error, HttpResponse, Result};
use parking_lot::Mutex;
use tokio::sync::{oneshot, watch};

use crate::engine::{Engine, Reply};

const FIRST_RETRY: Duration = Duration::from_secs(5);
const LAST_RETRY: Duration = Duration::from_secs(600);
/// How long edits wait for others to join them, counted from the last one.
const GATHER: Duration = Duration::from_millis(500);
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
    Failed(Error),
    /// The server refused something that cannot be dropped. Try again much later.
    Refused(Error),
}

/// The server asked a lane to leave it alone, together with the failure it answered.
#[derive(Clone)]
struct Pause {
    length: Duration,
    error: Error,
}

/// The pause each lane was asked for in the last answer it got. Present until the lane goes on.
#[derive(Default)]
pub(crate) struct Pauses(Mutex<[Option<Pause>; 2]>);

/// Callers waiting for each lane to run out of work.
#[derive(Default)]
pub(crate) struct Flushes(Mutex<[Vec<Reply>; 2]>);

impl Engine {
    /// Has each lane try now, and waits until it has nothing left to send or is held up. Fails
    /// with the first failure, after both lanes had their turn.
    pub(crate) async fn flush(&self) -> Result<()> {
        let mut outcome = Ok(());
        // The contact lane may need the channel that the first lane creates.
        for lane in [Lane::Channel, Lane::Contact] {
            let (reply, answer) = oneshot::channel();
            self.flushes.0.lock()[lane as usize].push(reply);
            self.notify_insistent(lane);
            outcome = outcome.and(answer.await.unwrap_or(Err(Error::Shutdown)));
        }
        outcome
    }

    /// Sends a request on behalf of a lane, which waits as long as the server asks if it fails.
    pub(crate) async fn send(&self, lane: Lane, request: ApiRequest) -> Result<HttpResponse> {
        self.end_pause(lane);
        let response = self.core.api.send(request).await?;
        let asked = response.retry_after(self.now_ms());
        let outcome = response.into_success();
        if let (Err(error), Some(asked)) = (&outcome, asked)
            && !is_refusal(error)
            && !asked.is_zero()
        {
            self.pauses.0.lock()[lane as usize] = Some(Pause {
                length: asked.min(LONGEST_PAUSE),
                error: error.clone(),
            });
        }
        outcome
    }

    /// Why the server asked `lane` to leave it alone, while it does. What the app asks for
    /// meanwhile is queued, and waiting for its answer could take a day.
    pub(crate) fn held(&self, lane: Lane) -> Option<Error> {
        let pauses = self.pauses.0.lock();
        pauses[lane as usize]
            .as_ref()
            .map(|pause| pause.error.clone())
    }

    fn end_pause(&self, lane: Lane) {
        self.pauses.0.lock()[lane as usize] = None;
    }

    /// Waits before a lane repeats what failed. A pause that the server asked for only ends early
    /// for a flush or a privacy change. The rest of `delay` ends as soon as anything is urgent.
    async fn rest(&self, lane: Lane, delay: Duration, signals: &mut Signals) {
        let pause = self.pauses.0.lock()[lane as usize].clone();
        let mut asked = Duration::ZERO;
        if let Some(Pause { length, error }) = pause {
            asked = length;
            if matches!(lane, Lane::Channel) {
                self.state().answer_registration_waiters(&error);
            }
            tokio::select! {
                _ = signals.insistent.changed() => {
                    self.end_pause(lane);
                    return;
                }
                () = self.core.clock.sleep(length) => self.end_pause(lane),
            }
        }
        tokio::select! {
            _ = signals.insistent.changed() => {}
            _ = signals.urgent.changed() => {}
            () = self.core.clock.sleep(delay.saturating_sub(asked)) => {}
        }
    }
}

/// What ends the wait of a lane early.
struct Signals {
    changed: watch::Receiver<u64>,
    urgent: watch::Receiver<u64>,
    insistent: watch::Receiver<u64>,
}

pub(crate) async fn run_lane(engine: Arc<Engine>, lane: Lane) {
    let mut signals = Signals {
        changed: engine.changed.subscribe(),
        urgent: engine.urgent.subscribe(),
        insistent: engine.insistent[lane as usize].subscribe(),
    };
    let mut retry = FIRST_RETRY;
    let mut flushes = Vec::new();
    loop {
        signals.changed.mark_unchanged();
        signals.urgent.mark_unchanged();
        signals.insistent.mark_unchanged();
        flushes.append(&mut engine.flushes.0.lock()[lane as usize]);
        // What failed before has waited long enough.
        let hurry = !flushes.is_empty() || retry > FIRST_RETRY;
        let step = match lane {
            Lane::Channel => engine.channel_step(hurry).await,
            Lane::Contact => engine.contact_step(hurry).await,
        };
        let delay = match step {
            Step::Worked => {
                retry = FIRST_RETRY;
                continue;
            }
            Step::Idle(wake_in) => {
                retry = FIRST_RETRY;
                answer(&mut flushes, &Ok(()));
                tokio::select! {
                    _ = signals.changed.changed() => {}
                    () = sleep_or_forever(&engine, wake_in) => {}
                }
                continue;
            }
            Step::Failed(error) => {
                answer(&mut flushes, &Err(error));
                let delay = retry;
                retry = (retry * 2).min(LAST_RETRY);
                delay
            }
            Step::Refused(error) => {
                answer(&mut flushes, &Err(error));
                LAST_RETRY
            }
        };
        engine.rest(lane, delay, &mut signals).await;
    }
}

/// How much longer the edits at the head of a queue wait for others to join them, if they do.
///
/// `last_edit_ms` is the time of the last edit in this process, whether of the channel or of the
/// contact, because the Web SDK has one wait for both.
pub(crate) fn gathering(queued: usize, last_edit_ms: Option<i64>, now_ms: i64) -> Option<Duration> {
    if queued > 1 {
        return None;
    }
    // An edit from the future was made before the clock was set back.
    let passed = u64::try_from(now_ms - last_edit_ms?).ok()?;
    let rest = GATHER.saturating_sub(Duration::from_millis(passed));
    (!rest.is_zero()).then_some(rest)
}

fn answer(flushes: &mut Vec<Reply>, outcome: &Result<()>) {
    for reply in flushes.drain(..) {
        let _ = reply.send(outcome.clone());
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
    error.is_client_error() && !error.is_retryable()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_wait_for_half_a_second_after_the_last_one() {
        let rest = |queued, last_edit_ms| {
            gathering(queued, last_edit_ms, 10_000).map(|rest| rest.as_millis())
        };
        assert_eq!(rest(1, Some(10_000)), Some(500));
        assert_eq!(rest(1, Some(9_501)), Some(1));
        assert_eq!(rest(1, Some(9_500)), None);
        assert_eq!(rest(2, Some(10_000)), None, "something else is queued");
        assert_eq!(rest(1, None), None, "stored by an earlier process");
        assert_eq!(rest(1, Some(10_001)), None, "the clock was set back");
    }
}
