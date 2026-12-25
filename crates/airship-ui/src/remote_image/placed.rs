use std::sync::Arc;

use gpui::{Bounds, Pixels, Point, RenderImage};

use super::copies::size_in;

/// An image as it lies on a box, for a caller that mixes it with something else itself.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedImage {
    pub(super) copy: Arc<RenderImage>,
    pub(super) place: Bounds<Pixels>,
}

impl PlacedImage {
    /// The colour at each place: red, green, blue and how solid, each from 0 to 1. The colours are
    /// not multiplied by how solid they are. There is nothing outside of the image.
    pub fn colors(&self) -> impl Fn(Point<Pixels>) -> [f32; 4] + '_ {
        let Bounds { origin, size } = self.place;
        let inside = size_in(&self.copy, 0);
        let (across, down) = (
            inside.width / size.width.as_f32(),
            inside.height / size.height.as_f32(),
        );
        let row = inside.width as usize + 2;
        let pixels = self.copy.as_bytes(0).unwrap_or_default().as_chunks().0;
        move |at| {
            if !self.place.contains(&at) {
                return [0.; 4];
            }
            // The border is one pixel wide, and the colour of a pixel belongs to its middle.
            let x = (at.x - origin.x).as_f32() * across + 0.5;
            let y = (at.y - origin.y).as_f32() * down + 0.5;
            let (right, below) = (x.fract(), y.fract());
            let first = y as usize * row + x as usize;
            let around = [
                (first, (1. - right) * (1. - below)),
                (first + 1, right * (1. - below)),
                (first + row, (1. - right) * below),
                (first + row + 1, right * below),
            ];
            let mut mixed = [0.; 4];
            for (index, weight) in around {
                let [blue, green, red, alpha]: [u8; 4] = pixels[index];
                let weight = weight * f32::from(alpha);
                mixed[0] += weight * f32::from(red);
                mixed[1] += weight * f32::from(green);
                mixed[2] += weight * f32::from(blue);
                mixed[3] += weight;
            }
            let [red, green, blue, alpha] = mixed;
            if alpha <= 0. {
                return [0.; 4];
            }
            let whole = alpha * 255.;
            [red / whole, green / whole, blue / whole, alpha / 255.]
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};
    use image::{Frame, RgbaImage};

    use super::super::copies::Copies;
    use super::*;

    const CLEAR: [f32; 4] = [0.; 4];
    const RED: [f32; 4] = [1., 0., 0., 1.];
    const BLUE: [f32; 4] = [0., 0., 1., 1.];
    const GREEN: [f32; 4] = [0., 1., 0., 1.];
    const BLACK: [f32; 4] = [0., 0., 0., 1.];

    /// Four pixels, each as a square of 20 points, the first at 10, 10.
    fn placed(pixels: [[f32; 4]; 4]) -> PlacedImage {
        let blue_first = |[r, g, b, a]: [f32; 4]| [b, g, r, a].map(|part| (part * 255.) as u8);
        let picture = RgbaImage::from_raw(2, 2, pixels.map(blue_first).concat()).unwrap();
        PlacedImage {
            copy: Copies::new(vec![Frame::new(picture)]).for_size(size(40., 40.))[0].clone(),
            place: Bounds::new(point(px(10.), px(10.)), size(px(40.), px(40.))),
        }
    }

    fn color_at(image: &PlacedImage, x: f32, y: f32) -> [f32; 4] {
        let color = image.colors()(point(px(x), px(y)));
        color.map(|part| (part * 1000.).round() / 1000.)
    }

    #[test]
    fn an_image_has_its_colours_where_it_lies() {
        let image = placed([RED, BLUE, GREEN, BLACK]);
        let at = |x, y| color_at(&image, x, y);
        assert_eq!([at(9., 20.), at(51., 20.)], [CLEAR; 2], "beside it");
        assert_eq!([at(20., 9.), at(20., 51.)], [CLEAR; 2], "above and below");
        assert_eq!([at(20., 20.), at(40., 20.)], [RED, BLUE]);
        assert_eq!([at(20., 40.), at(40., 40.)], [GREEN, BLACK]);
        assert_eq!([at(10., 10.), at(49., 49.)], [RED, BLACK], "in its corners");
        assert_eq!(
            at(25., 20.),
            [0.75, 0., 0.25, 1.],
            "on the way to the right"
        );
        assert_eq!(at(20., 25.), [0.75, 0.25, 0., 1.], "on the way down");
        assert_eq!(at(30., 30.), [0.25, 0.25, 0.25, 1.], "between all four");
    }

    #[test]
    fn a_clear_pixel_does_not_colour_the_way_to_it() {
        let clear_blue = [0., 0., 1., 0.];
        let image = placed([RED, clear_blue, RED, clear_blue]);
        assert_eq!(color_at(&image, 30., 20.), [1., 0., 0., 0.5]);
        assert_eq!(color_at(&image, 40., 20.), CLEAR);
    }
}
