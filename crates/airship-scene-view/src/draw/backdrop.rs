//! The layers behind the content of a view.

use airship_layout::model::{
    Background, BackgroundFill, BlendMode, Gradient, MediaType, NodeId, Rgba,
};
use airship_ui::round_clip;
use gpui::{AnyElement, Context, Div, Pixels, Window, canvas, div, prelude::*, px};

use super::blend;
use super::gradient::Ramp;
use super::image::Picture;
use crate::paint_order::{Mark, mark_of};
use crate::scene_view::SceneView;
use crate::style::{self, SQUARE, Slot};

/// Where the images of a backdrop count from, among the images of its view.
const FIRST_IMAGE: usize = 1000;

/// Which way the content of a view goes from where it starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Way {
    Down,
    Right,
    Left,
}

/// How far the content of a view has gone, for the layers that go along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Travel {
    pub way: Way,
    /// How far the content is from where it starts.
    pub gone: Pixels,
    /// How far it can get.
    pub range: Pixels,
}

/// How far a layer lies from the start and from the end of its view.
type Reach = (Pixels, Pixels);

const WITHIN: Reach = (px(0.), px(0.));

impl Travel {
    /// Where a layer that takes `factor` of the way lies. Both distances are
    /// zero or less, because the layer is longer than the view by all that it
    /// will ever move.
    fn reach(self, factor: f32) -> Reach {
        if !factor.is_finite() {
            return WITHIN;
        }
        let at_end = -factor * f32::from(self.range);
        let (before, after) = (at_end.max(0.), (-at_end).max(0.));
        let moved = (-factor * f32::from(self.gone)).clamp(-after, before);
        (px(moved - before), px(-after - moved))
    }
}

/// Whether a layer goes along with the content of its view.
pub(super) fn moves(backgrounds: &[Background]) -> bool {
    let goes = |it: &Background| it.parallax.is_some_and(|it| it.factor != 0.);
    backgrounds.iter().any(goes)
}

/// Draws the view once more when `is_stale` says so after the layout. The
/// layers are drawn for what the view measured the last time.
pub(super) fn draw_again_if(is_stale: impl Fn() -> bool + 'static) -> AnyElement {
    let check = move |_, window: &mut Window, _: &mut gpui::App| {
        if is_stale() {
            window.request_animation_frame();
        }
    };
    canvas(check, |_, _, _, _| {})
        .absolute()
        .size_0()
        .into_any_element()
}

fn is_drawn(background: &Background) -> bool {
    // A video in the background is decoration, so it is left out.
    !matches!(&background.fill, BackgroundFill::Media(media) if media.media_type != MediaType::Image)
}

fn opacity(background: &Background) -> f32 {
    background.opacity.unwrap_or(1.).clamp(0., 1.)
}

/// How many of the layers make one picture together: all up to the last one
/// with a blend mode. The first layer has nothing below it to mix with.
fn mixing(drawn: &[(usize, &Background)]) -> usize {
    let mixes = |(_, it): &(usize, &Background)| it.blend_mode != BlendMode::Normal;
    let last = drawn.iter().skip(1).rposition(mixes);
    last.map_or(0, |last| last + 2)
}

fn area(way: Way, (start, end): Reach) -> Div {
    let area = div().absolute();
    match way {
        Way::Down => area.left_0().right_0().top(start).bottom(end),
        Way::Right => area.top_0().bottom_0().left(start).right(end),
        Way::Left => area.top_0().bottom_0().right(start).left(end),
    }
}

impl SceneView {
    /// Elements that fill the frame of `node`, to go before its content.
    pub(super) fn draw_backdrops(
        &mut self,
        node: NodeId,
        backgrounds: &[Background],
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.draw_backdrops_along(node, backgrounds, slot, None, cx)
    }

