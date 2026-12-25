//! The view tree.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use super::color::LayoutColor;
use super::container::{
    AsyncViewController, Container, CustomView, Grid, LinearLayout, ScrollLayout, StateController,
    VideoController, WebView,
};
use super::graphic::{IconName, MediaType, Override};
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

type Undecoded = Vec<(NodeId, Map<String, Value>)>;

thread_local! {
    /// How many views are around the one that is being decoded. The lossy
    /// decoders start afresh for every value, so it cannot travel along.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// The children of the view that is being decoded, by the views that stand in for them. None
    /// while no view is.
    static CHILDREN: RefCell<Option<Undecoded>> = const { RefCell::new(None) };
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
    /// Its place stays empty.
    Unsupported(Unsupported),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub view_type: String,
    pub reason: String,
    /// Whether the Web SDK shows nothing of a scene with such a view. Without this it leaves the
    /// place of the view empty, as it does for a type that it does not know.
    pub is_known: bool,
}

impl View {
    /// The most views from the top of a scene down to its innermost view. Every
    /// step takes a view from its parent, so without an end a layout from the
    /// server could use up the stack. The deepest known scene has 18.
    pub const MAX_DEPTH: usize = 32;

    /// `depth` is the number of views around this one.
    pub(crate) fn at_depth(depth: usize, object: Map<String, Value>) -> Self {
        let outside = DEPTH.replace(depth);
        let view = Self::from_object(object);
        DEPTH.set(outside);
        view
    }

    pub(super) fn from_object(mut object: Map<String, Value>) -> Self {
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

    /// A child is decoded once its parent is, and an empty view stands in for it until then. The
    /// decoders of the fields around it take up to 30 KB from the stack in a debug build, which
    /// would add up from view to view.
    fn now_or_later(object: Map<String, Value>) -> Self {
        CHILDREN
            .with_borrow_mut(|children| match children {
                Some(children) => {
                    let id = NodeId::next();
                    children.push((id, object));
                    Ok(Self {
                        id,
                        common: Common::default(),
                        kind: ViewKind::Empty,
                    })
                }
                None => Err(object),
            })
            .unwrap_or_else(Self::from_object)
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

    /// Whether it comes down to nothing but views that this version cannot read.
    pub fn is_blank(&self) -> bool {
        let children = self.children();
        if children.is_empty() {
            return matches!(self.kind, ViewKind::Unsupported(_));
        }
        children.iter().all(|child| child.is_blank())
    }
}

impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Map::deserialize(deserializer).map(Self::now_or_later)
    }
}

impl ViewKind {
    fn from_object(object: Map<String, Value>) -> Self {
        let depth = DEPTH.get();
        DEPTH.set(depth + 1);
        let outside = CHILDREN.replace(Some(Vec::new()));
        let mut kind = Self::decode_object(object, depth);
        let children = CHILDREN.replace(None).unwrap_or_default();
        kind.decode_children(children);
        CHILDREN.set(outside);
        DEPTH.set(depth);
        kind
    }

    /// Puts the children into the places of the views that stand in for them.
    fn decode_children(&mut self, mut children: Undecoded) {
        for view in self.children_mut() {
            let child = children.iter().position(|(id, _)| *id == view.id);
            if let Some(child) = child {
                *view = Arc::new(View::from_object(children.swap_remove(child).1));
            }
        }
    }

    /// What [`View::children`] has.
    fn children_mut(&mut self) -> Vec<&mut Arc<View>> {
        match self {
            Self::Container(it) => it.items.iter_mut().map(|it| &mut it.view).collect(),
            Self::LinearLayout(it) => it.items.iter_mut().map(|it| &mut it.view).collect(),
            Self::Grid(it) => {
                let edges = it.header.iter_mut().chain(&mut it.footer);
                edges.chain(&mut it.items).map(|it| &mut it.view).collect()
            }
            Self::Pager(it) => it.items.iter_mut().map(|it| &mut it.view).collect(),
            Self::ScrollLayout(it) => vec![&mut it.view],
            Self::Button(it) => it.content.view_mut().into_iter().collect(),
            Self::PagerController(it) => vec![&mut it.view],
            Self::FormController(it) => vec![&mut it.view],
            Self::StateController(it) => vec![&mut it.view],
            Self::VideoController(it) => vec![&mut it.view],
            Self::AsyncViewController(it) => vec![&mut it.placeholder],
            Self::CheckboxController(it) => vec![&mut it.view],
            Self::RadioController(it) | Self::ScoreController(it) => vec![&mut it.view],
            Self::ToggleLayout(it) => vec![&mut it.view],
            Self::Media(_)
            | Self::Label(_)
            | Self::StackImageView(_)
            | Self::IconView(_)
            | Self::WebView(_)
            | Self::CustomView(_)
            | Self::Empty
            | Self::PagerIndicator(_)
            | Self::StoryIndicator(_)
            | Self::Checkbox(_)
            | Self::RadioInput(_)
            | Self::Toggle(_)
            | Self::Score(_)
            | Self::TextInput(_)
            | Self::Dropdown(_)
            | Self::Unsupported(_) => Vec::new(),
        }
    }

