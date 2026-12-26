//! Views that arrange or scope other views, and views the host supplies.

use std::sync::Arc;

use indexmap::IndexMap;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

use super::graphic::{Background, Override};
use super::style::{Direction, HorizontalPosition, Margin, Position, Size, length, strict_length};
use super::view::View;
use crate::environment::LengthRange;
use crate::lossy;

/// Stacks its items on top of each other, back to front.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Container {
    #[serde(deserialize_with = "lossy::list")]
    pub items: Vec<ContainerItem>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub backgrounds: Vec<Background>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ContainerItem {
    #[serde(default, deserialize_with = "lossy::field")]
    pub position: Position,
    pub size: Size,
    #[serde(default, deserialize_with = "lossy::field")]
    pub margin: Margin,
    #[serde(default, deserialize_with = "lossy::field")]
    pub ignore_safe_area: bool,
    pub view: Arc<View>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LinearLayout {
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub direction: Direction,
    /// Points between two items.
    #[serde(default, deserialize_with = "length")]
    pub spacing: f64,
    /// Read the order from `SceneState::item_order`.
    #[serde(default, deserialize_with = "lossy::field")]
    pub randomize_children: bool,
    #[serde(deserialize_with = "lossy::list")]
    pub items: Vec<LinearItem>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub backgrounds: Vec<Background>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub accessibility_role: Option<LayoutRole>,
}

/// How assistive technology sees a linear layout or grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayoutRole {
    /// A list. In a linear layout the items with [`ItemRole::ListItem`] are its
    /// items, in a grid all but the header and the footer.
    ListView,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LinearItem {
    pub size: Size,
    #[serde(default, deserialize_with = "lossy::field")]
    pub margin: Margin,
    /// Placement across the direction of the layout.
    #[serde(default, deserialize_with = "lossy::field")]
    pub position: Option<Position>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub config: ItemConfig,
    #[serde(default, deserialize_with = "lossy::field")]
    pub overrides: ItemOverrides,
    #[serde(default, deserialize_with = "lossy::field")]
    pub accessibility_role: Option<ItemRole>,
    pub view: Arc<View>,
}

/// How assistive technology sees an item of a linear layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ItemRole {
    ListItem,
}

