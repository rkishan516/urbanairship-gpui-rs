//! Where in-app messages go when there is no window to draw them in.

use std::sync::Arc;

use airship::{
    CustomMessageDelegate, DisplayDelegate, DisplayOutcome, DisplayType, MessageDetails,
    PreparedMessage, Renderer,
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde::Serialize;
use tokio::sync::watch;

use super::record::Stopwatch;

/// What the SDK is told when the run ends with a message still up.
const NO_WINDOW: &str = "live_check has no window";

/// Takes the messages whose turn has come and keeps each one "on screen" until the run ends,
/// as a window would until the user closes it.
#[derive(Clone)]
pub struct Stage(Arc<Inner>);

struct Inner {
    watch: Stopwatch,
    /// True once the run is over and every message has to leave.
    curtain: watch::Sender<bool>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    arrivals: Vec<Arrival>,
    /// The ids of the messages that are up now.
    up: Vec<String>,
    calls: Vec<DelegateCall>,
    is_ready: bool,
}

/// A message that was handed over for display.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Arrival {
    pub t_ms: u64,
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub display_type: DisplayType,
    /// How a layout is presented: modal or banner.
    pub presentation: Option<String>,
    /// What the project calls the kind of message, such as `transactional`.
    pub message_type: Option<String>,
    pub priority: i64,
    pub handed_to: &'static str,
}

/// One call of the display delegate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DelegateCall {
    pub t_ms: u64,
    pub callback: &'static str,
    pub message_id: String,
    pub answer: Option<bool>,
    /// The call came because the run ended, not because of anything the flow did.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub at_end: bool,
}

impl Stage {
    pub fn new(watch: Stopwatch) -> Self {
        Self(Arc::new(Inner {
            watch,
            curtain: watch::Sender::new(false),
            state: Mutex::new(State {
                is_ready: true,
                ..State::default()
            }),
        }))
    }

    pub fn renderer(&self) -> Arc<dyn Renderer> {
        Arc::new(Headless(self.clone()))
    }

    pub fn custom_message_delegate(&self) -> Arc<dyn CustomMessageDelegate> {
        Arc::new(Headless(self.clone()))
    }

    /// A delegate that answers `is_ready` from now on, also when it was handed out before.
    pub fn display_delegate(&self, is_ready: bool) -> Arc<dyn DisplayDelegate> {
        self.0.state.lock().is_ready = is_ready;
        Arc::new(Headless(self.clone()))
    }

    /// Whether a message is up.
    pub fn is_occupied(&self) -> bool {
        !self.0.state.lock().up.is_empty()
    }

    /// The ids of the messages that are up.
    pub fn up(&self) -> Vec<String> {
        self.0.state.lock().up.clone()
    }

    pub fn arrivals(&self) -> Vec<Arrival> {
        self.0.state.lock().arrivals.clone()
    }

    pub fn delegate_calls(&self) -> Vec<DelegateCall> {
        self.0.state.lock().calls.clone()
    }

    /// Ends every display, now and from here on.
    pub fn close(&self) {
        self.0.curtain.send_replace(true);
    }

    async fn hold(&self, message: PreparedMessage, handed_to: &'static str) -> DisplayOutcome {
        let id = message.details.id.clone();
        {
            let presentation = message.message.display.pointer("/layout/presentation/type");
            let mut state = self.0.state.lock();
            state.arrivals.push(Arrival {
                t_ms: self.0.watch.ms(),
                id: id.clone(),
                name: message.details.name.clone(),
                display_type: message.message.display_type,
                presentation: presentation.and_then(|it| Some(it.as_str()?.to_owned())),
                message_type: message.details.message_type.clone(),
                priority: message.priority,
                handed_to,
            });
            state.up.push(id.clone());
        }
        // Also when the SDK takes the message back by dropping this display.
        let _up = Up {
            stage: self.clone(),
            id,
        };
        let mut curtain = self.0.curtain.subscribe();
        let _ = curtain.wait_for(|is_down| *is_down).await;
        // Nothing was shown, and the SDK is told so. It records no display and reports none.
        DisplayOutcome::NotDisplayable(NO_WINDOW.to_owned())
    }

    fn call(&self, callback: &'static str, message: &MessageDetails, answer: Option<bool>) {
        let call = DelegateCall {
            t_ms: self.0.watch.ms(),
            callback,
            message_id: message.id.clone(),
            answer,
            at_end: *self.0.curtain.borrow(),
        };
        self.0.state.lock().calls.push(call);
    }
}

struct Up {
    stage: Stage,
    id: String,
}

impl Drop for Up {
    fn drop(&mut self) {
        let mut state = self.stage.0.state.lock();
        if let Some(at) = state.up.iter().position(|id| *id == self.id) {
            state.up.remove(at);
        }
    }
}

/// The stage as the SDK sees it.
struct Headless(Stage);

#[async_trait]
impl Renderer for Headless {
    async fn display(&self, message: PreparedMessage) -> DisplayOutcome {
        self.0.hold(message, "renderer").await
    }
}

#[async_trait]
impl CustomMessageDelegate for Headless {
    async fn display(&self, message: PreparedMessage) -> DisplayOutcome {
        self.0.hold(message, "custom_message_delegate").await
    }
}

#[async_trait]
impl DisplayDelegate for Headless {
    async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
        let answer = self.0.0.state.lock().is_ready;
        self.0
            .call("isMessageReadyToDisplay", message, Some(answer));
        answer
    }

    async fn will_display(&self, message: &MessageDetails) {
        self.0.call("messageWillDisplay", message, None);
    }

    async fn finished_display(&self, message: &MessageDetails) {
        self.0.call("messageFinishedDisplaying", message, None);
    }
}
