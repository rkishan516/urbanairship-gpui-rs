//! What a schedule still waits for after its trigger fired.

use std::time::Duration;

use airship_core::Result;
use serde::Deserialize;
use serde_json::Value;

use crate::{
    trigger::{Role, Trigger},
    window::{Availability, ExecutionWindow},
};

/// Preparation may start this long before the delay ends.
const PREPARE_AHEAD: Duration = Duration::from_secs(30);
/// How long a window whose time zone is unknown here stays shut.
const UNUSABLE_WINDOW_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Default)]
pub struct Delay {
    pub after: Duration,
    pub app_state: Option<AppState>,
    /// Any of these. Empty means everywhere.
    pub screens: Vec<String>,
    /// Never met: this SDK does not track regions.
    pub region_id: Option<String>,
    pub cancellation_triggers: Vec<Trigger>,
    pub window: Option<ExecutionWindow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppState {
    Foreground,
    Background,
}

#[derive(Deserialize)]
struct Wire {
    seconds: Option<f64>,
    app_state: Option<AppState>,
    screen: Option<OneOrMany>,
    region_id: Option<String>,
    cancellation_triggers: Option<Vec<Value>>,
    #[serde(alias = "execution_window")]
    display_window: Option<ExecutionWindow>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

/// Where the user is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Surroundings {
    pub app_state: AppState,
    pub screen: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    Over,
    For(Duration),
    /// Until the surroundings change.
    ForSurroundings,
}

impl Delay {
    pub(crate) fn parse(json: &Value) -> Result<Self> {
        let wire = Wire::deserialize(json)
            .map_err(|error| airship_core::Error::InvalidResponse(format!("delay: {error}")))?;
        Ok(Self {
            after: Duration::try_from_secs_f64(wire.seconds.unwrap_or(0.0).max(0.0))
                .unwrap_or(Duration::MAX),
            app_state: wire.app_state,
            screens: match wire.screen {
                None => Vec::new(),
                Some(OneOrMany::One(screen)) => vec![screen],
                Some(OneOrMany::Many(screens)) => screens,
            },
            region_id: wire.region_id,
            cancellation_triggers: wire
                .cancellation_triggers
                .unwrap_or_default()
                .iter()
                .map(|trigger| Trigger::parse(trigger, Role::Cancellation))
                .collect::<Result<_>>()?,
            window: wire.display_window,
        })
    }

    /// How long preparation should wait, so that what it learns is still true at the display.
    pub(crate) fn until_preparation(&self, waited: Duration, now_ms: i64) -> Option<Duration> {
        let early = self.after.saturating_sub(PREPARE_AHEAD);
        let remaining = early.saturating_sub(waited);
        if !remaining.is_zero() {
            return Some(remaining);
        }
        self.until_window(now_ms)
    }

    pub(crate) fn until_execution(
        &self,
        waited: Duration,
        surroundings: &Surroundings,
        now_ms: i64,
    ) -> Wait {
        let remaining = self.after.saturating_sub(waited);
        if !remaining.is_zero() {
            return Wait::For(remaining);
        }
        if !self.accepts(surroundings) {
            return Wait::ForSurroundings;
        }
        self.until_window(now_ms).map_or(Wait::Over, Wait::For)
    }

    fn accepts(&self, surroundings: &Surroundings) -> bool {
        let on_screen = || {
            let screen = surroundings.screen.as_ref();
            screen.is_some_and(|screen| self.screens.contains(screen))
        };
        self.region_id.is_none()
            && self
                .app_state
                .is_none_or(|state| state == surroundings.app_state)
            && (self.screens.is_empty() || on_screen())
    }

    fn until_window(&self, now_ms: i64) -> Option<Duration> {
        match self.window.as_ref()?.availability(now_ms) {
            Ok(Availability::Now) => None,
            Ok(Availability::After(wait)) => Some(wait),
            Err(error) => {
                tracing::warn!(%error, "a display window cannot be used");
                Some(UNUSABLE_WINDOW_WAIT)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use airship_core::testing::TEST_EPOCH_MS;
    use serde_json::json;

    use super::*;

    const NOW: i64 = TEST_EPOCH_MS;

    fn delay(json: Value) -> Delay {
        Delay::parse(&json).unwrap()
    }

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn on(screen: Option<&str>, app_state: AppState) -> Surroundings {
        Surroundings {
            app_state,
            screen: screen.map(str::to_owned),
        }
    }

    #[test]
    fn preparation_starts_half_a_minute_early() {
        let delay = delay(json!({"seconds": 100}));
        let wait = |waited| delay.until_preparation(seconds(waited), NOW);
        assert_eq!(wait(0), Some(seconds(70)));
        assert_eq!(wait(70), None);
        let anywhere = on(None, AppState::Foreground);
        let wait = |waited| delay.until_execution(seconds(waited), &anywhere, NOW);
        assert_eq!(wait(70), Wait::For(seconds(30)));
        assert_eq!(wait(100), Wait::Over);
    }

    #[test]
    fn surroundings() {
        let wait = |json: Value, surroundings: Surroundings| {
            delay(json).until_execution(Duration::ZERO, &surroundings, NOW)
        };
        let home = || on(Some("home"), AppState::Foreground);
        assert_eq!(wait(json!({"screen": "home"}), home()), Wait::Over);
        assert_eq!(
            wait(json!({"screen": ["cart", "home"]}), home()),
            Wait::Over
        );
        assert_eq!(
            wait(json!({"screen": ["cart"]}), home()),
            Wait::ForSurroundings
        );
        assert_eq!(
            wait(json!({"screen": "home"}), on(None, AppState::Foreground)),
            Wait::ForSurroundings
        );
        assert_eq!(wait(json!({"app_state": "foreground"}), home()), Wait::Over);
        assert_eq!(
            wait(json!({"app_state": "background"}), home()),
            Wait::ForSurroundings
        );
        assert_eq!(
            wait(json!({"region_id": "r"}), home()),
            Wait::ForSurroundings
        );
    }

    #[test]
    fn either_window_key_holds_back_preparation_and_display() {
        let rule = json!({
            "type": "daily", "time_zone": {"type": "utc"},
            "time_range": {"start_hour": 1, "end_hour": 2},
        });
        for key in ["display_window", "execution_window"] {
            let delay = delay(json!({key: {"include": [rule]}}));
            let wait = delay.until_preparation(Duration::ZERO, NOW);
            assert_eq!(wait, Some(seconds(3600)));
            let anywhere = on(None, AppState::Foreground);
            let wait = delay.until_execution(Duration::ZERO, &anywhere, NOW);
            assert_eq!(wait, Wait::For(seconds(3600)));
        }
    }
}
