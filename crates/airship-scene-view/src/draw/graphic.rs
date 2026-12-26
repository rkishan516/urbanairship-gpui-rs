//! Shapes and icons, which are stacked and scaled to the box they are in.

use std::time::Duration;

use airship_layout::model::{Binding, CornerRadius, Icon, Shape, ShapeKind};
use airship_layout::scene::SceneState;
use airship_ui::{paint_box, paint_cut};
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
                let area = fit(area, *aspect_ratio, *scale);
                let short = area.size.width.min(area.size.height);
                if short <= px(0.) {
                    return;
                }
                let is_circle = (area.size.width - area.size.height).abs() < px(0.5);
                let corners = match kind {
                    ShapeKind::Ellipse if is_circle => Some(Corners::all(short / 2.)),
                    ShapeKind::Ellipse => None,
                    ShapeKind::Rectangle => Some(in_pixels(*corners)),
                };
                paint_cut(area, window, &mut |window| {
                    let Some(corners) = corners else {
                        return ellipse(area, *fill, *outline, window);
                    };
                    paint_box(
                        area,
                        corners,
                        fill.unwrap_or(transparent_black()),
                        Edges::all(outline.map_or(px(0.), |outline| outline.width)),
                        outline.map_or(transparent_black(), |outline| outline.color),
                        window,
                    );
                });
            }),
        }
    }
}

fn ellipse(
    area: Bounds<Pixels>,
    fill: Option<Hsla>,
    outline: Option<Outline>,
    window: &mut Window,
) {
    let trace = |mut path: PathBuilder, inset: Pixels| {
        let area = area.inset(inset);
        let radii = point(area.size.width / 2., area.size.height / 2.);
        let left = point(area.left(), area.center().y);
        path.move_to(left);
        path.arc_to(radii, px(0.), false, true, point(area.right(), left.y));
        path.arc_to(radii, px(0.), false, true, left);
        path.close();
        path.build().ok()
    };
    if let Some(color) = fill
        && let Some(path) = trace(PathBuilder::fill(), px(0.))
    {
        window.paint_path(path, color);
    }
    if let Some(outline) = outline
        && let Some(path) = trace(PathBuilder::stroke(outline.width), outline.width / 2.)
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
}
