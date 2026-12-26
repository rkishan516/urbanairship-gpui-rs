//! Layout values as GPUI styles.

use std::f64::consts::SQRT_2;

use airship_layout::model::{
    Border, CornerRadius, Dimension, HorizontalPosition, Margin, Position, Rgba, Shadow, Size,
    VerticalPosition,
};
use airship_layout::scene::SceneState;
use gpui::{
    BoxShadow, Edges, Hsla, Overflow, Pixels, StyleRefinement, Styled, Window, point, px, relative,
};

pub(crate) fn hsla(color: Rgba) -> Hsla {
    gpui::Rgba {
        r: f32::from(color.red) / 255.,
        g: f32::from(color.green) / 255.,
        b: f32::from(color.blue) / 255.,
        a: color.alpha.clamp(0., 1.),
    }
    .into()
}

/// The longest length in Edge.
const LONGEST: f64 = 33_554_428.;

/// A larger number than the longest length can be infinite as one of GPUI's.
pub(crate) fn points(value: f64) -> Pixels {
    px(value.clamp(-LONGEST, LONGEST) as f32)
}

/// How long one side of an element is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Extent {
    Points(f32),
    /// A part of the parent, where 1 is all of it.
    Part(f32),
    /// As long as the content.
    Hug,
}

impl Extent {
    /// A percentage of a parent that hugs its own content says nothing, so it
    /// becomes [`Extent::Hug`].
    pub fn new(dimension: Dimension, is_parent_known: bool) -> Self {
        match dimension {
            Dimension::Points(value) => Self::Points(value.max(0.) as f32),
            Dimension::Percent(value) if is_parent_known => Self::Part(value.max(0.) as f32 / 100.),
            Dimension::Percent(_) | Dimension::Auto => Self::Hug,
        }
    }

    pub fn is_known(self) -> bool {
        self != Self::Hug
    }

    fn is_whole(self) -> bool {
        matches!(self, Self::Part(part) if part >= 1.)
    }

    /// The same extent for the inside of a wrapper that already has it.
    pub fn within_wrapper(self) -> Self {
        if self.is_known() {
            Self::Part(1.)
        } else {
            Self::Hug
        }
    }
}

/// What a view does when its parent runs out of room.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum Shrink {
    #[default]
    ToContent,
    /// To the room of the parent, for what hugs its content and scrolls it.
    ToRoom,
}

/// The place that a parent gives to a view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Slot {
    pub width: Extent,
    pub height: Extent,
    pub aspect_ratio: Option<f32>,
    /// The rounded corners of the parent that this view reaches into. GPUI clips
    /// to rectangles only, so children have to round themselves.
    pub corners: CornerRadius,
    pub shrink: Shrink,
    /// How high the view is, if that is known before the layout.
    pub points_high: Option<f32>,
    /// The plain colour that the view lies on, where that is known.
    pub behind: Option<Hsla>,
    /// If this is there, the width and height only say what the place of the view follows from.
    pub fill: Option<Fill>,
}

/// How a view fills the place that the layout around it gave it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Fill {
    Whole,
    /// As a block does. A whole width would count as nothing where the least one is measured.
    Block,
}

impl Slot {
    pub const FILL: Self = Self {
        width: Extent::Part(1.),
        height: Extent::Part(1.),
        aspect_ratio: None,
        corners: SQUARE,
        shrink: Shrink::ToContent,
        points_high: None,
        behind: None,
        fill: None,
    };

    pub fn new(size: Size, parent: Slot) -> Self {
        Self {
            // A width is known in the end even if the parent hugs its content.
            width: Extent::new(size.width, true),
            height: Extent::new(size.height, parent.height.is_known()),
            aspect_ratio: size.aspect_ratio.map(|ratio| ratio as f32),
            points_high: match size.height {
                Dimension::Points(height) => Some(height.max(0.) as f32),
                Dimension::Percent(part) => parent
                    .known_height()
                    .map(|height| height * part.max(0.) as f32 / 100.),
                Dimension::Auto => None,
            },
            behind: parent.behind,
            ..Self::FILL
        }
    }

