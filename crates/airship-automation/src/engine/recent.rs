use std::{collections::VecDeque, time::Duration};

use airship_core::ContactId;

use crate::trigger::TriggerEvent;

/// A listing often arrives a little after the event that it wants to react to.
const WINDOW: Duration = Duration::from_secs(30);
const MOST: usize = 100;

#[derive(Clone)]
pub(super) struct Recent {
    pub at_ms: i64,
    doer: Doer,
    pub event: TriggerEvent,
}

/// Who did something.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Doer {
    Contact(ContactId),
    /// The server has yet to say. Holds the id until then, if there is one.
    Unsettled(Option<ContactId>),
}

/// Events for the schedules that the next listing brings.
#[derive(Default)]
pub(super) struct RecentEvents {
    events: VecDeque<Recent>,
    /// Whether the server said in this run what it lists. A stored listing may miss the very
    /// schedule that waits for the start of the app.
    is_listing_confirmed: bool,
}

impl RecentEvents {
    /// Before the first confirmed listing the oldest events are kept, since the start of the app
    /// is among them. After it the newest are.
    pub fn push(&mut self, event: TriggerEvent, doer: Doer, now_ms: i64) {
        if self.is_listing_confirmed {
            self.forget_old(now_ms);
            if self.events.len() == MOST {
                self.events.pop_front();
            }
        }
        if self.events.len() < MOST {
            self.events.push_back(Recent {
                at_ms: now_ms,
                doer,
                event,
            });
        }
    }

    /// The events that schedules new in a listing should count, without those of another
    /// contact than the one who `is_present`. Everything since the start for every listing up to
    /// the first that `is_confirmed`, whenever that arrives.
    pub fn for_listing(
        &mut self,
        is_confirmed: bool,
        is_present: impl Fn(&Doer) -> bool,
        now_ms: i64,
    ) -> Vec<Recent> {
        if self.is_listing_confirmed {
            self.forget_old(now_ms);
        }
        self.is_listing_confirmed |= is_confirmed;
        self.events
            .iter()
            .filter(|recent| {
                // What was done during a sign-in belongs to it. Later it may be of someone else.
                let is_from_sign_in = || {
                    matches!(recent.doer, Doer::Unsettled(_))
                        && (recent.is_within_window(now_ms) || !recent.event.is_personal())
                };
                is_from_sign_in() || is_present(&recent.doer)
            })
            .cloned()
            .collect()
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// No event is younger than `now_ms`, even if the clock was set back since.
    pub fn clamp(&mut self, now_ms: i64) {
        for recent in &mut self.events {
            recent.at_ms = now_ms.min(recent.at_ms);
        }
    }

    fn forget_old(&mut self, now_ms: i64) {
        self.events.retain(|recent| recent.is_within_window(now_ms));
    }
}

impl Recent {
    fn is_within_window(&self, now_ms: i64) -> bool {
        now_ms - self.at_ms < WINDOW.as_millis() as i64
    }
}
