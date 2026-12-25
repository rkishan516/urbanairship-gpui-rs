use std::{sync::Arc, time::Duration};

use airship_core::{Storage, StorageExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const KEY: &str = "analytics_session";
const IDLE_LIMIT_MS: u64 = 30 * 60 * 1000;
const NOTIFICATION_CREDIT_MS: u64 = 20 * 1000;
/// How often the time is noted while the user is there. A run that crashes seems to have ended up
/// to this long before.
pub(crate) const NOTE_EVERY: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Session {
    pub id: String,
    /// The push whose notification led to this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    session: Option<Session>,
    #[serde(default)]
    last_active_ms: i64,
    #[serde(default)]
    opened_notification: Option<OpenedNotification>,
    /// Whether analytics is a chosen feature. Without it a session lives in memory only.
    #[serde(skip)]
    is_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OpenedNotification {
    send_id: String,
    at_ms: i64,
}

/// A session begins with a run of the application, also while analytics is off. A restart within
/// 30 minutes continues it, and it lasts for as long as the application stays open.
///
/// The clock can be set back, so distances in time count in both directions.
pub(crate) struct Sessions {
    storage: Arc<dyn Storage>,
    state: Mutex<State>,
}

impl Sessions {
    pub fn open(storage: Arc<dyn Storage>) -> Self {
        let stored: State = storage.read(KEY).ok().flatten().unwrap_or_default();
        Self {
            storage,
            state: Mutex::new(State {
                is_allowed: true,
                ..stored
            }),
        }
    }

    /// `None` while analytics is off, and after it was switched off during this run.
    pub fn current(&self) -> Option<Session> {
        let state = self.state.lock();
        state.session.clone().filter(|_| state.is_allowed)
    }

    /// Follows the choice for analytics. A session does not outlive a switch-off, but the time of
    /// the last activity does, so that the next start knows whether it continues.
    pub fn allow(&self, is_allowed: bool) {
        let mut state = self.state.lock();
        if std::mem::replace(&mut state.is_allowed, is_allowed) == is_allowed {
            return;
        }
        if !is_allowed {
            let opened = state.opened_notification.take();
            let session = state.session.take();
            if opened.is_none() && session.is_none() {
                return;
            }
        }
        self.write(&state);
    }

    /// The user came to the application. Returns the session if one began, which takes a start
    /// after a long break or a click on a notification.
    pub fn arrive(&self, now_ms: i64, is_start: bool) -> Option<Session> {
        let mut state = self.state.lock();
        let send_id = state
            .opened_notification
            .take()
            .filter(|opened| now_ms.abs_diff(opened.at_ms) < NOTIFICATION_CREDIT_MS)
            .map(|opened| opened.send_id);
        let is_idle = now_ms.abs_diff(state.last_active_ms) > IDLE_LIMIT_MS;
        let begins = send_id.is_some() || is_start && is_idle;
        if begins {
            state.session = Some(Session {
                id: Uuid::new_v4().to_string(),
                send_id,
            });
        }
        state.last_active_ms = now_ms;
        self.save(&state);
        state.session.clone().filter(|_| begins)
    }

    /// The user is still there, or leaves. The idle limit counts from here.
    pub fn note_activity(&self, now_ms: i64) {
        let mut state = self.state.lock();
        state.last_active_ms = now_ms;
        self.save(&state);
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

    fn save(&self, state: &State) {
        if state.is_allowed {
            self.write(state);
        }
    }

    fn write(&self, state: &State) {
        if let Err(error) = self.storage.write(KEY, state) {
            tracing::warn!(%error, "could not save the session");
        }
    }
}
