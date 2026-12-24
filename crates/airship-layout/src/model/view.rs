//! The view tree.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::color::LayoutColor;
use super::container::{
    AsyncViewController, Container, CustomView, Grid, LinearLayout, ScrollLayout, StateController,
    VideoController, WebView,
};
use super::graphic::Override;
use super::input::{
    Checkbox, CheckboxController, ChoiceController, Dropdown, FormController, RadioInput, Score,
    TextInput, Toggle, ToggleLayout,
};
use super::outcome::Outcomes;
use super::pager::{Pager, PagerController, PagerIndicator, StoryIndicator};
use super::style::{Border, Shadow};
use super::widget::{Button, IconView, Label, Media, StackImageView};
use crate::lossy;
use crate::predicate::Predicate;

/// Identifies one view for as long as its layout is alive. Ids are handed out
/// while decoding and are unique in the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u64);

impl NodeId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone)]
pub struct View {
    pub id: NodeId,
    pub common: Common,
    pub kind: ViewKind,
}

/// Compares content. Ids differ between two decodes of the same layout.
impl PartialEq for View {
    fn eq(&self, other: &Self) -> bool {
        self.common == other.common && self.kind == other.kind
    }
}

/// Properties that every view can carry.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Common {
    #[serde(deserialize_with = "lossy::field")]
    pub border: Option<Border>,
    #[serde(deserialize_with = "lossy::field")]
    pub background_color: Option<LayoutColor>,
    #[serde(deserialize_with = "lossy::field")]
    pub shadow: Option<Shadow>,
    #[serde(deserialize_with = "lossy::field")]
    pub visibility: Option<Visibility>,
    #[serde(deserialize_with = "lossy::list")]
    pub event_handlers: Vec<EventHandler>,
    /// Every listed behaviour must allow the view for it to be enabled.
    #[serde(rename = "enabled", deserialize_with = "lossy::list")]
    pub enable_behaviors: Vec<EnableBehavior>,
    #[serde(deserialize_with = "lossy::list")]
    pub state_triggers: Vec<StateTrigger>,
    #[serde(rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: CommonOverrides,
    #[serde(deserialize_with = "lossy::field")]
    pub content_description: Option<String>,
    #[serde(deserialize_with = "lossy::field")]
    pub localized_content_description: Option<LocalizedText>,
    #[serde(deserialize_with = "lossy::field")]
    pub accessibility_hidden: bool,
}

impl Common {
    /// Keys that no view kind reads for itself.
    const KEYS: [&str; 10] = [
        "border",
        "background_color",
        "shadow",
        "visibility",
        "event_handlers",
        "enabled",
        "state_triggers",
        "content_description",
        "localized_content_description",
        "accessibility_hidden",
    ];
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CommonOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub border: Vec<Override<Border>>,
    #[serde(deserialize_with = "lossy::list")]
    pub background_color: Vec<Override<LayoutColor>>,
    #[serde(deserialize_with = "lossy::list")]
    pub shadow: Vec<Override<Shadow>>,
    #[serde(deserialize_with = "lossy::list")]
    pub content_description: Vec<Override<String>>,
    #[serde(deserialize_with = "lossy::list")]
    pub localized_content_description: Vec<Override<LocalizedText>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Visibility {
    /// Flips `default` while it matches.
    pub invert_when_state_matches: Predicate,
    pub default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnableBehavior {
    FormValidation,
    FormSubmission,
    PagerNext,
    PagerPrevious,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Tap,
    FormInput,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EventHandler {
    #[serde(rename = "type")]
    pub event: EventKind,
    #[serde(flatten)]
    pub outcomes: Outcomes,
}

/// Runs outcomes when the state starts to match.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StateTrigger {
    pub identifier: String,
    pub trigger_when_state_matches: Predicate,
    /// Arms a fired trigger again. Without it the trigger fires once.
    #[serde(default)]
    pub reset_when_state_matches: Option<Predicate>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub on_trigger: Outcomes,
}

/// Text with localisation keys that an app may translate.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LocalizedText {
    #[serde(default, deserialize_with = "lossy::field")]
    pub r#ref: Option<String>,
    /// Tried in order, before `ref`.
    #[serde(default, deserialize_with = "lossy::list")]
    pub refs: Vec<String>,
    pub fallback: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ViewKind {
    Container(Container),
    LinearLayout(LinearLayout),
    Grid(Grid),
    ScrollLayout(ScrollLayout),
    Media(Media),
    Label(Label),
    /// A button around a label, an image, a stack of images or a whole view.
    Button(Button),
    StackImageView(StackImageView),
    IconView(IconView),
    WebView(WebView),
    CustomView(CustomView),
    Empty,
    Pager(Pager),
    PagerController(PagerController),
    PagerIndicator(PagerIndicator),
    StoryIndicator(StoryIndicator),
    /// Both `form_controller` and `nps_form_controller`.
    FormController(FormController),
    StateController(StateController),
    VideoController(VideoController),
    AsyncViewController(AsyncViewController),
    CheckboxController(CheckboxController),
    RadioController(ChoiceController),
    ScoreController(ChoiceController),
    Checkbox(Checkbox),
    RadioInput(RadioInput),
    Toggle(Toggle),
    /// `basic_toggle_layout`, `checkbox_toggle_layout`,
    /// `radio_input_toggle_layout` and `score_toggle_layout`.
    ToggleLayout(ToggleLayout),
    Score(Score),
    TextInput(TextInput),
    Dropdown(Dropdown),
    /// A type this version does not know, or a known type that did not decode.
    /// Renders as nothing.
    Unsupported(Unsupported),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub view_type: String,
    pub reason: String,
}

impl View {
    pub(crate) fn from_object(mut object: Map<String, Value>) -> Self {
        let mut common: Map<String, Value> = Common::KEYS
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), object.shift_remove(*key)?)))
            .collect();
        if let Some(overrides) = object.get("view_overrides") {
            common.insert("view_overrides".into(), overrides.clone());
        }
        Self {
            id: NodeId::next(),
            common: serde_json::from_value(Value::Object(common)).unwrap_or_default(),
            kind: ViewKind::from_object(object),
        }
    }

    /// The direct children in layout order.
    pub fn children(&self) -> Vec<&Arc<View>> {
        match &self.kind {
            ViewKind::Container(it) => it.items.iter().map(|it| &it.view).collect(),
            ViewKind::LinearLayout(it) => it.items.iter().map(|it| &it.view).collect(),
            ViewKind::Grid(it) => it
                .header
                .iter()
                .chain(&it.items)
                .chain(&it.footer)
                .map(|it| &it.view)
                .collect(),
            ViewKind::Pager(it) => it.items.iter().map(|it| &it.view).collect(),
            ViewKind::ScrollLayout(it) => vec![&it.view],
            ViewKind::Button(it) => it.content.view().into_iter().collect(),
            ViewKind::PagerController(it) => vec![&it.view],
            ViewKind::FormController(it) => vec![&it.view],
            ViewKind::StateController(it) => vec![&it.view],
            ViewKind::VideoController(it) => vec![&it.view],
            ViewKind::AsyncViewController(it) => vec![&it.placeholder],
            ViewKind::CheckboxController(it) => vec![&it.view],
            ViewKind::RadioController(it) | ViewKind::ScoreController(it) => vec![&it.view],
            ViewKind::ToggleLayout(it) => vec![&it.view],
            ViewKind::Media(_)
            | ViewKind::Label(_)
            | ViewKind::StackImageView(_)
            | ViewKind::IconView(_)
            | ViewKind::WebView(_)
            | ViewKind::CustomView(_)
            | ViewKind::Empty
            | ViewKind::PagerIndicator(_)
            | ViewKind::StoryIndicator(_)
            | ViewKind::Checkbox(_)
            | ViewKind::RadioInput(_)
            | ViewKind::Toggle(_)
            | ViewKind::Score(_)
            | ViewKind::TextInput(_)
            | ViewKind::Dropdown(_)
            | ViewKind::Unsupported(_) => Vec::new(),
        }
    }

    /// Calls `visit` for this view and everything below it, parents first.
    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a View)) {
        visit(self);
        for child in self.children() {
            child.walk(visit);
        }
    }
}

impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Map::deserialize(deserializer).map(Self::from_object)
    }
}

impl ViewKind {
    fn from_object(object: Map<String, Value>) -> Self {
        let Some(view_type) = object.get("type").and_then(Value::as_str) else {
            return Self::Unsupported(Unsupported {
                view_type: String::new(),
                reason: "the view has no type".into(),
            });
        };
        let view_type = view_type.to_owned();
        Self::decode(&view_type, Value::Object(object)).unwrap_or_else(|reason| {
            Self::Unsupported(Unsupported {
                view_type,
                reason: reason.to_string(),
            })
        })
    }

    fn decode(view_type: &str, value: Value) -> serde_json::Result<Self> {
        use serde_json::from_value;
        Ok(match view_type {
            "container" => Self::Container(from_value(value)?),
            "linear_layout" => Self::LinearLayout(from_value(value)?),
            "grid_layout" => Self::Grid(from_value(value)?),
            "scroll_layout" => Self::ScrollLayout(from_value(value)?),
            "media" => Self::Media(from_value(value)?),
            "label" => Self::Label(from_value(value)?),
            "label_button" | "image_button" | "stack_image_button" | "button_layout" => {
                Self::Button(from_value(value)?)
            }
            "stack_image_view" => Self::StackImageView(from_value(value)?),
            "icon_view" => Self::IconView(from_value(value)?),
            "web_view" => Self::WebView(from_value(value)?),
            "custom_view" => Self::CustomView(from_value(value)?),
            "empty_view" => Self::Empty,
            "pager" => Self::Pager(from_value(value)?),
            "pager_controller" => Self::PagerController(from_value(value)?),
            "pager_indicator" => Self::PagerIndicator(from_value(value)?),
            "story_indicator" => Self::StoryIndicator(from_value(value)?),
            "form_controller" | "nps_form_controller" => Self::FormController(from_value(value)?),
            "state_controller" => Self::StateController(from_value(value)?),
            "video_controller" => Self::VideoController(from_value(value)?),
            "async_view_controller" => Self::AsyncViewController(from_value(value)?),
            "checkbox_controller" => Self::CheckboxController(from_value(value)?),
            "radio_input_controller" => Self::RadioController(from_value(value)?),
            "score_controller" => Self::ScoreController(from_value(value)?),
            "checkbox" => Self::Checkbox(from_value(value)?),
            "radio_input" => Self::RadioInput(from_value(value)?),
            "toggle" => Self::Toggle(from_value(value)?),
            "basic_toggle_layout"
            | "checkbox_toggle_layout"
            | "radio_input_toggle_layout"
            | "score_toggle_layout" => Self::ToggleLayout(from_value(value)?),
            "score" => Self::Score(from_value(value)?),
            "text_input" => Self::TextInput(from_value(value)?),
            "dropdown_input" => Self::Dropdown(from_value(value)?),
            other => {
                return Err(serde::de::Error::custom(format!(
                    "unknown view type {other}"
                )));
            }
        })
    }
}