    fn decode_object(object: Map<String, Value>, depth: usize) -> Self {
        let Some(view_type) = object.get("type").and_then(Value::as_str) else {
            return Self::Unsupported(Unsupported {
                view_type: String::new(),
                reason: "the view has no type".into(),
                is_known: false,
            });
        };
        let view_type = view_type.to_owned();
        if depth >= View::MAX_DEPTH {
            return Self::Unsupported(Unsupported {
                view_type,
                reason: format!("it is inside more than {} views", View::MAX_DEPTH - 1),
                is_known: true,
            });
        }
        Self::decode(&view_type, Value::Object(object)).unwrap_or_else(|reason| {
            Self::Unsupported(Unsupported {
                view_type,
                reason: reason.to_string(),
                is_known: true,
            })
        })
    }

    fn decode(view_type: &str, mut value: Value) -> serde_json::Result<Self> {
        if let Some(reason) = left_out(view_type, &value) {
            return Ok(Self::Unsupported(Unsupported {
                view_type: view_type.to_owned(),
                reason,
                is_known: false,
            }));
        }
        if let Some(missing) = missing_in_items(view_type, &value) {
            return Err(serde_json::Error::custom(missing));
        }
        if has_unknown_icon(view_type, &value) {
            value["type"] = "stack_image_button".into();
            value["items"] = Value::Array(Vec::new());
        }
        match view_type {
            "container" => read(value, Self::Container),
            "linear_layout" => read(value, Self::LinearLayout),
            "grid_layout" => read(value, Self::Grid),
            "scroll_layout" => read(value, Self::ScrollLayout),
            "media" => read(value, Self::Media),
            "label" => read(value, Self::Label),
            "label_button" | "image_button" | "stack_image_button" | "button_layout" => {
                read(value, Self::Button)
            }
            "stack_image_view" => read(value, Self::StackImageView),
            "icon_view" => read(value, Self::IconView),
            "web_view" => read(value, Self::WebView),
            "custom_view" => read(value, Self::CustomView),
            "empty_view" => Ok(Self::Empty),
            "pager" => read(value, Self::Pager),
            "pager_controller" => read(value, Self::PagerController),
            "pager_indicator" => read(value, Self::PagerIndicator),
            "story_indicator" => read(value, Self::StoryIndicator),
            "form_controller" | "nps_form_controller" => read(value, Self::FormController),
            "state_controller" => read(value, Self::StateController),
            "video_controller" => read(value, Self::VideoController),
            "async_view_controller" => read(value, Self::AsyncViewController),
            "checkbox_controller" => read(value, Self::CheckboxController),
            "radio_input_controller" => read(value, Self::RadioController),
            "score_controller" => read(value, Self::ScoreController),
            "checkbox" => read(value, Self::Checkbox),
            "radio_input" => read(value, Self::RadioInput),
            "toggle" => read(value, Self::Toggle),
            "basic_toggle_layout"
            | "checkbox_toggle_layout"
            | "radio_input_toggle_layout"
            | "score_toggle_layout" => read(value, Self::ToggleLayout),
            "score" => read(value, Self::Score),
            "text_input" => read(value, Self::TextInput),
            "dropdown_input" => read(value, Self::Dropdown),
            other => Ok(Self::Unsupported(Unsupported {
                view_type: other.to_owned(),
                reason: format!("unknown view type {other}"),
                is_known: false,
            })),
        }
    }
}

/// Why the Web SDK leaves the place of this view empty.
fn left_out(view_type: &str, value: &Value) -> Option<String> {
    match view_type {
        "media" => {
            let Some(media_type) = value.get("media_type").and_then(Value::as_str) else {
                return Some("unknown media type".into());
            };
            let is_known = MediaType::deserialize(&value["media_type"]).is_ok();
            (!is_known).then(|| format!("unknown media type {media_type}"))
        }
        "pager_indicator" => {
            let has_bindings = value.get("bindings").is_some_and(|it| !it.is_null());
            (!has_bindings).then(|| "the indicator has no bindings".into())
        }
        _ => None,
    }
}

/// What an item of this layout lacks that the Web SDK cannot do without. Any other bad item is
/// dropped.
fn missing_in_items(view_type: &str, value: &Value) -> Option<&'static str> {
    let is_linear = view_type == "linear_layout";
    if !is_linear && !matches!(view_type, "container" | "grid_layout" | "pager") {
        return None;
    }
    let items = value.get("items").and_then(Value::as_array)?;
    let lacks = |key: &str| {
        let mut items = items.iter().filter_map(Value::as_object);
        items.any(|item| item.get(key).is_none_or(Value::is_null))
    };
    if lacks("view") {
        Some("an item has no view")
    } else if is_linear && lacks("size") {
        Some("an item has no size")
    } else {
        None
    }
}

/// The Web SDK draws such a button without a picture.
fn has_unknown_icon(view_type: &str, value: &Value) -> bool {
    let image = value.get("image").filter(|_| view_type == "image_button");
    image.is_some_and(|image| {
        image.get("type").and_then(Value::as_str) == Some("icon")
            && (image.get("icon").and_then(Value::as_str))
                .is_some_and(|name| IconName::ALL.iter().all(|it| it.as_str() != name))
    })
}

/// Views decode views, so what one level takes from the stack counts. A call of
/// its own keeps the room for one kind from being taken for all of them.
#[inline(never)]
fn read<T: DeserializeOwned>(
    value: Value,
    kind: impl FnOnce(T) -> ViewKind,
) -> serde_json::Result<ViewKind> {
    serde_json::from_value(value).map(kind)
}
