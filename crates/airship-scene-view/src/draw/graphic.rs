//! Shapes and icons, which are stacked and scaled to the box they are in.

use std::time::Duration;

use airship_layout::model::{Binding, CornerRadius, Icon, Shape, ShapeKind};
use airship_layout::scene::SceneState;
use airship_ui::{paint_cut, paint_shape_box};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Bounds, ContentMask, Corners, Div, Edges, ElementId,
    Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels, Styled, Window,
    canvas, div, point, px, relative, size, transparent_black,
};

use super::icon::Glyph;
use crate::style::{hsla, points};

const SPINNER_TURN: Duration = Duration::from_millis(750);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Outline {
    pub width: Pixels,
    pub color: Hsla,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Layer {
    Shape {
        kind: ShapeKind,
        fill: Option<Hsla>,
        outline: Option<Outline>,
        corners: CornerRadius,
        scale: f32,
        aspect_ratio: f32,
    },
    Glyph(Glyph),
}

pub(super) fn in_pixels(corners: CornerRadius) -> Corners<Pixels> {
    Corners {
        top_left: points(corners.top_left),
        top_right: points(corners.top_right),
        bottom_left: points(corners.bottom_left),
        bottom_right: points(corners.bottom_right),
    }
}

/// A layout can ask for any scale.
fn scale(wanted: Option<f64>) -> f32 {
    wanted.unwrap_or(1.).clamp(0., 100.) as f32
}

pub(super) fn shape(shape: &Shape, state: &SceneState) -> Layer {
    let border = shape.border.as_ref();
    let outline = border.and_then(|border| {
        let width = border.stroke_width.filter(|width| *width > 0.)?;
        Some(Outline {
            width: points(width),
            color: hsla(state.color(border.stroke_color.as_ref()?)),
        })
    });
    Layer::Shape {
        kind: shape.kind,
        fill: shape.color.as_ref().map(|color| hsla(state.color(color))),
        outline,
        corners: border.map(|border| border.corners()).unwrap_or_default(),
        scale: scale(shape.scale),
        aspect_ratio: shape.aspect_ratio.map_or(1., |ratio| ratio as f32),
    }
}

pub(super) fn glyph(icon: &Icon, state: &SceneState) -> Glyph {
    Glyph {
        icon: icon.icon,
        color: hsla(state.color(&icon.color)),
        scale: scale(icon.scale),
        is_rtl: state.environment().is_rtl(),
    }
}

/// An icon beside words is as large as they are. The Web SDK ignores its scale.
pub(super) fn floating(icon: &Icon, state: &SceneState) -> Layer {
    Layer::Glyph(Glyph {
        scale: 1.,
        ..glyph(icon, state)
    })
}

pub(super) fn binding(binding: &Binding, state: &SceneState) -> Vec<Layer> {
    let shapes = binding.shapes.iter().map(|it| shape(it, state));
    let icon = binding
        .icon
        .iter()
        .map(|icon| Layer::Glyph(glyph(icon, state)));
    shapes.chain(icon).collect()
}

/// The layers over each other, filling the parent.
pub(super) fn stack(id: impl Into<ElementId>, layers: Vec<Layer>) -> AnyElement {
    let spins = layers
        .iter()
        .any(|layer| matches!(layer, Layer::Glyph(glyph) if glyph.spins()));
    let area = div().absolute().inset_0();
    let drawn = move |turn: f32| layers.clone().into_iter().map(move |it| it.draw(turn));
    if spins {
        area.with_animation(
            id,
            Animation::new(SPINNER_TURN).repeat(),
            move |area, turn| area.children(drawn(turn)),
        )
        .into_any_element()
    } else {
        area.children(drawn(0.)).into_any_element()
    }
}

/// The largest box with these proportions in the square in the middle of `area`.
fn fit(area: Bounds<Pixels>, aspect_ratio: f32, scale: f32) -> Bounds<Pixels> {
    let side = area.size.width.min(area.size.height) * scale;
    let size = size(side * aspect_ratio.min(1.), side / aspect_ratio.max(1.));
    Bounds::centered_at(area.center(), size)
}

/// The path that the line of a shape runs along, and its corners unless it is an ellipse that is no
/// circle. The Web SDK moves it in by five eighths of the line, so that an eighth of the line stays
/// free around the shape. The fill ends on it too.
///
/// A line can be too wide for that. The sides of a rectangle then change places and its corners are
/// as round as can be, and an ellipse is a circle with the radius that is left, or not there. A
/// rectangle is not there when both sides are exactly 0. With one of them it is a [`bar`].
fn middle_of_line(
    area: Bounds<Pixels>,
    line: Pixels,
    kind: ShapeKind,
    corners: CornerRadius,
) -> Option<(Bounds<Pixels>, Option<Corners<Pixels>>)> {
    let within = area.size.map(|side| side - line * 1.25);
    let (short, long) = (
        within.width.min(within.height),
        within.width.max(within.height),
    );
    let is_too_small = short <= px(0.);
    let within = match kind {
        ShapeKind::Rectangle if is_flat(short) && is_flat(long) => return None,
        ShapeKind::Ellipse if long <= px(0.) => return None,
        ShapeKind::Ellipse if is_too_small => size(long, long),
        _ => within.map(|side| side.abs()),
    };
    let half = within.width.min(within.height) / 2.;
    let is_circle = (within.width - within.height).abs() < px(0.5);
    let corners = match kind {
        ShapeKind::Ellipse => is_circle.then(|| Corners::all(half)),
        ShapeKind::Rectangle if is_too_small => Some(Corners::all(half)),
        ShapeKind::Rectangle => Some(in_pixels(corners).map(|radius| (*radius).min(half))),
    };
    Some((Bounds::centered_at(area.center(), within), corners))
}

fn is_flat(side: Pixels) -> bool {
    side.abs() < px(0.001)
}

/// What a line draws there and back along a path that has only one side. It ends where the path
/// does.
fn bar(path: Bounds<Pixels>, line: Pixels) -> Option<Bounds<Pixels>> {
    let size = match (is_flat(path.size.width), is_flat(path.size.height)) {
        (true, false) => size(line, path.size.height),
        (false, true) => size(path.size.width, line),
        _ => return None,
    };
    Some(Bounds::centered_at(path.center(), size))
}

/// The outside of a round corner of a line. A sharp corner stays sharp.
fn outer_radius(middle: Pixels, line: Pixels) -> Pixels {
    if middle > px(0.) {
        middle + line / 2.
    } else {
        middle
    }
}

impl Layer {
    /// An element as large as the parent that starts where the layer does. In the layout that
    /// place is rounded to whole pixels, as in a browser.
    fn draw(self, turn: f32) -> Div {
        let (name, (across, down)) = match self {
            Self::Shape { .. } => ("shape", (1., 1.)),
            Self::Glyph(glyph) => ("icon", glyph.room()),
        };
        // GPUI moves an edge halfway between two pixels left or up, and a browser right or down.
        let start = |part: f32| relative((1. - part) / 2. + 2e-5);
        let paint =
            move |area, (), window: &mut Window, _: &mut App| self.paint(area, turn, window);
        div()
            .debug_selector(|| name.into())
            .absolute()
            .top(start(down))
            .left(start(across))
            .size_full()
            .child(canvas(|_, _, _| {}, paint).size_full())
    }

    fn paint(&self, area: Bounds<Pixels>, turn: f32, window: &mut Window) {
        match self {
            Self::Glyph(glyph) => glyph.paint(area, turn, window),
            // The Web SDK cuts a shape to its box. An icon can be higher than its box.
            Self::Shape {
                kind,
                fill,
                outline,
                corners,
                scale,
                aspect_ratio,
            } => window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                let line = outline.map_or(px(0.), |outline| outline.width);
                let area = fit(area, *aspect_ratio, *scale);
                if area.is_empty() {
                    return;
                }
                let Some((area, corners)) = middle_of_line(area, line, *kind, *corners) else {
                    return;
                };
                let outer = area.dilate(line / 2.);
                paint_cut(outer, window, &mut |window| {
                    let Some(corners) = corners else {
                        return ellipse(area, *fill, *outline, window);
                    };
                    let mut paint = |area, corners, fill, line, color| {
                        paint_shape_box(area, corners, fill, Edges::all(line), color, window);
                    };
                    let none = transparent_black();
                    if let Some((outline, bar)) = outline.zip(bar(area, line)) {
                        return paint(bar, Corners::default(), outline.color, px(0.), none);
                    }
                    if let Some(fill) = fill {
                        paint(area, corners, *fill, px(0.), none);
                    }
                    if let Some(outline) = outline {
                        let corners = corners.map(|radius| outer_radius(*radius, line));
                        paint(outer, corners, none, line, outline.color);
                    }
                });
            }),
        }
    }
}

