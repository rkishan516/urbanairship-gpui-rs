//! What an interaction does.
//!
//! Layouts state this in two ways: older ones as `button_click` behaviours,
//! `actions` and `state_actions`, newer ones as `outcomes`. Both decode into
//! [`Outcome`], so nothing downstream needs to know which one was used.

use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::environment::Platform;
use crate::lossy;

/// One step of an interaction.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    #[serde(rename = "airship_action")]
    RunActions {
        actions: ActionsPayload,
    },
    Dismiss {
        /// True also cancels the schedule, so the message never shows again.
        #[serde(default, deserialize_with = "lossy::field")]
        cancel: bool,
    },
    PagerPlayback {
        command: PagerPlayback,
    },
    #[serde(rename = "pager_jump_navigation")]
    PagerJump {
        page: PagerEnd,
    },
    #[serde(rename = "pager_step_navigation")]
    PagerStep {
        direction: PagerStep,
        #[serde(
            default,
            rename = "boundary_behavior",
            deserialize_with = "lossy::field"
        )]
        at_boundary: AtBoundary,
    },
    MediaPlayback {
        command: MediaPlayback,
    },
    MediaAudio {
        command: MediaAudio,
    },
    StateAction {
        action: StateAction,
    },
    Form {
        command: FormCommand,
    },
    #[serde(alias = "async_view_retry")]
    AsyncView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagerPlayback {
    Pause,
    Resume,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagerEnd {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagerStep {
    Next,
    Previous,
}

/// What a pager step does when there is no page to go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtBoundary {
    #[default]
    Ignore,
    Dismiss,
    Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaPlayback {
    Play,
    Pause,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaAudio {
    Mute,
    Unmute,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormCommand {
    Validate,
    Submit,
}

/// A change to the nearest state controller.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StateAction {
    /// A null value removes the key. After `ttl_seconds` the key goes away.
    Set {
        key: String,
        #[serde(default)]
        value: Value,
        #[serde(default, deserialize_with = "lossy::field")]
        ttl_seconds: Option<f64>,
    },
    Clear,
    /// Stores the value of the input that caused the action.
    SetFormValue {
        key: String,
        #[serde(default, deserialize_with = "lossy::field")]
        ttl_seconds: Option<f64>,
    },
}

impl From<StateAction> for Outcome {
    fn from(action: StateAction) -> Self {
        Self::StateAction { action }
    }
}

/// Airship actions by name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionsPayload(Map<String, Value>);

const PLATFORM_OVERRIDES: &str = "platform_action_overrides";

impl ActionsPayload {
    pub fn new(actions: Map<String, Value>) -> Self {
        Self(actions)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The actions to run on `platform`. The platform's own values win, and a
    /// null value switches an action off.
    pub fn resolve(&self, platform: Platform) -> Map<String, Value> {
        let mut actions = self.0.clone();
        let overrides = actions.shift_remove(PLATFORM_OVERRIDES);
        if let Some(Value::Object(own)) =
            overrides.and_then(|mut it| Some(it.get_mut(platform.as_str())?.take()))
        {
            actions.extend(own);
        }
        actions.retain(|_, value| !value.is_null());
        actions
    }
}

impl<'de> Deserialize<'de> for ActionsPayload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Map::deserialize(deserializer).map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Behavior {
    FormValidate,
    FormSubmit,
    PagerNext,
    PagerPrevious,
    PagerNextOrDismiss,
    PagerNextOrFirst,
    PagerStart,
    PagerEnd,
    PagerPause,
    PagerResume,
    PagerTogglePause,
    VideoPlay,
    VideoPause,
    VideoTogglePlay,
    VideoMute,
    VideoUnmute,
    VideoToggleMute,
    AsyncViewRetry,
    Dismiss,
    Cancel,
}

impl Behavior {
    /// Behaviours run in this order, not in the order the layout lists them.
    fn rank(self) -> u8 {
        match self {
            Self::FormValidate => 0,
            Self::FormSubmit => 1,
            Self::PagerNext
            | Self::PagerPrevious
            | Self::PagerNextOrDismiss
            | Self::PagerNextOrFirst
            | Self::PagerStart
            | Self::PagerEnd => 2,
            Self::PagerPause
            | Self::PagerResume
            | Self::PagerTogglePause
            | Self::VideoPlay
            | Self::VideoPause
            | Self::VideoTogglePlay
            | Self::VideoMute
            | Self::VideoUnmute
            | Self::VideoToggleMute
            | Self::AsyncViewRetry => 3,
            Self::Dismiss | Self::Cancel => 4,
        }
    }
}

impl From<Behavior> for Outcome {
    fn from(behavior: Behavior) -> Self {
        let next = |at_boundary| Self::PagerStep {
            direction: PagerStep::Next,
            at_boundary,
        };
        match behavior {
            Behavior::FormValidate => Self::Form {
                command: FormCommand::Validate,
            },
            Behavior::FormSubmit => Self::Form {
                command: FormCommand::Submit,
            },
            Behavior::PagerNext => next(AtBoundary::Ignore),
            Behavior::PagerNextOrDismiss => next(AtBoundary::Dismiss),
            Behavior::PagerNextOrFirst => next(AtBoundary::Wrap),
            Behavior::PagerPrevious => Self::PagerStep {
                direction: PagerStep::Previous,
                at_boundary: AtBoundary::Ignore,
            },
            Behavior::PagerStart => Self::PagerJump {
                page: PagerEnd::Start,
            },
            Behavior::PagerEnd => Self::PagerJump {
                page: PagerEnd::End,
            },
            Behavior::PagerPause => Self::PagerPlayback {
                command: PagerPlayback::Pause,
            },
            Behavior::PagerResume => Self::PagerPlayback {
                command: PagerPlayback::Resume,
            },
            Behavior::PagerTogglePause => Self::PagerPlayback {
                command: PagerPlayback::Toggle,
            },
            Behavior::VideoPlay => Self::MediaPlayback {
                command: MediaPlayback::Play,
            },
            Behavior::VideoPause => Self::MediaPlayback {
                command: MediaPlayback::Pause,
            },
            Behavior::VideoTogglePlay => Self::MediaPlayback {
                command: MediaPlayback::Toggle,
            },
            Behavior::VideoMute => Self::MediaAudio {
                command: MediaAudio::Mute,
            },
            Behavior::VideoUnmute => Self::MediaAudio {
                command: MediaAudio::Unmute,
            },
            Behavior::VideoToggleMute => Self::MediaAudio {
                command: MediaAudio::Toggle,
            },
            Behavior::AsyncViewRetry => Self::AsyncView,
            Behavior::Dismiss => Self::Dismiss { cancel: false },
            Behavior::Cancel => Self::Dismiss { cancel: true },
        }
    }
}

impl Outcome {
    /// Whether an automated action with this outcome sets the length of its
    /// page.
    pub fn ends_page(&self) -> bool {
        matches!(
            self,
            Self::Dismiss { .. } | Self::PagerStep { .. } | Self::PagerJump { .. }
        )
    }
}

/// An ordered list of outcomes, read from whichever fields the owner carries:
/// `outcomes`, or else `button_click` / `behaviors`, `state_actions` and
/// `actions`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outcomes(pub Vec<Outcome>);

impl Outcomes {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::ops::Deref for Outcomes {
    type Target = [Outcome];

    fn deref(&self) -> &[Outcome] {
        &self.0
    }
}

#[derive(Deserialize)]
struct OutcomesWire {
    #[serde(default, deserialize_with = "lossy::optional_list")]
    outcomes: Option<Vec<Outcome>>,
    #[serde(default, alias = "behaviors", deserialize_with = "lossy::list")]
    button_click: Vec<Behavior>,
    #[serde(default, deserialize_with = "lossy::list")]
    state_actions: Vec<StateAction>,
    #[serde(default)]
    actions: Value,
}

impl<'de> Deserialize<'de> for Outcomes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut wire = OutcomesWire::deserialize(deserializer)?;
        if let Some(outcomes) = wire.outcomes {
            return Ok(Self(outcomes));
        }
        wire.button_click.sort_by_key(|it| it.rank());
        // Buttons carry one payload, automated actions and gestures a list.
        let payloads = match wire.actions {
            Value::Object(actions) => vec![actions],
            Value::Array(items) => items
                .into_iter()
                .filter_map(|it| match it {
                    Value::Object(actions) => Some(actions),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        Ok(Self(
            wire.state_actions
                .into_iter()
                .map(Outcome::from)
                .chain(wire.button_click.into_iter().map(Outcome::from))
                .chain(payloads.into_iter().map(|actions| Outcome::RunActions {
                    actions: ActionsPayload(actions),
                }))
                .collect(),
        ))
    }
}
