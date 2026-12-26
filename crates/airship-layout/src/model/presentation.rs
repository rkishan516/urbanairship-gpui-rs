//! Where and how a layout is placed in the window.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::color::LayoutColor;
use super::style::{
    Border, ConstrainedSize, HorizontalPosition, Margin, Position, Shadow, VerticalPosition,
};
use crate::environment::{Condition, Environment, Orientation};
use crate::lossy;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Presentation {
    Banner(Banner),
    Modal(Modal),
    Embedded(Embedded),
}

/// Slides in at the top or bottom of the window without blocking it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Banner {
    /// Seconds until the banner goes away by itself. Absent keeps it.
    #[serde(flatten, deserialize_with = "duration")]
    pub duration_seconds: Option<f64>,
    #[serde(flatten)]
    pub placements: Placements<BannerPlacement>,
}

/// Older layouts count in milliseconds. The seconds win where both are given.
/// No time at all is not a duration, because nobody could see the banner.
fn duration<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    #[derive(Deserialize)]
    struct Wire {
        #[serde(default, deserialize_with = "lossy::field")]
        duration_seconds: Option<f64>,
        #[serde(default, deserialize_with = "lossy::field")]
        duration_milliseconds: Option<f64>,
    }
    let wire = Wire::deserialize(d)?;
    let is_some_time = |seconds: &f64| *seconds > 0.;
    let from_older = || Some(wire.duration_milliseconds? / 1000.).filter(is_some_time);
    Ok(wire
        .duration_seconds
        .filter(is_some_time)
        .or_else(from_older))
}

/// Covers the window with a shade.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Modal {
    #[serde(default, deserialize_with = "lossy::field")]
    pub dismiss_on_touch_outside: bool,
    #[serde(default, deserialize_with = "lossy::field")]
    pub device: Device,
    #[serde(flatten)]
    pub placements: Placements<ModalPlacement>,
}

/// Fills a slot that the app reserves under `embedded_id`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Embedded {
    pub embedded_id: String,
    #[serde(flatten)]
    pub placements: Placements<EmbeddedPlacement>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(bound = "P: serde::de::DeserializeOwned")]
pub struct Placements<P> {
    #[serde(rename = "default_placement")]
    pub default: P,
    #[serde(
        default,
        rename = "placement_selectors",
        deserialize_with = "lossy::list"
    )]
    pub selectors: Vec<PlacementSelector<P>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PlacementSelector<P> {
    #[serde(flatten)]
    pub condition: Condition,
    pub placement: P,
}

