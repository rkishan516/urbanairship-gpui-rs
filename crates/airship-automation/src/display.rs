//! What the host application provides to put messages on screen.

use std::{sync::Arc, time::Duration};

use airship_core::Result;
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Map, Value};

use crate::{message::InAppMessage, reporter::InAppReporter, schedule::Schedule};

/// A message whose turn has come.
#[derive(Clone)]
pub struct PreparedMessage {
    pub details: MessageDetails,
    pub message: Arc<InAppMessage>,
    /// Lower comes first.
    pub priority: i64,
    /// Tell it what the user sees and does.
    pub reporter: InAppReporter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayOutcome {
    /// The message was on screen and is gone.
    Finished,
    /// Like `Finished`, and the user must not see it again.
    Cancelled,
    /// Nothing was shown, for the given reason. Costs the schedule no execution, but it stays
    /// off until its definition changes.
    NotDisplayable(String),
}

/// Implemented by the GUI layer. Called on the SDK's runtime, never on the UI thread.
#[async_trait]
pub trait Renderer: Send + Sync + 'static {
    /// Loads what the message needs, such as images. The schedule waits and tries again after
    /// an error, and other schedules go on meanwhile.
    async fn prepare(&self, _message: &InAppMessage) -> Result<()> {
        Ok(())
    }

    /// Shows the message and resolves once it left the screen. A display whose future is
    /// dropped should close: the SDK is shutting down.
    async fn display(&self, message: PreparedMessage) -> DisplayOutcome;

    /// Runs the actions of an action schedule, or those attached to a message once it was
    /// shown.
    async fn run_actions(&self, _actions: Map<String, Value>) {}
}

/// Describes a message to the host application.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageDetails {
    /// The id of its schedule, which reports call the message id.
    pub id: String,
    pub name: String,
    pub campaigns: Option<Value>,
    pub extras: Option<Value>,
    /// `None` when the schedule names none.
    pub message_type: Option<String>,
}

impl MessageDetails {
    pub(crate) fn new(schedule: &Schedule, message: &InAppMessage) -> Self {
        Self {
            id: schedule.id.clone(),
            name: message.name.clone(),
            campaigns: schedule.campaigns.clone(),
            extras: message.extra.clone(),
            message_type: schedule.message_type.clone(),
        }
    }
}

/// Lets the host application time displays and follow them. A call that takes longer than ten
/// seconds is given up.
#[async_trait]
pub trait DisplayDelegate: Send + Sync + 'static {
    /// Return false to hold the message back. It is asked again fifteen seconds later, when
    /// another message closes, when the screen changes and when the app comes to the front. It is
    /// asked at once after `InAppAutomation::resume` and
    /// `InAppAutomation::notify_display_conditions_changed`. No answer in time counts as false.
    async fn is_ready_to_display(&self, _message: &MessageDetails) -> bool {
        true
    }

    /// Called as the display begins, which does not wait for it. The calls to this method and to
    /// [`finished_display`](Self::finished_display) come one at a time and in order.
    async fn will_display(&self, _message: &MessageDetails) {}

    async fn finished_display(&self, _message: &MessageDetails) {}
}

/// Shows messages of the `custom` display type. Without a delegate they cannot be displayed.
#[async_trait]
pub trait CustomMessageDelegate: Send + Sync + 'static {
    async fn display(&self, message: PreparedMessage) -> DisplayOutcome;
}

/// What the host application may change at any time.
#[derive(Default)]
pub(crate) struct Controls(Mutex<Settings>);

#[derive(Clone, Default)]
pub(crate) struct Settings {
    pub is_paused: bool,
    /// Set together with `is_paused`, and cleared by the engine as it forgets the refusals. It
    /// would otherwise ask the delegate before that and again after it.
    pub holds_messages: bool,
    /// Least time between two messages.
    pub interval: Duration,
    pub delegate: Option<Arc<dyn DisplayDelegate>>,
    pub custom: Option<Arc<dyn CustomMessageDelegate>>,
}

impl Controls {
    pub fn new(is_paused: bool, interval: Duration) -> Self {
        Self(Mutex::new(Settings {
            is_paused,
            holds_messages: is_paused,
            interval,
            ..Settings::default()
        }))
    }

    pub fn get(&self) -> Settings {
        self.0.lock().clone()
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut Settings) -> T) -> T {
        change(&mut self.0.lock())
    }
}
