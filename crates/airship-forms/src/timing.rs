//! When a modal or a prompt shows itself. Everything here works on times that the caller
//! passes in, so nothing in it waits or draws.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The delays around something that shows itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    pub appear_after: Duration,
    /// How long it stays on screen while the user ignores it. `None` keeps it, and so does
    /// zero, as on the web.
    ///
    /// A modal counts this from the moment it opens. A prompt counts it from the call that
    /// asked for it, as it counts `appear_after`, so a prompt whose time is shorter than
    /// `appear_after` stays, and one whose time is the same is gone as it comes.
    pub disappear_after: Option<Duration>,
    /// How long to leave the user alone after asking, also across restarts. More than this
    /// must have passed. A prompt counts it in whole seconds.
    pub ask_again_after: Duration,
}

/// What is remembered about the user between runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct History {
    pub asked_at_ms: Option<i64>,
    pub registered: bool,
}

/// The step in which the time since the last question is counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grain {
    Millisecond,
    Second,
}

impl Grain {
    fn millis(self) -> i64 {
        match self {
            Self::Millisecond => 1,
            Self::Second => 1000,
        }
    }
}

impl History {
    /// Whether more than `wait` has passed since the user was asked. A last time that lies
    /// ahead of the clock keeps the question away until then, as it does in the Web SDK.
    pub fn may_ask(&self, wait: Duration, now_ms: i64, grain: Grain) -> bool {
        let step = grain.millis();
        self.asked_at_ms.is_none_or(|asked_at| {
            let steps = now_ms
                .div_euclid(step)
                .saturating_sub(asked_at.div_euclid(step));
            steps.saturating_mul(step) > millis(wait)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Appear,
    Disappear,
}

/// Where the time on screen counts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stay {
    SinceShown,
    /// It never leaves if its time is over before it comes.
    SinceStart,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Idle,
    Waiting { started_at_ms: i64 },
    Shown { disappear_at_ms: Option<i64> },
}

/// One showing, from the wait before it to its end.
#[derive(Debug)]
pub(crate) struct Schedule {
    timing: Timing,
    stay: Stay,
    state: State,
}

impl Schedule {
    pub fn new(timing: Timing, stay: Stay) -> Self {
        Self {
            timing,
            stay,
            state: State::Idle,
        }
    }

    pub fn start(&mut self, now_ms: i64) {
        self.state = State::Waiting {
            started_at_ms: now_ms,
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
            State::Waiting { started_at_ms } => {
                Some(started_at_ms.saturating_add(millis(self.timing.appear_after)))
            }
            State::Shown { disappear_at_ms } => disappear_at_ms,
        }
    }

    pub fn advance(&mut self, now_ms: i64) -> Option<Step> {
        if self.next_at_ms().is_none_or(|next| now_ms < next) {
            return None;
        }
        match self.state {
            State::Waiting { started_at_ms } => {
                let wait = millis(self.timing.appear_after);
                let stay = self.timing.disappear_after.map(millis);
                let disappear_at_ms = stay.filter(|stay| *stay > 0).and_then(|stay| {
                    let (from, comes_in_time) = match self.stay {
                        Stay::SinceShown => (now_ms, true),
                        Stay::SinceStart => (started_at_ms, stay >= wait),
                    };
                    comes_in_time.then(|| from.saturating_add(stay))
                });
                self.state = State::Shown { disappear_at_ms };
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

    fn after(seconds: u64, stay: Option<u64>, from: Stay) -> Schedule {
        let timing = Timing {
            appear_after: Duration::from_secs(seconds),
            disappear_after: stay.map(Duration::from_secs),
            ..Timing::default()
        };
        Schedule::new(timing, from)
    }

    #[test]
    fn asks_a_new_user() {
        assert!(History::default().may_ask(Duration::MAX, NOW, Grain::Millisecond));
        assert!(History::default().may_ask(Duration::MAX, NOW, Grain::Second));
    }

    #[test]
    fn asks_again_only_once_more_than_the_delay_has_passed() {
        let day = millis(DAY);
        let grain = Grain::Millisecond;
        assert!(!asked(0).may_ask(DAY, NOW, grain));
        assert!(!asked(day).may_ask(DAY, NOW, grain));
        assert!(asked(day + 1).may_ask(DAY, NOW, grain));
        assert!(!asked(0).may_ask(Duration::ZERO, NOW, grain));
        assert!(asked(1).may_ask(Duration::ZERO, NOW, grain));
    }

    #[test]
    fn counts_whole_seconds_for_a_prompt() {
        let (grain, day) = (Grain::Second, millis(DAY));
        // NOW is the start of a second.
        let late_in_its_second = asked(-999);
        assert!(!late_in_its_second.may_ask(Duration::ZERO, NOW, grain));
        assert!(late_in_its_second.may_ask(Duration::ZERO, NOW + 1000, grain));
        assert!(!late_in_its_second.may_ask(DAY, NOW + day + 999, grain));
        assert!(
            late_in_its_second.may_ask(DAY, NOW + day + 1000, grain),
            "a day and a millisecond by the clock"
        );
        let early_in_its_second = asked(0);
        assert!(
            !early_in_its_second.may_ask(DAY, NOW + day + 999, grain),
            "a day and almost a second by the clock"
        );
        assert!(early_in_its_second.may_ask(DAY, NOW + day + 1000, grain));
        let wait = Duration::from_millis(1500);
        assert!(!early_in_its_second.may_ask(wait, NOW + 1999, grain));
        assert!(early_in_its_second.may_ask(wait, NOW + 2000, grain));
    }

    #[test]
    fn does_not_ask_while_the_last_time_lies_ahead() {
        for grain in [Grain::Millisecond, Grain::Second] {
            assert!(!asked(-1).may_ask(Duration::ZERO, NOW, grain));
            assert!(!asked(-millis(DAY)).may_ask(DAY, NOW, grain));
            let never = History {
                asked_at_ms: Some(i64::MAX),
                registered: false,
            };
            assert!(!never.may_ask(DAY, -NOW, grain));
            let long_ago = History {
                asked_at_ms: Some(i64::MIN),
                registered: false,
            };
            assert!(long_ago.may_ask(DAY, NOW, grain));
        }
    }

    #[test]
    fn a_registration_alone_changes_nothing() {
        let history = History {
            registered: true,
            ..asked(millis(DAY) + 1)
        };
        assert!(history.may_ask(DAY, NOW, Grain::Millisecond));
    }

    #[test]
    fn appears_then_disappears_on_time() {
        let mut schedule = after(20, Some(15), Stay::SinceShown);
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
        let mut schedule = after(0, Some(15), Stay::SinceShown);
        schedule.start(NOW);
        let woke_up = NOW + millis(DAY);
        assert_eq!(schedule.advance(woke_up), Some(Step::Appear));
        assert_eq!(schedule.advance(woke_up), None);
        assert_eq!(schedule.next_at_ms(), Some(woke_up + 15_000));
    }

    #[test]
    fn counts_the_time_on_screen_from_the_start_if_asked_to() {
        let mut schedule = after(20, Some(35), Stay::SinceStart);
        schedule.start(NOW);
        assert_eq!(schedule.advance(NOW + 20_000), Some(Step::Appear));
        assert_eq!(schedule.next_at_ms(), Some(NOW + 35_000));
        assert_eq!(schedule.advance(NOW + 34_999), None);
        assert_eq!(schedule.advance(NOW + 35_000), Some(Step::Disappear));

        let mut late = after(20, Some(35), Stay::SinceStart);
        late.start(NOW);
        let woke_up = NOW + millis(DAY);
        assert_eq!(late.advance(woke_up), Some(Step::Appear));
        assert_eq!(
            late.advance(woke_up),
            Some(Step::Disappear),
            "its time is up"
        );
    }

    #[test]
    fn leaves_as_it_comes_when_both_delays_are_the_same() {
        let mut schedule = after(20, Some(20), Stay::SinceStart);
        schedule.start(NOW);
        assert_eq!(schedule.advance(NOW + 20_000), Some(Step::Appear));
        assert_eq!(schedule.advance(NOW + 20_000), Some(Step::Disappear));
    }

    #[test]
    fn stays_when_its_time_is_over_before_it_comes() {
        let mut schedule = after(20, Some(19), Stay::SinceStart);
        schedule.start(NOW);
        assert_eq!(schedule.advance(NOW + 20_000), Some(Step::Appear));
        assert_eq!(schedule.next_at_ms(), None);
    }

    #[test]
    fn stays_when_its_time_on_screen_is_zero() {
        for from in [Stay::SinceShown, Stay::SinceStart] {
            for wait in [0, 20] {
                let mut schedule = after(wait, Some(0), from);
                schedule.start(NOW);
                let due = NOW + millis(Duration::from_secs(wait));
                assert_eq!(schedule.advance(due), Some(Step::Appear));
                assert_eq!(schedule.next_at_ms(), None);
            }
        }
    }

    #[test]
    fn stays_once_the_user_reacts() {
        let mut schedule = after(0, Some(15), Stay::SinceShown);
        schedule.start(NOW);
        schedule.user_reacted();
        assert_eq!(schedule.advance(NOW), Some(Step::Appear));
        schedule.user_reacted();
        assert_eq!(schedule.next_at_ms(), None);
        assert_eq!(schedule.advance(NOW + 60_000), None);
    }

    #[test]
    fn does_nothing_once_stopped() {
        let mut schedule = after(0, None, Stay::SinceShown);
        schedule.start(NOW);
        schedule.stop();
        assert_eq!(schedule.advance(NOW + 1), None);
    }

    #[test]
    fn survives_absurd_delays() {
        let timing = Timing {
            appear_after: Duration::MAX,
            disappear_after: Some(Duration::MAX),
            ..Timing::default()
        };
        for from in [Stay::SinceShown, Stay::SinceStart] {
            let mut schedule = Schedule::new(timing, from);
            schedule.start(NOW);
            assert_eq!(schedule.next_at_ms(), Some(i64::MAX));
            assert_eq!(schedule.advance(i64::MAX), Some(Step::Appear));
            assert_eq!(schedule.next_at_ms(), Some(i64::MAX));
        }
    }
}
