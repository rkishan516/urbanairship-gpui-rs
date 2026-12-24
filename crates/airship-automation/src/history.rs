//! When each message was last displayed, and last billed.

use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

use airship_core::{CoreContext, StorageExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

const KEY: &str = "automation.displays";
/// An embedded message that keeps coming back within one trigger session is billed again only
/// after this long.
const EMBEDDED_IMPRESSION_INTERVAL_MS: i64 = 30 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Past {
    displayed_session: String,
    impression_session: String,
    impression_ms: i64,
}

/// `display` of a report context.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct DisplayContext {
    pub is_first_display: bool,
    pub is_first_display_trigger_session: bool,
    pub trigger_session_id: String,
}

#[derive(Clone)]
pub(crate) struct DisplayHistory {
    core: CoreContext,
    past: Arc<Mutex<BTreeMap<String, Past>>>,
}

impl DisplayHistory {
    pub fn load(core: CoreContext) -> Self {
        let past = core.storage.read(KEY).unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read the display history");
            None
        });
        Self {
            core,
            past: Arc::new(Mutex::new(past.unwrap_or_default())),
        }
    }

    /// Notes a display. Also tells whether it is a billable impression.
    pub fn displayed(
        &self,
        schedule_id: &str,
        session_id: &str,
        is_embedded: bool,
    ) -> (DisplayContext, bool) {
        let now_ms = self.core.clock.now_ms();
        let mut history = self.past.lock();
        let before = history.get(schedule_id);
        let context = DisplayContext {
            is_first_display: before.is_none(),
            is_first_display_trigger_session: before
                .is_none_or(|before| before.displayed_session != session_id),
            trigger_session_id: session_id.to_owned(),
        };
        let already_billed = before.filter(|before| {
            is_embedded
                && before.impression_session == session_id
                && now_ms - before.impression_ms <= EMBEDDED_IMPRESSION_INTERVAL_MS
        });
        let is_impression = already_billed.is_none();
        let past = Past {
            displayed_session: session_id.to_owned(),
            impression_session: session_id.to_owned(),
            impression_ms: already_billed.map_or(now_ms, |before| before.impression_ms),
        };
        history.insert(schedule_id.to_owned(), past);
        self.save(&history);
        (context, is_impression)
    }

    pub fn retain(&self, schedules: &HashSet<&str>) {
        let mut history = self.past.lock();
        let before = history.len();
        history.retain(|id, _| schedules.contains(id.as_str()));
        if history.len() != before {
            self.save(&history);
        }
    }

    fn save(&self, history: &BTreeMap<String, Past>) {
        if let Err(error) = self.core.storage.write(KEY, history) {
            tracing::warn!(%error, "cannot save the display history");
        }
    }
}