/// `area` ends in the middle of the outline.
fn ellipse(
    area: Bounds<Pixels>,
    fill: Option<Hsla>,
    outline: Option<Outline>,
    window: &mut Window,
) {
    let trace = |mut path: PathBuilder| {
        let radii = point(area.size.width / 2., area.size.height / 2.);
        let left = point(area.left(), area.center().y);
        path.move_to(left);
        path.arc_to(radii, px(0.), false, true, point(area.right(), left.y));
        path.arc_to(radii, px(0.), false, true, left);
        path.close();
        path.build().ok()
    };
    if let Some(color) = fill
        && let Some(path) = trace(PathBuilder::fill())
    {
        window.paint_path(path, color);
    }
    if let Some(outline) = outline
        && let Some(path) = trace(PathBuilder::stroke(outline.width))
    {
        window.paint_path(path, outline.color);
    }
}

/// Room for a shape stack whose layout gives it no size.
pub(super) const DEFAULT_SIDE: Pixels = px(24.);

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use airship_layout::environment::Environment;
    use serde_json::json;

    use super::*;

    #[test]
    fn an_icon_beside_words_is_as_large_as_they_are_whatever_its_scale() {
        let layout = serde_json::from_value(json!({
            "version": 1,
            "presentation": { "type": "embedded", "embedded_id": "home", "default_placement": {
                "size": { "width": "100%", "height": "100%" },
            } },
            "view": { "type": "empty_view" },
        }))
        .expect("a layout");
        let state = SceneState::new(Arc::new(layout), Environment::default(), "seed");
        let drawn = |scale: f64| {
            let icon = json!({
                "type": "icon", "icon": "checkmark", "scale": scale,
                "color": { "default": { "type": "hex", "hex": "#ff0000", "alpha": 1 } },
            });
            floating(&serde_json::from_value(icon).expect("an icon"), &state)
        };

        assert_eq!(drawn(0.5), drawn(1.));
        assert_eq!(drawn(3.), drawn(1.));
    }

    fn middle(sides: (f32, f32), line: f32, kind: ShapeKind) -> Option<(f32, f32, Option<f32>)> {
        let area = Bounds::centered_at(point(px(50.), px(50.)), size(px(sides.0), px(sides.1)));
        let corners = CornerRadius {
            top_left: 8.,
            ..CornerRadius::default()
        };
        let (within, corners) = middle_of_line(area, px(line), kind, corners)?;
        assert_eq!(within.center(), area.center());
        let radius = corners.map(|corners| f32::from(corners.top_left));
        let sides = within.size.map(f32::from);
        Some((sides.width, sides.height, radius))
    }

    #[test]
    fn a_line_runs_five_eighths_of_its_width_inside_a_shape() {
        use ShapeKind::{Ellipse, Rectangle};
        assert_eq!(
            middle((80., 40.), 4., Rectangle),
            Some((75., 35., Some(8.)))
        );
        assert_eq!(
            middle((80., 40.), 0., Rectangle),
            Some((80., 40., Some(8.)))
        );
        assert_eq!(
            middle((80., 20.), 4., Rectangle),
            Some((75., 15., Some(7.5)))
        );
        assert_eq!(middle((80., 40.), 4., Ellipse), Some((75., 35., None)));
        assert_eq!(
            middle((40., 40.), 4., Ellipse),
            Some((35., 35., Some(17.5)))
        );
    }

    #[test]
    fn a_line_that_is_too_wide_for_a_shape_is_drawn_as_the_web_sdk_does() {
        use ShapeKind::{Ellipse, Rectangle};
        assert_eq!(
            middle((40., 40.), 40., Rectangle),
            Some((10., 10., Some(5.)))
        );
        assert_eq!(middle((30., 30.), 24., Rectangle), None);
        assert_eq!(middle((30.3, 30.3), 24.24, Rectangle), None);
        assert_eq!(
            middle((40., 20.), 16., Rectangle),
            Some((20., 0., Some(0.)))
        );
        assert_eq!(middle((40., 20.), 24., Ellipse), Some((10., 10., Some(5.))));
        assert_eq!(middle((40., 40.), 40., Ellipse), None);
    }

    #[test]
    fn a_line_that_leaves_one_side_of_a_shape_is_a_bar() {
        let of = |sides: (f32, f32), line: f32| {
            let path = Bounds::centered_at(point(px(50.), px(50.)), size(px(sides.0), px(sides.1)));
            let bar = bar(path, px(line))?;
            assert_eq!(bar.center(), path.center());
            Some((bar.size.width.as_f32(), bar.size.height.as_f32()))
        };
        assert_eq!(of((20., 0.), 16.), Some((20., 16.)));
        assert_eq!(of((0., 30.), 8.), Some((8., 30.)));
        assert_eq!(of((20., 10.), 16.), None);
    }

    #[test]
    fn the_radius_of_a_shape_is_the_one_of_the_middle_of_its_line() {
        assert_eq!(outer_radius(px(8.), px(4.)), px(10.));
        assert_eq!(outer_radius(px(0.), px(4.)), px(0.));
    }
}