    pub fn with_corners(mut self, corners: CornerRadius) -> Self {
        self.corners = corners;
        self
    }

    pub fn within_wrapper(mut self) -> Self {
        self.width = self.width.within_wrapper();
        self.height = self.height.within_wrapper();
        self.shrink = Shrink::ToContent;
        self.fill = None;
        self
    }

    pub fn known_height(self) -> Option<f32> {
        self.points_high.filter(|_| self.height.is_known())
    }

    /// This slot without what lies above and below in it.
    pub fn less_high(mut self, by: f64) -> Self {
        self.points_high = self.points_high.map(|height| (height - by as f32).max(0.));
        self
    }

    /// Rounds the corners of `parent` that a view in this slot sits in. `down`
    /// and `across` say where it is, from 0 to 1.
    pub fn in_corners_of(mut self, parent: Slot, across: f32, down: f32) -> Self {
        let is_wide = self.width.is_whole();
        let is_high = self.height.is_whole();
        self.corners = Sides {
            top: is_high || down == 0.,
            bottom: is_high || down == 1.,
            left: is_wide || across == 0.,
            right: is_wide || across == 1.,
        }
        .corners(parent.corners);
        self
    }

    pub fn is_whole_width(self) -> bool {
        self.width.is_whole()
    }

    /// Whether the content has to find out how much of the room it takes. A row of flexbox cannot,
    /// see [`one_cell`].
    pub fn fits_content(self) -> bool {
        self.fill.is_none() && !self.width.is_known()
    }

    pub fn apply<E: Styled>(self, element: E) -> E {
        if let Some(fill) = self.fill {
            let element = element.h_full().min_w_0().min_h_0();
            return match fill {
                Fill::Whole => element.w_full(),
                Fill::Block => element,
            };
        }
        let element = match self.width {
            Extent::Points(value) => element.w(px(value)),
            Extent::Part(part) => element.w(relative(part)).min_w_0(),
            Extent::Hug => element.min_w_0().max_w_full(),
        };
        let element = match self.height {
            Extent::Points(value) => element.h(px(value)),
            Extent::Part(part) => element.h(relative(part)).min_h_0(),
            Extent::Hug => element,
        };
        let element = match self.shrink {
            Shrink::ToContent => element,
            Shrink::ToRoom => element.min_h_0().max_h_full(),
        };
        match self.aspect_ratio {
            Some(ratio) if ratio > 0. => element.aspect_ratio(ratio),
            _ => element,
        }
    }
}

pub(crate) const SQUARE: CornerRadius = CornerRadius {
    top_left: 0.,
    top_right: 0.,
    bottom_left: 0.,
    bottom_right: 0.,
};

/// The sides on which a view reaches the edge of its parent.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sides {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl Sides {
    pub fn without_margin(margin: Margin, is_rtl: bool) -> Self {
        let (left, right) = left_and_right(margin, is_rtl);
        Self {
            top: margin.top <= 0.,
            bottom: margin.bottom <= 0.,
            left: left <= 0.,
            right: right <= 0.,
        }
    }

    /// The radii of the corners between two of these sides.
    pub fn corners(self, of: CornerRadius) -> CornerRadius {
        let keep = |radius, is_reached| if is_reached { radius } else { 0. };
        CornerRadius {
            top_left: keep(of.top_left, self.top && self.left),
            top_right: keep(of.top_right, self.top && self.right),
            bottom_left: keep(of.bottom_left, self.bottom && self.left),
            bottom_right: keep(of.bottom_right, self.bottom && self.right),
        }
    }
}

pub(crate) fn left_and_right(margin: Margin, is_rtl: bool) -> (f64, f64) {
    if is_rtl {
        (margin.end, margin.start)
    } else {
        (margin.start, margin.end)
    }
}

pub(crate) fn round<E: Styled>(element: E, corners: CornerRadius) -> E {
    if corners == SQUARE {
        return element;
    }
    element
        .rounded_tl(points(corners.top_left))
        .rounded_tr(points(corners.top_right))
        .rounded_bl(points(corners.bottom_left))
        .rounded_br(points(corners.bottom_right))
}

