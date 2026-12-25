//! The layers behind the content of a view.

use std::sync::Arc;

use airship_layout::model::{
    Background, BackgroundFill, CornerRadius, Gradient, GradientStyle, MediaType, NodeId, Rgba,
};
use airship_ui::round_clip;
use gpui::{
    AnyElement, Context, Div, ObjectFit, RenderImage, Window, div, img, linear_color_stop,
    linear_gradient, prelude::*,
};
use image::{Frame, RgbaImage};

use super::image::Picture;
use crate::scene_view::SceneView;
use crate::style::{self, Slot};

/// Where the images of a backdrop count from, among the images of its view.
const FIRST_IMAGE: usize = 1000;

type Stops = Vec<(Rgba, f32)>;

/// A drawn radial gradient, kept as long as its colours stay the same.
pub(crate) struct Radial {
    stops: Stops,
    image: Arc<RenderImage>,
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
        let layer = || style::round(div().absolute().inset_0(), slot.corners);
        let mut layers = Vec::new();
        for (index, background) in backgrounds.iter().enumerate() {
            let layer = match &background.fill {
                BackgroundFill::Color { color } => layer().bg(style::hsla(self.state.color(color))),
                BackgroundFill::Gradient { gradient } => {
                    self.draw_gradient((node, index), gradient, slot.corners, cx)
                }
                BackgroundFill::Media(media) if media.media_type == MediaType::Image => {
                    let url = self.state.background_url(node, media).to_owned();
                    let picture = Picture::new(url, media.media_fit, media.position, self.is_rtl());
                    let picture = picture.filling(slot.corners);
                    layer().child(self.draw_picture((node, FIRST_IMAGE + index), picture, cx))
                }
                // A video in the background is decoration, so it is left out.
                BackgroundFill::Media(_) => continue,
            };
            let opacity = background.opacity.unwrap_or(1.).clamp(0., 1.);
            layers.push(round_clip(layer.opacity(opacity)).into_any_element());
        }
        layers
    }

    fn draw_gradient(
        &mut self,
        key: (NodeId, usize),
        gradient: &Gradient,
        corners: CornerRadius,
        cx: &mut Context<Self>,
    ) -> Div {
        let stops: Stops = gradient
            .stops
            .iter()
            .map(|stop| (self.state.color(&stop.color), stop.position as f32))
            .collect();
        let area = div().absolute().inset_0();
        match gradient.style {
            GradientStyle::Linear => {
                let angle = gradient.angle().rem_euclid(360.) as f32;
                area.children(linear_layers(&stops).into_iter().map(|(from, to)| {
                    let stop = |(color, at)| linear_color_stop(style::hsla(color), at);
                    style::round(div().absolute().inset_0(), corners).bg(linear_gradient(
                        angle,
                        stop(from),
                        stop(to),
                    ))
                }))
            }
            GradientStyle::Radial => {
                let is_current = self.radials.get(&key).is_some_and(|it| it.stops == stops);
                if !is_current {
                    let image = Arc::new(radial(&stops));
                    let replaced = self.radials.insert(key, Radial { stops, image });
                    if let Some(replaced) = replaced {
                        cx.drop_image(replaced.image, None);
                    }
                }
                let image = self.radials[&key].image.clone();
                let image = img(image).size_full().object_fit(ObjectFit::Fill);
                area.child(style::round(image, corners))
            }
        }
    }
}

type Stop = (Rgba, f32);

/// GPUI blends two colours at a time. The first layer goes between the first two
/// stops, and each further one fades the next colour in over what is there.
fn linear_layers(stops: &[Stop]) -> Vec<(Stop, Stop)> {
    match stops {
        [] => Vec::new(),
        [only] => vec![(*only, *only)],
        [first, second, rest @ ..] => {
            let mut layers = vec![(*first, *second)];
            let mut from = second.1;
            for (color, at) in rest {
                layers.push(((color.with_opacity(0.), from), (*color, *at)));
                from = *at;
            }
            layers
        }
    }
}

/// The colour at `at`, between the stops around it.
fn blend(stops: &[Stop], at: f32) -> [f32; 4] {
    let channels = |color: Rgba| {
        [
            f32::from(color.red),
            f32::from(color.green),
            f32::from(color.blue),
            color.alpha * 255.,
        ]
    };
    let Some(next) = stops.iter().position(|stop| stop.1 >= at) else {
        return stops.last().map_or([0.; 4], |stop| channels(stop.0));
    };
    let to = stops[next];
    let Some(from) = next.checked_sub(1).map(|index| stops[index]) else {
        return channels(to.0);
    };
    let part = (at - from.1) / (to.1 - from.1).max(f32::EPSILON);
    let (from, to) = (channels(from.0), channels(to.0));
    std::array::from_fn(|index| from[index] + (to[index] - from[index]) * part)
}

/// An ellipse that ends in the corners, stretched over the element later.
fn radial(stops: &[Stop]) -> RenderImage {
    const SIDE: u32 = 128;
    let center = (SIDE as f32 - 1.) / 2.;
    let pixels = RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let (x, y) = (x as f32 / center - 1., y as f32 / center - 1.);
        let at = x.hypot(y) / std::f32::consts::SQRT_2;
        let [red, green, blue, alpha] = blend(stops, at).map(|channel| channel.round() as u8);
        // GPUI wants blue first.
        image::Rgba([blue, green, red, alpha])
    });
    RenderImage::new(vec![Frame::new(pixels)])
}

impl SceneView {
    /// Frees the gradients, which GPUI does not do by itself.
    pub(crate) fn free_gradients(&mut self, window: &mut Window) {
        for (_, radial) in self.radials.drain() {
            window.drop_image(radial.image).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba = Rgba::opaque(255, 0, 0);
    const BLUE: Rgba = Rgba::opaque(0, 0, 255);

    #[test]
    fn a_gradient_has_one_layer_less_than_colours() {
        let layers = linear_layers(&[(RED, 0.), (BLUE, 0.4), (RED, 1.)]);
        assert_eq!(layers[0], ((RED, 0.), (BLUE, 0.4)));
        assert_eq!(layers[1], ((RED.with_opacity(0.), 0.4), (RED, 1.)));
        assert_eq!(layers.len(), 2);
        assert!(linear_layers(&[]).is_empty());
    }

    #[test]
    fn colours_blend_between_stops_and_hold_outside() {
        let stops = [(RED, 0.2), (BLUE, 0.6)];
        assert_eq!(blend(&stops, 0.), [255., 0., 0., 255.]);
        assert_eq!(blend(&stops, 1.), [0., 0., 255., 255.]);
        let middle = blend(&stops, 0.4);
        assert!((middle[0] - 127.5).abs() < 0.01 && (middle[2] - 127.5).abs() < 0.01);
        assert_eq!(blend(&[], 0.5), [0.; 4]);
    }
}
