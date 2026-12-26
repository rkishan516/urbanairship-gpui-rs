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
use super::widget::{Button, ButtonContent, IconView, Label, Media, StackImageView};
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
    /// Flips `default` while it matches. Without one nothing does.
    #[serde(default = "never", deserialize_with = "predicate_or_never")]
    pub invert_when_state_matches: Predicate,
    #[serde(default, deserialize_with = "is_truthy")]
    pub default: bool,
}

fn never() -> Predicate {
    Predicate::Or(Vec::new())
}

fn predicate_or_never<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Predicate, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_else(never))
}

/// Whether JavaScript takes the value as true, as the Web SDK does.
fn is_truthy<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Null => false,
        Value::Bool(it) => it,
        Value::Number(it) => it.as_f64() != Some(0.0),
        Value::String(it) => !it.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    })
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
    /// Whether the Web SDK shows nothing of a scene with such a view on screen. Without this it
    /// leaves the place of the view empty, as it does for a type that it does not know.
    pub is_known: bool,
    /// Whether it does so while the view is hidden or on a later page as well. It asks all views
    /// for their pictures before it shows any.
    pub stops_unseen: bool,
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
        if let ViewKind::Button(it) = &self.kind
            && matches!(it.content, ButtonContent::Label { .. })
        {
            return false;
        }
        let children = self.children();
        if children.is_empty() {
            return matches!(self.kind, ViewKind::Unsupported(_));
        }
        children.iter().all(|child| child.is_blank())
    }
}

impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let object = match Value::deserialize(deserializer)? {
            // To the Web SDK a list is an object without a type.
            Value::Array(_) => Map::new(),
            value => Map::deserialize(value).map_err(D::Error::custom)?,
        };
        Ok(Self::now_or_later(object))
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
                stops_unseen: false,
            });
        };
        let view_type = view_type.to_owned();
        if depth >= View::MAX_DEPTH {
            return Self::Unsupported(Unsupported {
                view_type,
                reason: format!("it is inside more than {} views", View::MAX_DEPTH - 1),
                is_known: true,
                stops_unseen: false,
            });
        }
        let value = Value::Object(object);
        let stops_unseen = has_no_picture(&view_type, &value);
        Self::decode(&view_type, value).unwrap_or_else(|reason| {
            Self::Unsupported(Unsupported {
                view_type,
                reason: reason.to_string(),
                is_known: true,
                stops_unseen,
            })
        })
    }

    fn decode(view_type: &str, mut value: Value) -> serde_json::Result<Self> {
        if let Some(reason) = left_out(view_type, &value) {
            return Ok(Self::Unsupported(Unsupported {
                view_type: view_type.to_owned(),
                reason,
                is_known: false,
                stops_unseen: false,
            }));
        }
        if let Some(missing) = missing_in_items(view_type, &value) {
            return Err(serde_json::Error::custom(missing));
        }
        let empty = without_its_picture(view_type, &value);
        if let Some(empty) = empty {
            value["type"] = empty.into();
            value["items"] = Value::Array(Vec::new());
        }
        if view_type == "media" && value["media_type"] == "video" && !value["url"].is_string() {
            value["url"] = "".into();
        }
        match empty.unwrap_or(view_type) {
            "container" => read(value, Self::Container),
            "linear_layout" => read(value, Self::LinearLayout),
            "grid_layout" => read(value, Self::Grid),
            "scroll_layout" => read(value, Self::ScrollLayout),
            "media" => read(value, Self::Media),
            "label" => Label::from_value(value).map(Self::Label),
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
                stops_unseen: false,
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
        "custom_view" => {
            let has_name = value.get("name").is_some_and(Value::is_string);
            (!has_name).then(|| "the custom view has no name".into())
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
        Some(NO_VIEW)
    } else if is_linear && lacks("size") {
        Some("an item has no size")
    } else {
        None
    }
}

/// Whether the view, if it cannot be read, is one that the Web SDK fails on while it looks for
/// the pictures of a scene.
fn has_no_picture(view_type: &str, value: &Value) -> bool {
    match view_type {
        "image_button" => match value.get("image") {
            Some(Value::Object(image)) => image.get("url").is_some_and(|url| !url.is_string()),
            Some(Value::Array(_)) => false,
            _ => true,
        },
        "media" => value["media_type"] == "image" && !value["url"].is_string(),
        _ => missing_in_items(view_type, value) == Some(NO_VIEW),
    }
}

const NO_VIEW: &str = "an item has no view";

/// The type with nothing in it that stands for this view, if it is a button or an icon without a
/// picture that can be read. The Web SDK draws such a view empty.
fn without_its_picture(view_type: &str, value: &Value) -> Option<&'static str> {
    let has_no_icon = |it: &Value| {
        let name = it.get("icon").and_then(Value::as_str);
        !name.is_some_and(|name| IconName::ALL.iter().any(|it| it.as_str() == name))
    };
    match view_type {
        "icon_view" => {
            let is_empty = value.get("icon").is_none_or(has_no_icon);
            is_empty.then_some("empty_view")
        }
        "image_button" => {
            let image = value.get("image");
            let image = image.filter(|it| it.is_object() || it.is_array())?;
            let is_empty = match image.get("type").and_then(Value::as_str) {
                Some("icon") => has_no_icon(image),
                Some("url") => image.get("url").is_none(),
                _ => true,
            };
            is_empty.then_some("stack_image_button")
        }
        _ => None,
    }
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
