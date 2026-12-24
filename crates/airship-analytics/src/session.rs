use std::sync::Arc;

use airship_core::{Storage, StorageExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const KEY: &str = "analytics_session";
const IDLE_LIMIT_MS: u64 = 30 * 60 * 1000;
const NOTIFICATION_CREDIT_MS: u64 = 20 * 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Session {
    pub id: String,
    /// The push whose notification led to this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

pub(crate) struct Activity {
    pub session: Session,
    /// Whether this activity began the session.
    pub started: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    session: Option<Session>,
    #[serde(default)]
    last_active_ms: i64,
    #[serde(default)]
    opened_notification: Option<OpenedNotification>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OpenedNotification {
    send_id: String,
    at_ms: i64,
}

/// A session is a stretch of use without a 30 minute break. It survives restarts.
///
/// The clock can be set back, so distances in time count in both directions.
pub(crate) struct Sessions {
    storage: Arc<dyn Storage>,
    state: Mutex<State>,
}

impl Sessions {
    pub fn open(storage: Arc<dyn Storage>) -> Self {
        let state = storage.read(KEY).ok().flatten().unwrap_or_default();
        Self {
            storage,
            state: Mutex::new(state),
        }
    }

    pub fn current_id(&self) -> Option<String> {
        let state = self.state.lock();
        state.session.as_ref().map(|session| session.id.clone())
    }

    /// The user came to the application. Continues the session, or starts one after a long
    /// break or a click on a notification.
    pub fn arrive(&self, now_ms: i64) -> Activity {
        let mut state = self.state.lock();
        let send_id = state
            .opened_notification
            .take()
            .filter(|opened| now_ms.abs_diff(opened.at_ms) < NOTIFICATION_CREDIT_MS)
            .map(|opened| opened.send_id);
        let is_idle = now_ms.abs_diff(state.last_active_ms) > IDLE_LIMIT_MS;
        if is_idle || send_id.is_some() {
            state.session = None;
        }
        let activity = Self::continue_or_start(&mut state, send_id);
        state.last_active_ms = now_ms;
        self.save(&state);
        activity
    }

    /// The session an event at `now_ms` belongs to.
    pub fn for_event(&self, now_ms: i64) -> Activity {
        let mut state = self.state.lock();
        let activity = Self::continue_or_start(&mut state, None);
        if activity.started {
            state.last_active_ms = now_ms;
            self.save(&state);
        }
        activity
    }

    /// The user left. The idle limit counts from here.
    pub fn leave(&self, now_ms: i64) {
        let mut state = self.state.lock();
        if state.session.is_some() {
            state.last_active_ms = now_ms;
            self.save(&state);
        }
    }

    /// The next [`arrive`](Self::arrive) is credited to `send_id` if it comes soon.
    pub fn notification_opened(&self, send_id: String, now_ms: i64) {
        let mut state = self.state.lock();
        state.opened_notification = Some(OpenedNotification {
            send_id,
            at_ms: now_ms,
        });
        self.save(&state);
    }

    pub fn clear(&self) {
        let mut state = self.state.lock();
        *state = State::default();
        if let Err(error) = self.storage.remove(KEY) {
            tracing::warn!(%error, "could not clear the session");
        }
    }

    fn continue_or_start(state: &mut State, send_id: Option<String>) -> Activity {
        let started = state.session.is_none();
        let session = state.session.get_or_insert_with(|| Session {
            id: Uuid::new_v4().to_string(),
            send_id,
        });
        Activity {
            session: session.clone(),
            started,
        }
    }

    fn save(&self, state: &State) {
        if let Err(error) = self.storage.write(KEY, state) {
            tracing::warn!(%error, "could not save the session");
        }
    }
}