/// The corners of content inside a border of this width.
pub(crate) fn inside_border(corners: CornerRadius, width: f64) -> CornerRadius {
    let inner = |radius: f64| (radius - width).max(0.);
    CornerRadius {
        top_left: inner(corners.top_left),
        top_right: inner(corners.top_right),
        bottom_left: inner(corners.bottom_left),
        bottom_right: inner(corners.bottom_right),
    }
}

/// The least corners of a box this far inside `corners` on every side that keep it in them.
pub(crate) fn inside_corners(corners: CornerRadius, inset: f64) -> CornerRadius {
    inside_border(corners, inset * (2. + SQRT_2))
}

/// The rounder one of each corner.
pub(crate) fn rounder(one: CornerRadius, other: CornerRadius) -> CornerRadius {
    CornerRadius {
        top_left: one.top_left.max(other.top_left),
        top_right: one.top_right.max(other.top_right),
        bottom_left: one.bottom_left.max(other.bottom_left),
        bottom_right: one.bottom_right.max(other.bottom_right),
    }
}

pub(crate) fn pad<E: Styled>(element: E, margin: Margin, is_rtl: bool) -> E {
    let (left, right) = left_and_right(margin, is_rtl);
    element
        .pt(points(margin.top.max(0.)))
        .pb(points(margin.bottom.max(0.)))
        .pl(points(left.max(0.)))
        .pr(points(right.max(0.)))
}

/// The room that `margin` keeps clear at each side.
pub(crate) fn edges(margin: Margin, is_rtl: bool) -> Edges<Pixels> {
    let (left, right) = left_and_right(margin, is_rtl);
    Edges {
        top: points(margin.top.max(0.)),
        right: points(right.max(0.)),
        bottom: points(margin.bottom.max(0.)),
        left: points(left.max(0.)),
    }
}

/// The part of `margin` in which the views behind still take presses. As on the web, a margin
/// belongs to the view along the axes on which its size is a part of the parent.
pub(crate) fn open_edges(size: Size, margin: Margin, is_rtl: bool) -> Edges<Pixels> {
    let (left, right) = left_and_right(margin, is_rtl);
    let open = |dimension, margin: f64| match dimension {
        Dimension::Percent(_) => px(0.),
        Dimension::Points(_) | Dimension::Auto => points(margin.max(0.)),
    };
    Edges {
        top: open(size.height, margin.top),
        bottom: open(size.height, margin.bottom),
        left: open(size.width, left),
        right: open(size.width, right),
    }
}

/// These edges of a view with its margin, counted from the view without it.
pub(crate) fn less(edges: Edges<Pixels>, margin: Margin, is_rtl: bool) -> Edges<Pixels> {
    let (left, right) = left_and_right(margin, is_rtl);
    Edges {
        top: edges.top - points(margin.top.max(0.)),
        bottom: edges.bottom - points(margin.bottom.max(0.)),
        left: edges.left - points(left.max(0.)),
        right: edges.right - points(right.max(0.)),
    }
}

/// Where along the window's horizontal axis, from 0 at the left to 1.
pub(crate) fn across(position: HorizontalPosition, is_rtl: bool) -> f32 {
    match (position, is_rtl) {
        (HorizontalPosition::Center, _) => 0.5,
        (HorizontalPosition::Start, false) | (HorizontalPosition::End, true) => 0.,
        (HorizontalPosition::End, false) | (HorizontalPosition::Start, true) => 1.,
    }
}

pub(crate) fn down(position: VerticalPosition) -> f32 {
    match position {
        VerticalPosition::Top => 0.,
        VerticalPosition::Center => 0.5,
        VerticalPosition::Bottom => 1.,
    }
}

/// Places the children of a row.
pub(crate) fn place<E: Styled>(row: E, position: Position, is_rtl: bool) -> E {
    let row = match across(position.horizontal, is_rtl) {
        0. => row.justify_start(),
        1. => row.justify_end(),
        _ => row.justify_center(),
    };
    match position.vertical {
        VerticalPosition::Top => row.items_start(),
        VerticalPosition::Center => row.items_center(),
        VerticalPosition::Bottom => row.items_end(),
    }
}