impl<P> Placements<P> {
    /// The placement of the first selector that matches, or the default.
    pub fn resolve(&self, environment: &Environment) -> &P {
        self.selectors
            .iter()
            .find(|it| it.condition.matches(environment))
            .map_or(&self.default, |it| &it.placement)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BannerPlacement {
    #[serde(default, deserialize_with = "lossy::field")]
    pub margin: Margin,
    #[serde(deserialize_with = "stated_size")]
    pub size: ConstrainedSize,
    /// Its vertical part says which edge of the window the banner belongs to.
    #[serde(deserialize_with = "place_of_banner")]
    pub position: Position,
    #[serde(default, deserialize_with = "lossy::field")]
    pub ignore_safe_area: bool,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border: Border,
    #[serde(default, deserialize_with = "lossy::field")]
    pub background_color: Option<LayoutColor>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub shadow: Option<Shadow>,
    /// Absent slides in from the edge and back.
    #[serde(default, deserialize_with = "lossy::field")]
    pub transition: Option<Transition>,
    #[serde(default = "yes", deserialize_with = "bool_or_yes")]
    pub swipe_to_dismiss: bool,
}

/// The Web SDK shows nothing of a scene whose placement has no size at all.
fn stated_size<'de, D: Deserializer<'de>>(d: D) -> Result<ConstrainedSize, D::Error> {
    let value = Value::deserialize(d)?;
    if value.is_null() {
        return Err(D::Error::custom("no size"));
    }
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// A banner without a position is an error. It is at the top and at the start where its position
/// does not say otherwise.
fn place_of_banner<'de, D: Deserializer<'de>>(d: D) -> Result<Position, D::Error> {
    let value = Value::deserialize(d)?;
    if value.is_null() {
        return Err(D::Error::custom("no position"));
    }
    Ok(Position {
        horizontal: word(&value["horizontal"], HorizontalPosition::Start),
        vertical: word(&value["vertical"], VerticalPosition::Top),
    })
}

/// A modal is in the centre where it has no position, and at the top or at the start where the
/// word for it is unknown.
fn place_of_modal<'de, D: Deserializer<'de>>(d: D) -> Result<Position, D::Error> {
    let value = Value::deserialize(d)?;
    let horizontal = word(&value["horizontal"], Some(HorizontalPosition::Start));
    let vertical = word(&value["vertical"], Some(VerticalPosition::Top));
    Ok(Position {
        horizontal: horizontal.unwrap_or_default(),
        vertical: vertical.unwrap_or_default(),
    })
}

fn word<'a, T: Deserialize<'a>>(value: &'a Value, otherwise: T) -> T {
    T::deserialize(value).unwrap_or(otherwise)
}

fn yes() -> bool {
    true
}

fn bool_or_yes<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    lossy::field::<D, Option<bool>>(d).map(|it| it.unwrap_or(true))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModalPlacement {
    #[serde(default, deserialize_with = "lossy::field")]
    pub margin: Margin,
    #[serde(deserialize_with = "stated_size")]
    pub size: ConstrainedSize,
    /// Centred by default.
    #[serde(default, deserialize_with = "place_of_modal")]
    pub position: Position,
    /// Drawn over the window, below the layout.
    #[serde(default, deserialize_with = "lossy::field")]
    pub shade_color: Option<LayoutColor>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub ignore_safe_area: bool,
    #[serde(default, deserialize_with = "lossy::field")]
    pub device: Device,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border: Border,
    #[serde(default, deserialize_with = "lossy::field")]
    pub background_color: Option<LayoutColor>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub shadow: Option<Shadow>,
    /// Absent fades.
    #[serde(default, deserialize_with = "lossy::field")]
    pub transition: Option<Transition>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub web: WebPlacement,
}

/// What a placement says to the web platform alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct WebPlacement {
    /// Shows the modal without a shade, and leaves the app around it usable.
    #[serde(default, deserialize_with = "lossy::field")]
    pub ignore_shade: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EmbeddedPlacement {
    #[serde(default, deserialize_with = "lossy::field")]
    pub margin: Margin,
    #[serde(deserialize_with = "stated_size")]
    pub size: ConstrainedSize,
    #[serde(default, deserialize_with = "lossy::field")]
    pub border: Border,
    #[serde(default, deserialize_with = "lossy::field")]
    pub background_color: Option<LayoutColor>,
    /// The Web SDK ignores it, and shows and hides an embedded scene at once.
    #[serde(default, deserialize_with = "lossy::field")]
    pub transition: Option<Transition>,
}

/// Mobile only. A desktop window has no orientation to lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct Device {
    #[serde(default, deserialize_with = "lossy::field")]
    pub lock_orientation: Option<Orientation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Transition {
    /// Absent comes as if there were no transition at all.
    #[serde(default, rename = "in", deserialize_with = "lossy::field")]
    pub enter: Option<TransitionEffect>,
    #[serde(default, rename = "out", deserialize_with = "lossy::field")]
    pub exit: Option<TransitionEffect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct TransitionEffect {
    #[serde(default, deserialize_with = "lossy::field")]
    pub duration_milliseconds: Option<u64>,
    #[serde(flatten)]
    pub motion: Motion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Motion {
    Fade,
    /// Banners leave out the edge, because they use the one they sit at.
    Slide {
        #[serde(default)]
        edge: Option<Position>,
    },
    /// Grows out of a corner of the window, or shrinks into it.
    Explode {
        corner: Position,
    },
}
