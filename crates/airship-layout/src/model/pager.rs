//! Pagers, gestures and page indicators.

use std::sync::Arc;

use serde::{Deserialize, Deserializer, de::Error};
use serde_json::{Map, Value};

use super::color::{LayoutColor, or_unseen, unpainted};
use super::graphic::{Background, Bindings};
use super::outcome::{ActionsPayload, Outcome, Outcomes, StateAction};
use super::style::{Direction, length};
use super::view::{LocalizedText, View};
use crate::lossy;
use crate::predicate::Predicate;

/// Shows one of its pages at a time.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Pager {
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    #[serde(deserialize_with = "lossy::list")]
    pub items: Vec<PagerItem>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub disable_swipe: bool,
    /// Each match switches off swiping between pages.
    #[serde(default, deserialize_with = "lossy::list")]
    pub disable_swipe_when: Vec<DisableSwipe>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub gestures: Vec<Gesture>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub backgrounds: Vec<Background>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DisableSwipe {
    #[serde(default)]
    pub when_state_matches: Option<Predicate>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "PagerItemWire")]
pub struct PagerItem {
    /// Empty if the page has none. Anything but a text is written as JSON.
    pub identifier: String,
    key: Option<PageKey>,
    /// Run every time the page is shown.
    pub on_display: Vec<Outcome>,
    pub automated_actions: Vec<AutomatedAction>,
    pub accessibility_actions: Vec<AccessibilityAction>,
    /// Where "next" goes, for pagers with branching. The first match wins and
    /// no match ends the path here.
    pub next_page: Vec<PageSelector>,
    pub view: Arc<View>,
}

/// An identifier with its type, by which the Web SDK tells pages apart. What JavaScript does not
/// take as true names no page, and neither does an object or a list.
#[derive(Debug, Clone, PartialEq)]
enum PageKey {
    Text(String),
    Number(f64),
    True,
}

