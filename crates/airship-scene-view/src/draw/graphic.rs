//! Shapes and icons, which are stacked and scaled to the box they are in.

use std::time::Duration;

use airship_layout::model::{Binding, CornerRadius, Icon, Shape, ShapeKind};
use airship_layout::scene::SceneState;
use gpui::{
    Animation, AnimationExt, AnyElement, BorderStyle, Bounds, Corners, ElementId, Hsla,
    IntoElement, ParentElement, PathBuilder, Pixels, Styled, Window, canvas, div, point, px, quad,
    size, transparent_black,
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
        aspect_ratio: Option<f32>,
    },
    Glyph(Glyph),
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
        aspect_ratio: shape.aspect_ratio.map(|ratio| ratio as f32),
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
    let picture = move |turn: f32| {
        let layers = layers.clone();
        canvas(
            |_, _, _| {},
            move |area, _, window, _| {
                for layer in &layers {
                    layer.paint(area, turn, window);
                }
            },
        )
        .size_full()
    };
    if spins {
        area.with_animation(
            id,
            Animation::new(SPINNER_TURN).repeat(),
            move |area, turn| area.child(picture(turn)),
        )
        .into_any_element()
    } else {
        area.child(picture(0.)).into_any_element()
    }
}

/// The largest box with these proportions in the middle of `area`.
fn fit(area: Bounds<Pixels>, aspect_ratio: Option<f32>, scale: f32) -> Bounds<Pixels> {
    let mut size = area.size;
    if let Some(ratio) = aspect_ratio.filter(|ratio| *ratio > 0.) {
        size.width = area.size.width.min(area.size.height * ratio);
        size.height = size.width / ratio;
    }
    let size = size.map(|side| side * scale);
    Bounds::centered_at(area.center(), size)
}

impl Layer {
    fn paint(&self, area: Bounds<Pixels>, turn: f32, window: &mut Window) {
        match self {
            Self::Glyph(glyph) => glyph.paint(area, turn, window),
            Self::Shape {
                kind,
                fill,
                outline,
                corners,
                scale,
                aspect_ratio,
            } => {
                let area = fit(area, *aspect_ratio, *scale);
                let short = area.size.width.min(area.size.height);
                if short <= px(0.) {
                    return;
                }
                let is_circle = (area.size.width - area.size.height).abs() < px(0.5);
                let corners = match kind {
                    ShapeKind::Ellipse if is_circle => Corners::all(short / 2.),
                    ShapeKind::Ellipse => return ellipse(area, *fill, *outline, window),
                    ShapeKind::Rectangle => Corners {
                        top_left: points(corners.top_left),
                        top_right: points(corners.top_right),
                        bottom_left: points(corners.bottom_left),
                        bottom_right: points(corners.bottom_right),
                    }
                    .clamp_radii_for_quad_size(area.size),
                };
                window.paint_quad(quad(
                    area,
                    corners,
                    fill.unwrap_or(transparent_black()),
                    outline.map_or(px(0.), |outline| outline.width),
                    outline.map_or(transparent_black(), |outline| outline.color),
                    BorderStyle::Solid,
                ));
            }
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

pub(super) fn default_size() -> gpui::Size<Pixels> {
    size(DEFAULT_SIDE, DEFAULT_SIDE)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use airship_layout::environment::Environment;
    use serde_json::json;

    use super::*;

    fn area(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(10.), px(10.)), size(px(width), px(height)))
    }

    #[test]
    fn a_shape_with_proportions_fits_inside_its_box() {
        let square = fit(area(100., 40.), Some(1.), 0.5);
        assert_eq!(
            square,
            Bounds::new(point(px(50.), px(20.)), size(px(20.), px(20.)))
        );
        let wide = fit(area(100., 100.), Some(2.), 1.);
        assert_eq!(wide.size, size(px(100.), px(50.)));
    }

    #[test]
    fn a_shape_without_proportions_fills_its_box() {
        assert_eq!(fit(area(100., 40.), None, 1.), area(100., 40.));
    }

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
