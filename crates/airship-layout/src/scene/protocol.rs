//! What goes into a scene and what comes out.

use std::time::Duration;

use serde_json::{Map, Value};

use crate::environment::Environment;
use crate::model::{
    AiInference, AsyncViewAuth, AttributeName, AttributeValue, EmailRegistration, NodeId,
    SmsRegistration,
};
use crate::report::{Cause, LayoutContext, Report, Resolution};

/// Something the user, the clock or the host did. Events that name a view the
/// scene does not hold, or a view that cannot take the event, do nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneEvent {
    /// The scene is on screen. Send it again when an embedded scene that left
    /// the screen comes back, and to a copy of a state. It asks anew for content that has not loaded
    /// yet.
    Displayed,
    /// Time went by while the scene was on screen. Everything that waits, waits
    /// on this: automated actions, story progress, typing delays, retries,
    /// temporary state and banner timeouts. Send one when
    /// `SceneState::next_deadline` is reached, one before every other event for
    /// the time up to it, and about ten per second while story progress shows.
    Tick(Duration),
    /// Pass the plain host environment, without the layout's conditions.
    EnvironmentChanged(Environment),
    /// A click, or the keyboard equivalent, on a view for which
    /// `SceneState::is_tappable` is true.
    Tapped(NodeId),
    /// A link in the text of a label.
    LinkTapped(String),
    TextChanged {
        input: NodeId,
        text: String,
    },
    /// `index` counts into `TextInput::locales`.
    SmsLocaleSelected {
        input: NodeId,
        index: usize,
    },
    /// `index` counts into `Dropdown::options`.
    OptionSelected {
        dropdown: NodeId,
        index: usize,
    },
    /// The user went back to the first entry of a dropdown, the one that
    /// shows the placeholder. Does nothing to a required dropdown.
    OptionCleared {
        dropdown: NodeId,
    },
    ScoreSelected {
        input: NodeId,
        score: f64,
    },
    /// A swipe across a pager, named after the way the pointer moves.
    PagerSwiped {
        pager: NodeId,
        swipe: Swipe,
    },
    /// A click on a pager that no view inside it took. `x` and `y` run from
    /// 0 to 1 across the pager.
    PagerTapped {
        pager: NodeId,
        x: f64,
        y: f64,
    },
    /// The pointer went down on a pager and stayed, or was let go again.
    PagerHeld {
        pager: NodeId,
        is_pressed: bool,
    },
    /// The hold that has paused the pager ends without a release, because the host has another
    /// use for the pointer. The pages go on, and no gesture of the pager runs.
    PagerResumed(NodeId),
    /// `index` counts into `PagerItem::accessibility_actions` of the page that
    /// is shown.
    PageAccessibilityAction {
        pager: NodeId,
        index: usize,
    },
    /// Holds the clock of the page around `media` until `MediaReady`. A host
    /// that never sends it gets a clock that starts at once.
    MediaLoading(NodeId),
    MediaReady(NodeId),
    /// The user used the player's own controls.
    VideoPlayingChanged {
        media: NodeId,
        is_playing: bool,
    },
    VideoMutedChanged {
        media: NodeId,
        is_muted: bool,
    },
    /// The answer to `SceneEffect::ValidateInput`.
    InputValidated {
        request: ValidationRequestId,
        verdict: InputVerdict,
    },
    /// The app has a model that reads text, or it has one that cannot be used
    /// now. A scene that is never told knows of no model and leaves
    /// `ai_inference` alone, as the Web SDK does. A text that was typed before
    /// this event is put to the model when it changes.
    TextInferenceChanged {
        is_available: bool,
    },
    /// The answer to `SceneEffect::InferFromText`. `None` when the model gave
    /// none. An output that does not fit `AiInference::output_schema` counts
    /// as none.
    TextInferred {
        request: InferenceRequestId,
        output: Option<Value>,
    },
    /// The body of the answer to `SceneEffect::LoadAsyncView`.
    AsyncViewLoaded {
        controller: NodeId,
        content: Value,
    },
    AsyncViewFailed {
        controller: NodeId,
        error: AsyncViewError,
    },
    GridResized {
        grid: NodeId,
        width: f64,
    },
    /// A click on a banner, outside its buttons. Means something only when
    /// `SceneState::is_message_tappable` says so.
    MessageTapped,
    /// The host closes the scene: a click outside, the escape key, a banner
    /// swiped away.
    DismissRequested(Resolution),
    /// The scene is off the screen, and its exit motion is over. Its end is
    /// reported now, with the time up to here. Without a
    /// `SceneEffect::Dismiss` before it, something else took the scene away,
    /// such as a closed window, and that counts as `UserDismissed`.
    Gone,
}