/// Placement of an item in a linear layout or grid.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ItemConfig {
    /// Items sort by this, and keep their order when it is equal. Missing
    /// counts as 0.
    #[serde(deserialize_with = "lossy::field")]
    pub order: Option<f64>,
    /// Grid only.
    #[serde(deserialize_with = "lossy::field")]
    pub column_span: Option<u32>,
    /// Grid only. The first column is 0.
    #[serde(deserialize_with = "lossy::field")]
    pub column_start: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ItemOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub config: Vec<Override<ItemConfig>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Grid {
    /// Empty if the layout has none.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: String,
    pub config: GridConfig,
    #[serde(deserialize_with = "lossy::list")]
    pub items: Vec<GridItem>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub header: Option<GridItem>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub footer: Option<GridItem>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub grid_state: GridState,
    #[serde(default, deserialize_with = "lossy::field")]
    pub randomize_children: bool,
    #[serde(default, deserialize_with = "lossy::list")]
    pub backgrounds: Vec<Background>,
    #[serde(default, rename = "view_overrides", deserialize_with = "lossy::field")]
    pub overrides: GridOverrides,
    #[serde(default, deserialize_with = "lossy::field")]
    pub accessibility_role: Option<LayoutRole>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct GridOverrides {
    #[serde(deserialize_with = "lossy::list")]
    pub config: Vec<Override<GridConfig>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GridItem {
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    #[serde(default = "full_width", deserialize_with = "size_or_full_width")]
    pub size: Size,
    #[serde(default, deserialize_with = "lossy::field")]
    pub margin: Margin,
    #[serde(default, deserialize_with = "lossy::field")]
    pub position: Position,
    #[serde(default, deserialize_with = "lossy::field")]
    pub config: ItemConfig,
    #[serde(default, deserialize_with = "lossy::field")]
    pub overrides: ItemOverrides,
    pub view: Arc<View>,
}

fn full_width() -> Size {
    Size::FULL_WIDTH
}

fn size_or_full_width<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Size, D::Error> {
    lossy::field::<D, Option<Size>>(d).map(|it| it.unwrap_or(Size::FULL_WIDTH))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GridConfig {
    #[serde(deserialize_with = "columns")]
    pub columns: GridColumns,
    #[serde(default, deserialize_with = "lossy::field")]
    pub column_spacing: GridSpacing,
    #[serde(default, deserialize_with = "lossy::field")]
    pub row_spacing: GridSpacing,
    /// Placement of each row that is not full, unless one of its items names
    /// its column.
    #[serde(default, deserialize_with = "lossy::field")]
    pub partial_row_position: Option<HorizontalPosition>,
    /// Placement of the cells, the header and the footer when they are smaller
    /// than the grid. Missing puts them at the start and at the top.
    #[serde(default, deserialize_with = "lossy::field")]
    pub content_position: Option<Position>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub cell_aspect_ratio: Option<f64>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub percent_height_basis: PercentHeightBasis,
}

/// Columns that cannot be read count as none, which puts all cells below each other. The Web SDK
/// draws them on top of each other in one row.
fn columns<'de, D: Deserializer<'de>>(deserializer: D) -> Result<GridColumns, D::Error> {
    const NONE: GridColumns = GridColumns::Fixed { count: 0 };
    let mut object = match Value::deserialize(deserializer)? {
        Value::Null => return Err(D::Error::custom("no columns")),
        Value::Object(object) => object,
        _ => return Ok(NONE),
    };
    if object.get("type").is_some_and(|it| it == "fit") {
        let width = object.get("min_width").filter(|it| !it.is_null());
        let width = width.ok_or_else(|| D::Error::missing_field("min_width"))?;
        if ColumnWidth::deserialize(width).is_err() {
            if object.get("max").and_then(Value::as_u64).is_none() {
                return Ok(NONE);
            }
            object["min_width"] = json!({ "type": "fixed", "size": 0 });
        }
    }
    Ok(serde_json::from_value(Value::Object(object)).unwrap_or(NONE))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GridColumns {
    /// One column if the count is 0.
    Fixed { count: u32 },
    /// As many columns as fit, up to `max`.
    Fit {
        #[serde(default, deserialize_with = "lossy::field")]
        max: Option<u32>,
        min_width: ColumnWidth,
        #[serde(default, deserialize_with = "lossy::field")]
        max_width: Option<ColumnWidth>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ColumnWidth {
    Fixed {
        #[serde(deserialize_with = "strict_length")]
        size: f64,
    },
    /// Multiply by the environment's text scale.
    TextScaled {
        #[serde(deserialize_with = "strict_length")]
        size: f64,
    },
}

impl ColumnWidth {
    pub fn points(self, text_scale: f64) -> f64 {
        match self {
            Self::Fixed { size } => size,
            Self::TextScaled { size } => size * text_scale,
        }
    }
}

/// The space between two columns or two rows.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GridSpacing {
    Fixed {
        #[serde(deserialize_with = "strict_length")]
        space: f64,
    },
    /// Takes up the space that the cells leave.
    Spread {
        #[serde(deserialize_with = "strict_length")]
        min_space: f64,
        #[serde(default, deserialize_with = "strict_length")]
        max_space: Option<f64>,
    },
}

impl Default for GridSpacing {
    fn default() -> Self {
        Self::Fixed { space: 0.0 }
    }
}

impl GridSpacing {
    pub fn least(self) -> f64 {
        match self {
            Self::Fixed { space } => space.max(0.0),
            Self::Spread { min_space, .. } => min_space.max(0.0),
        }
    }

    /// Infinite where nothing limits it.
    pub fn most(self) -> f64 {
        match self {
            Self::Fixed { .. } => self.least(),
            Self::Spread { max_space, .. } => {
                max_space.map_or(f64::INFINITY, |most| most.max(self.least()))
            }
        }
    }
}

/// What a percent height of a cell is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PercentHeightBasis {
    #[default]
    Row,
    TallestRow,
}

/// Named values chosen by the width of the grid. Predicates read them at
/// `$grids.current.conditions`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct GridState {
    #[serde(default, deserialize_with = "lossy::map_of_lists")]
    pub conditions: IndexMap<String, Vec<GridConditionSelector>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GridConditionSelector {
    pub width: Option<LengthRange>,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ScrollLayout {
    #[serde(default, deserialize_with = "lossy::field")]
    pub direction: Direction,
    pub view: Arc<View>,
    #[serde(default, deserialize_with = "lossy::list")]
    pub backgrounds: Vec<Background>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WebView {
    /// Empty if the layout has none.
    #[serde(default, deserialize_with = "lossy::field")]
    pub url: String,
}

/// A view that the app registers by name.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CustomView {
    pub name: String,
    #[serde(default, deserialize_with = "lossy::field")]
    pub properties: Map<String, Value>,
}

/// Shares the one state of its message with every other one there.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StateController {
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: Option<String>,
    /// What the state begins with, if this is the first controller that is built.
    #[serde(default, deserialize_with = "lossy::field")]
    pub initial_state: Map<String, Value>,
    pub view: Arc<View>,
}

/// Owns playback and sound for the videos below it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VideoController {
    /// Empty if the layout has none.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: String,
    /// Identifiers of the videos it controls. Absent means all of them.
    #[serde(default, deserialize_with = "lossy::optional_list")]
    pub video_scope: Option<Vec<String>>,
    /// Controllers with the same group share their play state.
    #[serde(default, deserialize_with = "lossy::field")]
    pub play_group: Option<VideoGroup>,
    #[serde(default, deserialize_with = "lossy::field")]
    pub mute_group: Option<VideoGroup>,
    pub view: Arc<View>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VideoGroup {
    pub identifier: String,
}

/// Shows a placeholder until its content arrives.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AsyncViewController {
    /// Empty if the layout has none.
    #[serde(default, deserialize_with = "lossy::field")]
    pub identifier: String,
    #[serde(deserialize_with = "request")]
    pub request: AsyncViewRequest,
    #[serde(default, deserialize_with = "lossy::field")]
    pub retry: RetryPolicy,
    #[serde(deserialize_with = "placeholder")]
    pub placeholder: Arc<View>,
}

/// What is no view leaves the place empty.
fn placeholder<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<View>, D::Error> {
    let value = match Value::deserialize(deserializer)? {
        value @ (Value::Null | Value::Object(_)) => value,
        _ => Value::Object(Map::new()),
    };
    Arc::deserialize(value).map_err(D::Error::custom)
}

/// Web reads a `url` whatever the `type`, and takes a false `auth` for none. What it cannot sign it
/// does not ask for.
fn request<'de, D: Deserializer<'de>>(deserializer: D) -> Result<AsyncViewRequest, D::Error> {
    let request = Value::deserialize(deserializer)?;
    if request.is_null() {
        return Err(D::Error::custom("no request"));
    }
    let auth = match &request["auth"] {
        Value::Null | Value::Bool(false) => Some(None),
        Value::String(it) if it.is_empty() => Some(None),
        Value::Number(it) if it.as_f64() == Some(0.0) => Some(None),
        auth => AsyncViewAuth::deserialize(auth).ok().map(Some),
    };
    let url = request["url"].as_str().filter(|_| auth.is_some());
    Ok(AsyncViewRequest::Content {
        url: url.unwrap_or_default().to_owned(),
        auth: auth.flatten(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AsyncViewRequest {
    Content {
        /// Empty if the layout asks for nothing that can be loaded. The placeholder stays then.
        url: String,
        #[serde(default)]
        auth: Option<AsyncViewAuth>,
    },
}

/// Which credentials the content request carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsyncViewAuth {
    App,
    Channel,
    Contact,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(default)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub initial_backoff_seconds: f64,
    pub max_backoff_seconds: f64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_backoff_seconds: 1.0,
            max_backoff_seconds: 10.0,
        }
    }
}

impl RetryPolicy {
    /// Seconds to wait before retry number `attempt`, counted from 1.
    pub fn backoff(&self, attempt: u32) -> f64 {
        let doublings = i32::try_from(attempt.saturating_sub(1)).unwrap_or(i32::MAX);
        (self.initial_backoff_seconds * 2_f64.powi(doublings)).min(self.max_backoff_seconds)
    }
}