impl PageKey {
    fn new(identifier: &Value) -> Option<Self> {
        match identifier {
            Value::String(it) if !it.is_empty() => Some(Self::Text(it.clone())),
            Value::Number(it) => it.as_f64().filter(|it| *it != 0.0).map(Self::Number),
            Value::Bool(true) => Some(Self::True),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct PagerItemWire {
    #[serde(default)]
    identifier: Value,
    #[serde(default, deserialize_with = "lossy::optional_list")]
    display_outcomes: Option<Vec<Outcome>>,
    #[serde(default, deserialize_with = "lossy::list")]
    state_actions: Vec<StateAction>,
    #[serde(default, deserialize_with = "lossy::field")]
    display_actions: Option<Map<String, Value>>,
    #[serde(default, deserialize_with = "lossy::list")]
    automated_actions: Vec<AutomatedAction>,
    #[serde(default, deserialize_with = "lossy::list")]
    accessibility_actions: Vec<AccessibilityAction>,
    #[serde(default, deserialize_with = "lossy::field")]
    branching: PageBranchingWire,
    view: Arc<View>,
}

fn text_of(identifier: Value) -> String {
    match lossy::with_whole_numbers(identifier) {
        Value::Null => String::new(),
        Value::String(text) => text,
        other => other.to_string(),
    }
}

#[derive(Default, Deserialize)]
struct PageBranchingWire {
    #[serde(default, deserialize_with = "lossy::field")]
    next_page: NextPageWire,
}

#[derive(Default, Deserialize)]
struct NextPageWire {
    #[serde(default, deserialize_with = "lossy::list")]
    selectors: Vec<PageSelector>,
}

impl From<PagerItemWire> for PagerItem {
    fn from(wire: PagerItemWire) -> Self {
        let on_display = wire.display_outcomes.unwrap_or_else(|| {
            let actions = wire.display_actions.map(|actions| Outcome::RunActions {
                actions: ActionsPayload::new(actions),
            });
            wire.state_actions
                .into_iter()
                .map(Outcome::from)
                .chain(actions)
                .collect()
        });
        Self {
            key: PageKey::new(&wire.identifier),
            identifier: text_of(wire.identifier),
            on_display,
            automated_actions: wire.automated_actions,
            accessibility_actions: wire.accessibility_actions,
            next_page: wire.branching.next_page.selectors,
            view: wire.view,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "PageSelectorWire")]
pub struct PageSelector {
    pub when_state_matches: Option<Predicate>,
    /// Written like [`PagerItem::identifier`]. Ask [`leads_to`](Self::leads_to) for the page.
    pub page_id: String,
    key: Option<PageKey>,
}

#[derive(Deserialize)]
struct PageSelectorWire {
    #[serde(default)]
    when_state_matches: Option<Predicate>,
    #[serde(default)]
    page_id: Value,
}

impl From<PageSelectorWire> for PageSelector {
    fn from(wire: PageSelectorWire) -> Self {
        Self {
            when_state_matches: wire.when_state_matches,
            key: PageKey::new(&wire.page_id),
            page_id: text_of(wire.page_id),
        }
    }
}

impl PageSelector {
    /// Whether `page` has the identifier that this one names, of the same type.
    pub fn leads_to(&self, page: &PagerItem) -> bool {
        self.key.is_some() && self.key == page.key
    }
}

/// Runs by itself once its page has been shown for `delay` seconds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AutomatedAction {
    pub identifier: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub delay: f64,
    #[serde(default)]
    pub reporting_metadata: Option<Value>,
    #[serde(flatten, deserialize_with = "timed_outcomes")]
    pub outcomes: Outcomes,
}

/// The Web SDK reads neither of these keys of a button in an automated action.
fn timed_outcomes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Outcomes, D::Error> {
    outcomes_without(&["button_click", "state_actions"], deserializer)
}

/// Of the behavior of a gesture the Web SDK reads only `behaviors` and `actions`.
fn gesture_outcomes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Outcomes, D::Error> {
    let behavior = Value::deserialize(deserializer)?;
    let unread = ["button_click", "state_actions", "outcomes"];
    Ok(outcomes_without(&unread, behavior).unwrap_or_default())
}

pub(super) fn outcomes_without<'de, D: Deserializer<'de>>(
    unread: &[&str],
    deserializer: D,
) -> Result<Outcomes, D::Error> {
    let mut keys = Map::deserialize(deserializer)?;
    keys.retain(|key, _| !unread.contains(&key.as_str()));
    Outcomes::deserialize(Value::Object(keys)).map_err(D::Error::custom)
}

/// A command that a page or stacked image offers to assistive technology.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AccessibilityAction {
    #[serde(rename = "type")]
    pub kind: AccessibilityActionKind,
    #[serde(default)]
    pub reporting_metadata: Option<Value>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub content_description: Option<String>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub localized_content_description: Option<LocalizedText>,
    #[serde(flatten)]
    pub outcomes: Outcomes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessibilityActionKind {
    Default,
    /// The platform's "go back" command.
    Escape,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gesture {
    pub identifier: String,
    pub reporting_metadata: Option<Value>,
    pub kind: GestureKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GestureKind {
    Tap {
        location: TapLocation,
        outcomes: Vec<Outcome>,
    },
    Swipe {
        direction: SwipeDirection,
        outcomes: Vec<Outcome>,
    },
    Hold {
        press: Vec<Outcome>,
        release: Vec<Outcome>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TapLocation {
    Top,
    Bottom,
    Start,
    End,
    Left,
    Right,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwipeDirection {
    Up,
    Down,
}

impl<'de> Deserialize<'de> for Gesture {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            identifier: String,
            #[serde(default)]
            reporting_metadata: Option<Value>,
            #[serde(flatten)]
            kind: KindWire,
        }
        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum KindWire {
            Tap {
                location: TapLocation,
                #[serde(default, deserialize_with = "lossy::optional_list")]
                outcomes: Option<Vec<Outcome>>,
                #[serde(default, deserialize_with = "gesture_outcomes")]
                behavior: Outcomes,
            },
            Swipe {
                direction: SwipeDirection,
                #[serde(default, deserialize_with = "lossy::optional_list")]
                outcomes: Option<Vec<Outcome>>,
                #[serde(default, deserialize_with = "gesture_outcomes")]
                behavior: Outcomes,
            },
            Hold {
                #[serde(default, deserialize_with = "lossy::optional_list")]
                press_outcomes: Option<Vec<Outcome>>,
                #[serde(default, deserialize_with = "gesture_outcomes")]
                press_behavior: Outcomes,
                #[serde(default, deserialize_with = "lossy::optional_list")]
                release_outcomes: Option<Vec<Outcome>>,
                #[serde(default, deserialize_with = "gesture_outcomes")]
                release_behavior: Outcomes,
            },
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(Self {
            identifier: wire.identifier,
            reporting_metadata: wire.reporting_metadata,
            kind: match wire.kind {
                KindWire::Tap {
                    location,
                    outcomes,
                    behavior,
                } => GestureKind::Tap {
                    location,
                    outcomes: outcomes.unwrap_or(behavior.0),
                },
                KindWire::Swipe {
                    direction,
                    outcomes,
                    behavior,
                } => GestureKind::Swipe {
                    direction,
                    outcomes: outcomes.unwrap_or(behavior.0),
                },
                KindWire::Hold {
                    press_outcomes,
                    press_behavior,
                    release_outcomes,
                    release_behavior,
                } => GestureKind::Hold {
                    press: press_outcomes.unwrap_or(press_behavior.0),
                    release: release_outcomes.unwrap_or(release_behavior.0),
                },
            },
        })
    }
}

/// Owns the page position for the pager and indicators below it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PagerController {
    /// Empty if the layout has none.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: String,
    /// Present on pagers whose path depends on the view state.
    #[serde(default, deserialize_with = "lossy::field")]
    pub branching: Option<PagerBranching>,
    pub view: Arc<View>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct PagerBranching {
    /// The pager counts as completed when one of these matches.
    #[serde(
        default,
        rename = "pager_completions",
        deserialize_with = "lossy::list"
    )]
    pub completions: Vec<PagerCompletion>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PagerCompletion {
    #[serde(default)]
    pub when_state_matches: Option<Predicate>,
    #[serde(flatten)]
    pub outcomes: Outcomes,
}

/// One mark per page.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PagerIndicator {
    pub bindings: Bindings,
    #[serde(default, deserialize_with = "length")]
    pub spacing: f64,
    #[serde(default, deserialize_with = "lossy::list")]
    pub automated_accessibility_actions: Vec<IndicatorAnnouncement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IndicatorAnnouncement {
    /// Read out the page position after every page change.
    Announce,
}

/// Progress bars that fill while a page is shown.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StoryIndicator {
    #[serde(deserialize_with = "story_source")]
    pub source: StorySource,
    #[serde(deserialize_with = "story_style")]
    pub style: StoryStyle,
    #[serde(default, deserialize_with = "lossy::list")]
    pub automated_accessibility_actions: Vec<IndicatorAnnouncement>,
}

fn story_source<'de, D: Deserializer<'de>>(deserializer: D) -> Result<StorySource, D::Error> {
    lossy::tagged(deserializer, &["pager"], "current_page")
}

fn story_style<'de, D: Deserializer<'de>>(deserializer: D) -> Result<StoryStyle, D::Error> {
    lossy::tagged(deserializer, &[], "linear_progress")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StorySource {
    /// One segment per page.
    Pager,
    /// One segment, for the current page.
    CurrentPage,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StoryStyle {
    LinearProgress {
        #[serde(default, deserialize_with = "lossy::field")]
        direction: Direction,
        #[serde(default, deserialize_with = "lossy::field")]
        sizing: StorySizing,
        /// Points between segments. Absent means 10.
        #[serde(default, deserialize_with = "length")]
        spacing: Option<f64>,
        #[serde(default = "unpainted", deserialize_with = "or_unseen")]
        progress_color: LayoutColor,
        #[serde(default = "unpainted", deserialize_with = "or_unseen")]
        track_color: LayoutColor,
        /// Thickness of the segments of other pages, relative to the current
        /// one. Absent means 0.5.
        #[serde(default, deserialize_with = "lossy::field")]
        inactive_segment_scaler: Option<f64>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorySizing {
    #[default]
    Equal,
    /// Segments are as long as their page lasts.
    PageDuration,
}
