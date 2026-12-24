//! The schedule lifecycle as one transition table. Its rules follow the Airship
//! Android SDK (Apache-2.0).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleState {
    /// Waiting for a trigger.
    Idle,
    /// A trigger reached its goal and preparation is due or under way.
    Triggered,
    /// Ready to run once its delay conditions are met and it is its turn.
    Prepared,
    /// On screen, or running its actions.
    Executing,
    /// Ran, and waits for its interval before it listens to triggers again.
    Paused,
    /// Expired, out of executions, or stopped.
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    /// An execution trigger reached its goal.
    Trigger,
    /// Preparation succeeded.
    Prepare,
    /// Preparation ended without a display. Skips and penalties look the same here: a penalty
    /// differs by the execution it adds to the ledger.
    Skip,
    /// A cancellation trigger reached its goal.
    CancelDelay,
    /// The prepared content is stale and must be prepared again.
    Invalidate,
    Execute,
    /// The display or actions ended.
    Complete,
    /// The app went away during an execution that should be shown again.
    Retry,
    /// The interval after the last execution passed.
    Resume,
    /// The listing holds a new definition.
    Update,
    /// The audience no longer includes this user, or the user asked not to see it again.
    Cancel,
    /// The schedule left the listing, or its end passed.
    Stop,
}

/// What a transition needs to know besides the state it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gate {
    /// The end passed, the limit is reached, or the listing dropped the schedule.
    pub is_over: bool,
    pub has_interval: bool,
}

impl ScheduleState {
    /// The state after `transition`, or `None` when it does not apply to the current state.
    pub fn next(self, transition: Transition, gate: Gate) -> Option<Self> {
        use ScheduleState::{Executing, Finished, Idle, Paused, Prepared, Triggered};

        let unless_over = |state| if gate.is_over { Finished } else { state };
        let at_rest = if gate.has_interval { Paused } else { Idle };

        Some(match (transition, self) {
            (Transition::Trigger, Idle) => unless_over(Triggered),
            (Transition::Prepare, Triggered) => unless_over(Prepared),
            (Transition::Skip, Triggered) => unless_over(Idle),
            // Refused by a frequency limit after preparation, when its turn had already come.
            (Transition::Skip, Prepared) => unless_over(at_rest),
            (Transition::CancelDelay, Triggered | Prepared) => unless_over(Idle),
            (Transition::Invalidate, Triggered | Prepared) => unless_over(Triggered),
            (Transition::Execute, Prepared) => Executing,
            (Transition::Complete, Executing) => unless_over(at_rest),
            (Transition::Retry, Executing) => unless_over(Triggered),
            (Transition::Resume, Paused) => unless_over(Idle),
            (Transition::Update, Finished) => unless_over(Idle),
            // An execution under way finishes. Its completion re-reads the gate.
            (Transition::Update, Executing) => Executing,
            (Transition::Update, state) => unless_over(state),
            (Transition::Stop, Executing) => return None,
            (Transition::Cancel | Transition::Stop, _) => Finished,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ScheduleState::*, *};

    const STATES: [ScheduleState; 6] = [Idle, Triggered, Prepared, Executing, Paused, Finished];

    /// One row per transition, one column per state in `STATES` order.
    fn row(transition: Transition, gate: Gate) -> [Option<ScheduleState>; 6] {
        STATES.map(|state| state.next(transition, gate))
    }

    #[test]
    fn transitions_of_a_live_schedule() {
        let live = Gate::default();
        let n = None;
        let table = [
            (Transition::Trigger, [Some(Triggered), n, n, n, n, n]),
            (Transition::Prepare, [n, Some(Prepared), n, n, n, n]),
            (Transition::Skip, [n, Some(Idle), Some(Idle), n, n, n]),
            (
                Transition::CancelDelay,
                [n, Some(Idle), Some(Idle), n, n, n],
            ),
            (
                Transition::Invalidate,
                [n, Some(Triggered), Some(Triggered), n, n, n],
            ),
            (Transition::Execute, [n, n, Some(Executing), n, n, n]),
            (Transition::Complete, [n, n, n, Some(Idle), n, n]),
            (Transition::Retry, [n, n, n, Some(Triggered), n, n]),
            (Transition::Resume, [n, n, n, n, Some(Idle), n]),
            (
                Transition::Update,
                [
                    Some(Idle),
                    Some(Triggered),
                    Some(Prepared),
                    Some(Executing),
                    Some(Paused),
                    Some(Idle),
                ],
            ),
            (Transition::Cancel, [Some(Finished); 6]),
            (
                Transition::Stop,
                [
                    Some(Finished),
                    Some(Finished),
                    Some(Finished),
                    n,
                    Some(Finished),
                    Some(Finished),
                ],
            ),
        ];
        for (transition, expected) in table {
            assert_eq!(row(transition, live), expected, "{transition:?}");
        }
    }

    #[test]
    fn a_schedule_that_is_over_can_only_finish() {
        let over = Gate {
            is_over: true,
            has_interval: true,
        };
        for transition in [
            Transition::Trigger,
            Transition::Prepare,
            Transition::Skip,
            Transition::CancelDelay,
            Transition::Invalidate,
            Transition::Complete,
            Transition::Retry,
            Transition::Resume,
        ] {
            for state in STATES {
                let next = state.next(transition, over);
                assert!(
                    matches!(next, None | Some(Finished)),
                    "{transition:?} from {state:?} gave {next:?}"
                );
            }
        }
    }

    #[test]
    fn an_interval_rests_in_paused() {
        let gate = Gate {
            is_over: false,
            has_interval: true,
        };
        assert_eq!(Executing.next(Transition::Complete, gate), Some(Paused));
        assert_eq!(Prepared.next(Transition::Skip, gate), Some(Paused));
        // Nothing ran and nothing was charged, so the next trigger may count at once.
        assert_eq!(Triggered.next(Transition::Skip, gate), Some(Idle));
    }
}