/// Makes the edges of a box over the window, and of all that is in it, round as in a browser.
///
/// An edge halfway between two pixels of the screen goes right or down in a browser, and left
/// or up in GPUI. This moves the box by 1/256 of a pixel, which takes no other edge along: the
/// smallest length in a browser is 1/64. It is a percentage, because GPUI rounds a length to
/// whole pixels before the layout.
pub(crate) fn round_half_up<E: Styled>(panel: E, window: &Window) -> E {
    let width = f32::from(window.viewport_size().width).max(1.) * window.scale_factor();
    let part = 1. / 256. / width;
    panel
        .ml(relative(part))
        .mr(relative(-part))
        .mt(relative(part))
        .mb(relative(-part))
}

/// A grid of one cell that is as wide as its content and no wider than the room. A row of flexbox
/// takes the width of its content whatever the room is, so one of free width goes into such a
/// cell.
pub(crate) fn one_cell() -> StyleRefinement {
    let grid = StyleRefinement::default().grid();
    grid.grid_cols_max_content(1).grid_rows(1)
}

/// Cuts what does not fit. The view still takes the room that its content needs.
pub(crate) fn clip(mut layout: StyleRefinement) -> StyleRefinement {
    layout.overflow.x = Some(Overflow::Clip);
    layout.overflow.y = Some(Overflow::Clip);
    layout
}

/// Draws the line of `border`. One that names no colour is black, as in the Web SDK.
pub(crate) fn outline<E: Styled>(element: E, border: &Border, state: &SceneState) -> E {
    let width = border.stroke_width.unwrap_or(0.);
    if width <= 0. {
        return element;
    }
    let color = border.stroke_color.as_ref();
    element
        .border(points(width))
        .border_color(color.map_or(gpui::black(), |it| hsla(state.color(it))))
}

pub(crate) fn shadow(shadow: &Shadow, state: &SceneState) -> Option<BoxShadow> {
    let shadow = shadow.resolve(state.environment())?;
    Some(BoxShadow {
        color: hsla(state.color(&shadow.color)),
        offset: point(points(shadow.offset_x), points(shadow.offset_y)),
        // GPUI blurs with this as the standard deviation, which is half of what
        // a layout states, as CSS does.
        blur_radius: points(shadow.blur_radius.max(0.) / 2.),
        spread_radius: points(shadow.radius),
        inset: false,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use airship_layout::environment::Environment;
    use airship_layout::model::AirshipLayout;
    use serde_json::json;

    use super::*;

    /// A layout states a blur as CSS does, as twice the standard deviation.
    /// GPUI blurs with its blur radius as the standard deviation: a blur of 40
    /// came out at 39.6 points in a window, where a browser draws 20.7.
    #[test]
    fn a_shadow_is_as_soft_as_css_makes_it() {
        let black = json!({ "default": { "type": "hex", "hex": "#000000", "alpha": 1 } });
        let layout: AirshipLayout = serde_json::from_value(json!({
            "version": 1,
            "presentation": { "type": "embedded", "embedded_id": "home", "default_placement": {
                "size": { "width": "100%", "height": "100%" },
            } },
            "view": { "type": "empty_view" },
        }))
        .expect("a layout");
        let state = SceneState::new(Arc::new(layout), Environment::default(), "seed");
        let stated: Shadow = serde_json::from_value(json!({ "selectors": [{ "shadow": {
            "box_shadow": {
                "color": black, "radius": 3, "blur_radius": 40, "offset_x": 1, "offset_y": 2,
            },
        } }] }))
        .expect("a shadow");

        let drawn = shadow(&stated, &state).expect("a shadow for the web");

        assert_eq!(drawn.blur_radius, px(20.));
        assert_eq!(drawn.spread_radius, px(3.));
        assert_eq!(drawn.offset, point(px(1.), px(2.)));
    }
}
