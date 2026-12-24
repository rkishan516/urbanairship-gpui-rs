use std::{ops::RangeInclusive, sync::Arc, time::Duration};

use airship_core::{Clock, testing::TEST_EPOCH_MS};
use async_trait::async_trait;
use tokio::sync::watch;

#[derive(Clone)]
struct Times {
    now_ms: i64,
    /// One entry for each sleeper: the length it asked for and its deadline.
    sleepers: Vec<(Duration, i64)>,
}

/// A clock that moves only once the code under test sleeps, so no test races its timers.
#[derive(Clone)]
pub struct StepClock(Arc<watch::Sender<Times>>);

impl StepClock {
    pub fn new() -> Self {
        Self(Arc::new(watch::Sender::new(Times {
            now_ms: TEST_EPOCH_MS,
            sleepers: Vec::new(),
        })))
    }

    /// Waits until someone sleeps for a time in `lengths`, then moves to the end of that sleep.
    pub async fn finish_sleep(&self, lengths: RangeInclusive<Duration>) -> Duration {
        let mut times = self.0.subscribe();
        let sleeper = |times: &Times| {
            let sleepers = times.sleepers.iter();
            sleepers
                .copied()
                .find(|(length, _)| lengths.contains(length))
        };
        let (length, deadline) = sleeper(
            &super::soon(times.wait_for(|times| sleeper(times).is_some()))
                .await
                .unwrap(),
        )
        .unwrap();
        self.0
            .send_modify(|times| times.now_ms = times.now_ms.max(deadline));
        length
    }
}

struct Asleep(StepClock, (Duration, i64));

impl Drop for Asleep {
    fn drop(&mut self) {
        self.0.0.send_modify(|times| {
            let position = times.sleepers.iter().position(|sleeper| *sleeper == self.1);
            times.sleepers.swap_remove(position.unwrap());
        });
    }
}

#[async_trait]
impl Clock for StepClock {
    fn now_ms(&self) -> i64 {
        self.0.borrow().now_ms
    }

    async fn sleep(&self, duration: Duration) {
        let deadline = self.now_ms() + duration.as_millis() as i64;
        let mut times = self.0.subscribe();
        let sleeper = (duration, deadline);
        self.0.send_modify(|times| times.sleepers.push(sleeper));
        let _asleep = Asleep(self.clone(), sleeper);
        times
            .wait_for(|times| times.now_ms >= deadline)
            .await
            .unwrap();
    }
}