impl SceneEvent {
    pub(super) fn cause(&self) -> Cause {
        match self {
            Self::Tapped(_)
            | Self::LinkTapped(_)
            | Self::TextChanged { .. }
            | Self::SmsLocaleSelected { .. }
            | Self::OptionSelected { .. }
            | Self::OptionCleared { .. }
            | Self::ScoreSelected { .. }
            | Self::PagerSwiped { .. }
            | Self::PagerTapped { .. }
            | Self::PagerHeld { .. }
            | Self::PagerResumed(_)
            | Self::PageAccessibilityAction { .. }
            | Self::VideoPlayingChanged { .. }
            | Self::VideoMutedChanged { .. }
            | Self::MessageTapped
            | Self::DismissRequested(_)
            | Self::Gone => Cause::User,
            Self::Displayed
            | Self::Tick(_)
            | Self::EnvironmentChanged(_)
            | Self::MediaLoading(_)
            | Self::MediaReady(_)
            | Self::InputValidated { .. }
            | Self::TextInferenceChanged { .. }
            | Self::TextInferred { .. }
            | Self::AsyncViewLoaded { .. }
            | Self::AsyncViewFailed { .. }
            | Self::GridResized { .. } => Cause::Scene,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swipe {
    Left,
    Right,
    Up,
    Down,
}

/// Something the host has to do, in the order given.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneEffect {
    Report {
        report: Report,
        context: LayoutContext,
    },
    /// Take the scene off the screen, then send `SceneEvent::Gone`. Until then
    /// send `SceneEvent::Tick` for the time that the exit motion takes. The
    /// scene ignores all other events.
    Dismiss {
        /// Also cancel the schedule, so that the message never shows again.
        cancel: bool,
    },
    /// `context.cause` says whether the user is behind it.
    RunActions {
        actions: Map<String, Value>,
        context: LayoutContext,
    },
    SetAttributes(Vec<AttributeChange>),
    RegisterChannels(Vec<ChannelRegistration>),
    OpenUrl(String),
    /// Take the keyboard focus away from the inputs of the scene.
    ClearFocus,
    /// Answer with `SceneEvent::InputValidated`.
    ValidateInput {
        request: ValidationRequestId,
        input: InputToValidate,
    },
    /// Put `text` to the app's model and answer with
    /// `SceneEvent::TextInferred`. The text is trimmed and not empty. Asked
    /// 2 seconds after the last keystroke, or at once when a button waits.
    InferFromText {
        request: InferenceRequestId,
        text: String,
        inference: AiInference,
    },
    /// Fetch the JSON and answer with `AsyncViewLoaded` or `AsyncViewFailed`.
    /// The web SDK gives up after 60 seconds.
    LoadAsyncView {
        controller: NodeId,
        url: String,
        auth: Option<AsyncViewAuth>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeChange {
    pub name: AttributeName,
    pub value: AttributeValue,
}

/// An address that a submitted form asks to register for the contact.
#[derive(Debug, Clone, PartialEq)]
pub enum ChannelRegistration {
    Email {
        address: String,
        options: EmailRegistration,
    },
    Sms {
        address: String,
        options: SmsRegistration,
    },
}

/// Pairs a verdict with the text it was asked for. A verdict on text that has
/// changed since is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValidationRequestId(pub(super) u64);

/// Pairs an answer of the model with the text it was asked about. An answer
/// about text that has changed since is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InferenceRequestId(pub(super) u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputToValidate {
    Email(String),
    Sms {
        number: String,
        country_code: String,
        /// Calling code with its plus sign.
        prefix: String,
        /// Known when the input registers the number.
        sender_id: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputVerdict {
    /// Carries the address in the form to report and register.
    Valid(String),
    Invalid,
    /// The check itself failed. The scene asks again later.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsyncViewError {
    /// No connection, an unreadable body or missing credentials.
    Client,
    Timeout,
    Server {
        status: u16,
    },
}
