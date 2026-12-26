//! Icons, shapes, images and backgrounds.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::color::{LayoutColor, or_rgb, or_unpainted, unpainted};
use super::style::{Border, Position, TextAppearance};
use crate::environment::{Condition, Environment};
use crate::lossy;
use crate::predicate::Predicate;

/// A value that replaces a view property while its predicate matches.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(bound = "T: serde::de::DeserializeOwned")]
pub struct Override<T> {
    #[serde(default)]
    pub when_state_matches: Option<Predicate>,
    /// Absent means "go back to the default".
    #[serde(default)]
    pub value: Option<T>,
}

macro_rules! icon_names {
    ($($variant:ident = $wire:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
        pub enum IconName {
            $(#[serde(rename = $wire)] $variant,)+
        }

        impl IconName {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
        }
    };
}

icon_names! {
    Close = "close",
    Checkmark = "checkmark",
    ForwardArrow = "forward_arrow",
    BackArrow = "back_arrow",
    ExclamationmarkCircleFill = "exclamationmark_circle_fill",
    ProgressSpinner = "progress_spinner",
    Asterisk = "asterisk",
    AsteriskCircleFill = "asterisk_circle_fill",
    Star = "star",
    StarFill = "star_fill",
    Heart = "heart",
    HeartFill = "heart_fill",
    Play = "play",
    Pause = "pause",
    Mute = "mute",
    Unmute = "unmute",
    ChevronForward = "chevron_forward",
    ChevronBackward = "chevron_backward",
    InfoCircle = "info_circle",
    Exclamationmark = "exclamationmark",
    WarningTriangle = "warning_triangle",
    QuestionmarkCircle = "questionmark_circle",
    Bell = "bell",
    LocationPin = "location_pin",
    Camera = "camera",
    Microphone = "microphone",
    Mail = "mail",
    Lock = "lock",
    Plus = "plus",
    Minus = "minus",
    Ellipsis = "ellipsis",
    ExternalLink = "external_link",
    Share = "share",
    Download = "download",
    ShoppingCart = "shopping_cart",
    Tag = "tag",
    Gift = "gift",
    Clock = "clock",
    Timer = "timer",
    Calendar = "calendar",
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Icon {
    pub icon: IconName,
    #[serde(default = "unpainted", deserialize_with = "or_unpainted")]
    pub color: LayoutColor,
    /// Relative to the space the icon is given.
    #[serde(default, deserialize_with = "lossy::field")]
    pub scale: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Shape {
    #[serde(rename = "type")]
    pub kind: ShapeKind,
    #[serde(default, deserialize_with = "outline")]
    pub border: Option<Border>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub scale: Option<f64>,
    #[serde(default, deserialize_with = "or_rgb::<_, 0>")]
    pub color: Option<LayoutColor>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub aspect_ratio: Option<f64>,
}

/// Unlike the border of a view, an outline is not black if its colour is unknown. It is not drawn.
fn outline<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Border>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let stroke_color = LayoutColor::deserialize(&value["stroke_color"]).ok();
    let border = Option::<Border>::deserialize(value).unwrap_or_default();
    Ok(border.map(|border| Border {
        stroke_color,
        ..border
    }))
}

/// What a selectable control draws in one state: shapes from back to front,
/// then the icon or text.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Binding {
    #[serde(deserialize_with = "lossy::list")]
    pub shapes: Vec<Shape>,
    #[serde(deserialize_with = "lossy::field")]
    pub icon: Option<Icon>,
    #[serde(deserialize_with = "lossy::field")]
    pub text_appearance: Option<TextAppearance>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Bindings {
    #[serde(deserialize_with = "lossy::field")]
    pub selected: Binding,
    #[serde(deserialize_with = "lossy::field")]
    pub unselected: Binding,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToggleStyle {
    Switch {
        #[serde(deserialize_with = "switch_colors")]
        toggle_colors: SwitchColors,
    },
    Checkbox {
        bindings: Box<Bindings>,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SwitchColors {
    /// The Web SDK shows a switch with an `on` that is no colour, and fails when it is turned on.
    #[serde(default = "unpainted", deserialize_with = "or_nothing")]
    pub on: LayoutColor,
    #[serde(default = "unpainted", deserialize_with = "or_unpainted")]
    pub off: LayoutColor,
}

fn or_nothing<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LayoutColor, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(or_unpainted(value).unwrap_or_else(|_| unpainted()))
}

/// What is no object has no colours. Only a switch without any value is an error.
fn switch_colors<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SwitchColors, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if value.is_null() || value.is_object() {
        return SwitchColors::deserialize(value).map_err(D::Error::custom);
    }
    Ok(SwitchColors {
        on: unpainted(),
        off: unpainted(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFit {
    #[default]
    CenterInside,
    CenterCrop,
    /// Crops around the given `position`.
    FitCrop,
    /// Natural size, centred.
    Center,
    /// Pulled over the whole box, without keeping the proportions. The Web SDK does it with a
    /// picture whose fit it does not know. No layout can ask for it by a name.
    #[serde(skip)]
    Stretch,
}

/// Decodes the fit of a picture that names one, be it a wrong one.
pub(super) fn stated_fit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<MediaFit, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(MediaFit::deserialize(value).unwrap_or(MediaFit::Stretch))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Image,
    Video,
    Youtube,
    Vimeo,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UrlSelector {
    #[serde(flatten)]
    pub condition: Condition,
    pub url: String,
}

/// Picks the URL for an environment.
pub fn resolve_url<'a>(
    url: &'a str,
    selectors: &'a [UrlSelector],
    environment: &Environment,
) -> &'a str {
    selectors
        .iter()
        .find(|it| it.condition.matches(environment))
        .map_or(url, |it| it.url.as_str())
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VideoOptions {
    #[serde(deserialize_with = "lossy::field")]
    pub aspect_ratio: Option<f64>,
    #[serde(deserialize_with = "lossy::field")]
    pub show_controls: Option<bool>,
    #[serde(deserialize_with = "lossy::field")]
    pub autoplay: Option<bool>,
    #[serde(deserialize_with = "lossy::field")]
    pub muted: Option<bool>,
    #[serde(rename = "loop", deserialize_with = "lossy::field")]
    pub loops: Option<bool>,
    /// Go back to the start when the video leaves the screen.
    #[serde(deserialize_with = "lossy::field")]
    pub auto_reset_position: Option<bool>,
}

/// The image of a button.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ButtonImage {
    Url(ImageUrl),
    Icon(Icon),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ImageUrl {
    pub url: String,
    #[serde(default, deserialize_with = "lossy::list")]
    pub url_selectors: Vec<UrlSelector>,
    #[serde(default, deserialize_with = "stated_fit")]
    pub media_fit: MediaFit,
    #[serde(default, deserialize_with = "lossy::field")]
    pub position: Option<Position>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub scale: Option<f64>,
}

/// One layer of a stacked image, back to front.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StackItem {
    ImageUrl(ImageUrl),
    Icon { icon: Icon },
    Shape { shape: Shape },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
}

/// One background layer. Later layers draw over earlier ones, and all of them
/// draw over `background_color`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Background {
    #[serde(flatten)]
    pub fill: BackgroundFill,
    #[serde(default, deserialize_with = "lossy::field")]
    pub blend_mode: BlendMode,
    #[serde(default, deserialize_with = "lossy::field")]
    pub opacity: Option<f32>,
    /// Only on pagers and scroll layouts.
    #[serde(default, deserialize_with = "lossy::field")]
    pub parallax: Option<Parallax>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Parallax {
    /// 0 stays still, 1 moves with the content.
    pub factor: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackgroundFill {
    Color { color: LayoutColor },
    Gradient { gradient: Gradient },
    Media(Box<BackgroundMedia>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientStyle {
    #[default]
    Linear,
    Radial,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Gradient {
    #[serde(default, deserialize_with = "lossy::field")]
    pub style: GradientStyle,
    /// Degrees, clockwise from "towards the top". Read it with [`Self::angle`].
    #[serde(default, rename = "angle", deserialize_with = "lossy::field")]
    pub stated_angle: Option<f64>,
    #[serde(deserialize_with = "stops")]
    pub stops: Vec<GradientStop>,
}

/// A browser does not draw a gradient at all if it does not know one of its colours.
fn stops<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<GradientStop>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let mut stops = value.as_array().into_iter().flatten();
    if stops.any(|it| !it["color"].is_null() && LayoutColor::deserialize(&it["color"]).is_err()) {
        return Err(D::Error::custom("a stop with an unknown colour"));
    }
    lossy::list(value).map_err(D::Error::custom)
}

impl Gradient {
    pub fn angle(&self) -> f64 {
        self.stated_angle.unwrap_or(180.0)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GradientStop {
    pub color: LayoutColor,
    /// 0.0 to 1.0.
    pub position: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BackgroundMedia {
    pub url: String,
    #[serde(default, deserialize_with = "lossy::list")]
    pub url_selectors: Vec<UrlSelector>,
    pub media_type: MediaType,
    #[serde(default, deserialize_with = "stated_fit")]
    pub media_fit: MediaFit,
    #[serde(default, deserialize_with = "lossy::field")]
    pub position: Option<Position>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub video: Option<VideoOptions>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub view_overrides: UrlOverrides,
}

/// Overrides of a media URL.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct UrlOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub url: Vec<Override<String>>,
    #[serde(deserialize_with = "lossy::list")]
    pub url_selectors: Vec<Override<Vec<UrlSelector>>>,
}