    /// The same for a view whose content moves, where a layer can go along.
    pub(super) fn draw_backdrops_along(
        &mut self,
        node: NodeId,
        backgrounds: &[Background],
        slot: Slot,
        travel: Option<Travel>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let drawn: Vec<_> = backgrounds.iter().enumerate().collect();
        let drawn: Vec<_> = drawn.into_iter().filter(|it| is_drawn(it.1)).collect();
        let (mixed, plain) = drawn.split_at(mixing(&drawn));
        let mut layers = Vec::new();
        let mark = if drawn.iter().any(|(_, it)| self.is_opaque(it)) {
            Some(Mark::Cover)
        } else {
            self.mix_colors(&drawn).and_then(mark_of)
        };
        layers.extend(mark.and_then(|mark| self.cover_marker(mark, slot.corners, 0.)));
        let plain = match self.mix_colors(mixed) {
            Some(color) => {
                let layer = style::round(area(Way::Down, WITHIN), slot.corners);
                layers.push(round_clip(layer.bg(style::hsla(color))).into_any_element());
                plain
            }
            None => &drawn,
        };
        for &(index, background) in plain {
            let (way, reach) = match (travel, background.parallax) {
                (Some(travel), Some(parallax)) => {
                    (travel.way, travel.reach(parallax.factor as f32))
                }
                _ => (Way::Down, WITHIN),
            };
            // The corners of a longer layer are outside of the view, whose own
            // round corners cut it.
            let corners = if reach == WITHIN {
                slot.corners
            } else {
                SQUARE
            };
            let layer = style::round(area(way, reach), corners);
            let layer = match &background.fill {
                BackgroundFill::Color { color } => layer.bg(style::hsla(self.state.color(color))),
                BackgroundFill::Gradient { gradient } => {
                    layer.child(self.draw_gradient((node, index), gradient))
                }
                BackgroundFill::Media(media) => {
                    let url = self.state.background_url(node, media).to_owned();
                    let picture = Picture::new(url, media.media_fit, media.position, self.is_rtl());
                    let picture = picture.filling(corners);
                    layer.child(self.draw_picture((node, FIRST_IMAGE + index), picture, cx))
                }
            };
            layers.push(round_clip(layer.opacity(opacity(background))).into_any_element());
        }
        layers
    }

    /// Whether nothing under `background` shows through it, as far as the layout says.
    fn is_opaque(&self, background: &Background) -> bool {
        let is_opaque = |color| self.state.color(color).alpha >= 1.;
        opacity(background) >= 1.
            && match &background.fill {
                BackgroundFill::Color { color } => is_opaque(color),
                BackgroundFill::Gradient { gradient } => {
                    gradient.stops.iter().all(|stop| is_opaque(&stop.color))
                }
                BackgroundFill::Media(_) => true,
            }
    }

    /// The one colour that layers of plain colours make together. A colour
    /// looks the same wherever its layer has moved to.
    fn mix_colors(&self, mixed: &[(usize, &Background)]) -> Option<Rgba> {
        let mut below = blend::CLEAR;
        for (_, layer) in mixed {
            let BackgroundFill::Color { color } = &layer.fill else {
                return None;
            };
            let above = blend::paint(self.state.color(color), opacity(layer));
            below = blend::over(layer.blend_mode)(below, above);
        }
        (!mixed.is_empty()).then(|| blend::color(below))
    }

    fn draw_gradient(&mut self, key: (NodeId, usize), gradient: &Gradient) -> AnyElement {
        let ramp = self.ramp(gradient);
        self.composites.entry(key).or_default().draw(ramp)
    }

    fn ramp(&self, gradient: &Gradient) -> Ramp {
        let stops = gradient.stops.iter().map(|stop| {
            let color = blend::paint(self.state.color(&stop.color), 1.);
            (color, stop.position as f32)
        });
        Ramp::new(gradient.style, gradient.angle(), stops)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Content that has gone `gone` of the 400 points it can go.
    fn reach(gone: f32, factor: f32) -> (f32, f32) {
        let travel = Travel {
            way: Way::Down,
            gone: px(gone),
            range: px(400.),
        };
        let (start, end) = travel.reach(factor);
        (start.into(), end.into())
    }

    #[test]
    fn a_layer_is_longer_by_what_it_moves_and_stops_at_its_ends() {
        assert_eq!(reach(0., 0.5), (0., -200.));
        assert_eq!(reach(50., 0.5), (-25., -175.));
        assert_eq!(reach(400., 0.5), (-200., 0.));
        assert_eq!(reach(900., 0.5), (-200., 0.), "past the end");
        assert_eq!(reach(-90., 0.5), (0., -200.), "before the start");
    }

    #[test]
    fn a_layer_with_a_negative_factor_starts_at_its_far_end() {
        assert_eq!(reach(0., -0.5), (-200., 0.));
        assert_eq!(reach(50., -0.5), (-175., -25.));
        assert_eq!(reach(400., -0.5), (0., -200.));
    }

    #[test]
    fn a_layer_that_does_not_move_is_as_long_as_its_view() {
        assert_eq!(reach(50., 0.), (0., 0.));
        assert_eq!(reach(50., f32::INFINITY), (0., 0.));
        assert_eq!(reach(50., f32::NAN), (0., 0.));
    }
}
