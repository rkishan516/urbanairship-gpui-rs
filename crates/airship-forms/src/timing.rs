//! When a modal or a prompt shows itself. Everything here works on times that the caller
//! passes in, so nothing in it waits or draws.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The delays around something that shows itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    pub appear_after: Duration,
    /// How long it stays on screen while the user ignores it. `None` keeps it.
    pub disappear_after: Option<Duration>,
    /// How long to leave the user alone once it has shown itself, also across restarts.
    pub ask_again_after: Duration,
}

/// What is remembered about the user between runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct History {
    pub asked_at_ms: Option<i64>,
    pub registered: bool,
}

impl History {
    pub fn may_ask(&self, timing: &Timing, now_ms: i64) -> bool {
        let too_soon = self.asked_at_ms.is_some_and(|asked_at| {
            // A clock that was set back must not silence the question for years.
            let elapsed = now_ms.saturating_sub(asked_at);
            (0..=millis(timing.ask_again_after)).contains(&elapsed)
        });
        !self.registered && !too_soon
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Appear,
    Disappear,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Idle,
    Waiting { appear_at_ms: i64 },
    Shown { disappear_at_ms: Option<i64> },
}

/// One showing, from the wait before it to its end.
#[derive(Debug)]
pub(crate) struct Schedule {
    timing: Timing,
    state: State,
}

impl Schedule {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            state: State::Idle,
        }
    }

    pub fn start(&mut self, now_ms: i64) {
        self.state = State::Waiting {
            appear_at_ms: now_ms.saturating_add(millis(self.timing.appear_after)),
        };
    }

    /// Leaves whatever is on screen there until somebody closes it.
    pub fn user_reacted(&mut self) {
        if let State::Shown { disappear_at_ms } = &mut self.state {
            *disappear_at_ms = None;
        }
    }

    pub fn stop(&mut self) {
        self.state = State::Idle;
    }

    pub fn is_waiting(&self) -> bool {
        matches!(self.state, State::Waiting { .. })
    }

    /// When to call [`Schedule::advance`] next. `None` if time changes nothing any more.
    pub fn next_at_ms(&self) -> Option<i64> {
        match self.state {
            State::Idle => None,
            State::Waiting { appear_at_ms } => Some(appear_at_ms),
            State::Shown { disappear_at_ms } => disappear_at_ms,
        }
    }

    pub fn advance(&mut self, now_ms: i64) -> Option<Step> {
        if self.next_at_ms().is_none_or(|next| now_ms < next) {
            return None;
        }
        match self.state {
            State::Waiting { .. } => {
                let stay = self.timing.disappear_after.map(millis);
                self.state = State::Shown {
                    disappear_at_ms: stay.map(|stay| now_ms.saturating_add(stay)),
                };
                Some(Step::Appear)
            }
            _ => {
                self.state = State::Idle;
                Some(Step::Disappear)
            }
        }
    }
}

fn millis(duration: Duration) -> i64 {
    duration.as_millis().try_into().unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    const NOW: i64 = 1_767_225_600_000;

    fn asked(ago_ms: i64) -> History {
        History {
            asked_at_ms: Some(NOW - ago_ms),
            registered: false,
        }
    }

    fn again_after(ask_again_after: Duration) -> Timing {
        Timing {
            ask_again_after,
            ..Timing::default()
        }
    }

    #[test]
    fn asks_a_new_user() {
        assert!(History::default().may_ask(&again_after(Duration::MAX), NOW));
    }

    #[test]
    fn asks_again_only_once_the_delay_has_passed() {
        let day = millis(DAY);
        assert!(!asked(0).may_ask(&again_after(DAY), NOW));
        assert!(!asked(day).may_ask(&again_after(DAY), NOW));
        assert!(asked(day + 1).may_ask(&again_after(DAY), NOW));
        assert!(asked(1).may_ask(&again_after(Duration::ZERO), NOW));
    }

    #[test]
    fn asks_when_the_last_time_lies_in_the_future() {
        assert!(asked(-1).may_ask(&again_after(DAY), NOW));
    }

    #[test]
    fn never_asks_a_registered_user() {
        let history = History {
            registered: true,
            ..asked(millis(DAY) * 400)
        };
        assert!(!history.may_ask(&again_after(DAY), NOW));
    }

    #[test]
    fn appears_then_disappears_on_time() {
        let mut schedule = Schedule::new(Timing {
            appear_after: Duration::from_secs(20),
            disappear_after: Some(Duration::from_secs(15)),
            ..Timing::default()
        });
        assert_eq!(schedule.next_at_ms(), None);
        schedule.start(NOW);
        assert_eq!(schedule.next_at_ms(), Some(NOW + 20_000));
        assert_eq!(schedule.advance(NOW + 19_999), None);
        assert_eq!(schedule.advance(NOW + 20_000), Some(Step::Appear));
        assert_eq!(schedule.next_at_ms(), Some(NOW + 35_000));
        assert_eq!(schedule.advance(NOW + 34_999), None);
        assert_eq!(schedule.advance(NOW + 35_000), Some(Step::Disappear));
        assert_eq!(schedule.next_at_ms(), None);
    }

    #[test]
    fn stays_its_full_time_when_it_appears_late() {
        let mut schedule = Schedule::new(Timing {
            disappear_after: Some(Duration::from_secs(15)),
            ..Timing::default()
        });
        schedule.start(NOW);
        let woke_up = NOW + millis(DAY);
        assert_eq!(schedule.advance(woke_up), Some(Step::Appear));
        assert_eq!(schedule.advance(woke_up), None);
        assert_eq!(schedule.next_at_ms(), Some(woke_up + 15_000));
    }

    #[test]
    fn stays_once_the_user_reacts() {
        let mut schedule = Schedule::new(Timing {
            disappear_after: Some(Duration::from_secs(15)),
            ..Timing::default()
        });
        schedule.start(NOW);
        schedule.user_reacted();
        assert_eq!(schedule.advance(NOW), Some(Step::Appear));
        schedule.user_reacted();
        assert_eq!(schedule.next_at_ms(), None);
        assert_eq!(schedule.advance(NOW + 60_000), None);
    }

    #[test]
    fn does_nothing_once_stopped() {
        let mut schedule = Schedule::new(Timing::default());
        schedule.start(NOW);
        schedule.stop();
        assert_eq!(schedule.advance(NOW + 1), None);
    }

    #[test]
    fn survives_absurd_delays() {
        let mut schedule = Schedule::new(Timing {
            appear_after: Duration::MAX,
            ..Timing::default()
        });
        schedule.start(NOW);
        assert_eq!(schedule.next_at_ms(), Some(i64::MAX));
    }
}
