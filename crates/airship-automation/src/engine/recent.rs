use std::{collections::VecDeque, time::Duration};

use crate::trigger::TriggerEvent;

/// A listing often arrives a little after the event that it wants to react to.
const WINDOW: Duration = Duration::from_secs(30);
const MOST: usize = 100;

/// Events for the schedules that the next listing brings.
#[derive(Default)]
pub(super) struct RecentEvents {
    events: VecDeque<(i64, TriggerEvent)>,
    has_listing: bool,
}

impl RecentEvents {
    /// Before the first listing the oldest events are kept, since the start of the app is
    /// among them. After it the newest are.
    pub fn push(&mut self, event: TriggerEvent, now_ms: i64) {
        if self.has_listing {
            self.forget_old(now_ms);
            if self.events.len() == MOST {
                self.events.pop_front();
            }
        }
        if self.events.len() < MOST {
            self.events.push_back((now_ms, event));
        }
    }

    /// The events that schedules new in a listing should count. Everything since the start
    /// for the first listing, whenever that arrives.
    pub fn for_listing(&mut self, now_ms: i64) -> Vec<TriggerEvent> {
        if std::mem::replace(&mut self.has_listing, true) {
            self.forget_old(now_ms);
        }
        self.events.iter().map(|(_, event)| event.clone()).collect()
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// No event is younger than `now_ms`, even if the clock was set back since.
    pub fn clamp(&mut self, now_ms: i64) {
        for (at_ms, _) in &mut self.events {
            *at_ms = now_ms.min(*at_ms);
        }
    }

    fn forget_old(&mut self, now_ms: i64) {
        let window_ms = WINDOW.as_millis() as i64;
        self.events.retain(|(at_ms, _)| now_ms - at_ms < window_ms);
    }
}
