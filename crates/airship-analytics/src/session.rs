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

impl Session {
    fn new(send_id: Option<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            send_id,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    session: Option<Session>,
    /// Whether a session began that Airship has yet to hear of. Runs without a channel leave it to
    /// the first one that has a channel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_unreported: bool,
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
        let sessions = Self {
            storage,
            state: Mutex::default(),
        };
        *sessions.state.lock() = State {
            is_allowed: true,
            ..sessions.stored()
        };
        sessions
    }

    fn stored(&self) -> State {
        self.storage.read(KEY).ok().flatten().unwrap_or_default()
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

    /// The user came to the application. A session begins with a start after a long break and with
    /// a click on a notification. Returns whether there is one to [report](Self::take_unreported).
    pub fn arrive(&self, now_ms: i64, is_start: bool) -> bool {
        let mut state = self.state.lock();
        let send_id = state
            .opened_notification
            .take()
            .filter(|opened| now_ms.abs_diff(opened.at_ms) < NOTIFICATION_CREDIT_MS)
            .map(|opened| opened.send_id);
        let is_idle = now_ms.abs_diff(state.last_active_ms) > IDLE_LIMIT_MS;
        if send_id.is_some() || is_start && is_idle {
            state.session = Some(Session::new(send_id));
            state.is_unreported = true;
        }
        state.last_active_ms = now_ms;
        self.save(&state);
        state.is_unreported
    }

    /// The session to report now that there is a channel. If the first one ended because analytics
    /// were switched off before, another begins.
    pub fn take_unreported(&self) -> Option<Session> {
        let mut state = self.state.lock();
        if !std::mem::take(&mut state.is_unreported) {
            return None;
        }
        let session = state.session.get_or_insert_with(|| Session::new(None));
        let session = session.clone();
        self.save(&state);
        if !state.is_allowed {
            // The decision holds for later runs too, but nothing about this one is stored.
            let stored = self.stored();
            if stored.is_unreported {
                self.write(&State {
                    is_unreported: false,
                    ..stored
                });
            }
        }
        Some(session)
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
