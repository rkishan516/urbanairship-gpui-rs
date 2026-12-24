use std::{collections::VecDeque, time::Duration};

use airship_core::ContactId;

use crate::trigger::TriggerEvent;

/// A listing often arrives a little after the event that it wants to react to.
const WINDOW: Duration = Duration::from_secs(30);
const MOST: usize = 100;

struct Recent {
    at_ms: i64,
    /// Who did it, if that was settled then.
    contact: Option<ContactId>,
    event: TriggerEvent,
}

/// Events for the schedules that the next listing brings.
#[derive(Default)]
pub(super) struct RecentEvents {
    events: VecDeque<Recent>,
    has_listing: bool,
}

impl RecentEvents {
    /// Before the first listing the oldest events are kept, since the start of the app is
    /// among them. After it the newest are.
    pub fn push(&mut self, event: TriggerEvent, contact: Option<ContactId>, now_ms: i64) {
        if self.has_listing {
            self.forget_old(now_ms);
            if self.events.len() == MOST {
                self.events.pop_front();
            }
        }
        if self.events.len() < MOST {
            self.events.push_back(Recent {
                at_ms: now_ms,
                contact,
                event,
            });
        }
    }

    /// The events that schedules new in a listing should count, without those of another
    /// contact. Everything since the start for the first listing, whenever that arrives.
    pub fn for_listing(&mut self, contact: Option<&ContactId>, now_ms: i64) -> Vec<TriggerEvent> {
        if std::mem::replace(&mut self.has_listing, true) {
            self.forget_old(now_ms);
        }
        self.events
            .iter()
            .filter(|recent| recent.contact.is_none() || recent.contact.as_ref() == contact)
            .map(|recent| recent.event.clone())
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
        let window_ms = WINDOW.as_millis() as i64;
        self.events
            .retain(|recent| now_ms - recent.at_ms < window_ms);
    }
}
