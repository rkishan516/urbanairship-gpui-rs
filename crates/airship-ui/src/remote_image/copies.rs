use std::{iter, sync::Arc};

use gpui::{Bounds, ContentMask, Pixels, RenderImage, Size, Window, point, px};
use image::{Frame, Rgba, RgbaImage};

use super::decode::MAX_DECODED_BYTES;
use crate::round_clip::{RoundedRect, paint_parts};

/// A picture in several sizes, the largest first. Each has half the pixels of the
/// one before in both directions, as in browsers.
///
/// GPUI hands a picture to the graphics card in one size only. A card that draws it
/// much smaller looks at a few of its pixels and skips the rest.
#[derive(Clone)]
pub(super) struct Copies(Vec<Arc<RenderImage>>);

impl Copies {
    /// Leaves the sizes out that take more than `MAX_DECODED_BYTES`.
    pub fn new(frames: Vec<Frame>) -> Self {
        let sizes = iter::successors(Some(frames), |larger| halved(larger));
        let kept = sizes.skip_while(|frames| bytes(frames) > MAX_DECODED_BYTES);
        let copy = |frames: Vec<Frame>| {
            let frames: Vec<_> = frames.into_iter().map(bordered).collect();
            Arc::new(RenderImage::new(frames))
        };
        Self(kept.map(copy).collect())
    }

    pub fn largest(&self) -> &Arc<RenderImage> {
        &self.0[0]
    }

    /// What to draw on `drawn` pixels of the screen: the smallest copy that has at
    /// least as many, and those after it.
    pub fn for_size(&self, drawn: Size<f32>) -> &[Arc<RenderImage>] {
        let is_enough = |copy: &Arc<RenderImage>| {
            let size = size_in(copy, 0);
            size.width >= drawn.width && size.height >= drawn.height
        };
        let best = self.0.iter().rposition(is_enough);
        &self.0[best.unwrap_or(0)..]
    }

    /// Paints what is in `outline` of the picture, which takes `placed` as a whole.
    pub fn paint(
        &self,
        frame: usize,
        placed: Bounds<Pixels>,
        outline: RoundedRect,
        window: &mut Window,
    ) {
        paint_parts(outline, placed, window, &mut |part, window| {
            self.paint_part(frame, placed, part, window);
        });
    }

    fn paint_part(
        &self,
        frame: usize,
        placed: Bounds<Pixels>,
        shown: RoundedRect,
        window: &mut Window,
    ) {
        // GPUI cuts a picture between two of its pixels, and a mask does it anywhere. But only
        // the picture itself can have round corners.
        let painted = if shown.is_square() {
            placed
        } else {
            shown.bounds
        };
        // GPUI rounds the edges of a mask outwards, also the last digits of a whole pixel.
        let mask = ContentMask {
            bounds: shown.bounds.inset(px(0.01)),
        };
        let scale = window.scale_factor();
        let drawn = placed.size.map(|side| side.as_f32() * scale);
        for copy in self.for_size(drawn) {
            let (copy, pixels) = (copy.clone(), size_in(copy, frame));
            let border = point(
                placed.size.width / pixels.width,
                placed.size.height / pixels.height,
            );
            let with_border =
                Bounds::from_corners(placed.origin - border, placed.bottom_right() + border);
            let painting = window.with_content_mask(Some(mask), |window| {
                window.paint_image(painted, with_border, shown.radii, copy, frame, false)
            });
            // Fails if the graphics card takes no texture of this size.
            if painting.is_ok() {
                break;
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.0.iter()
    }
}

/// Repeats the outermost pixels once around the picture. GPUI packs the pictures of a window
/// side by side and smooths each pixel with those beside it, so the edges of an enlarged
/// picture would take colours from another one.
fn bordered(frame: Frame) -> Frame {
    let picture = frame.buffer();
    let (width, height) = picture.dimensions();
    let mut larger = RgbaImage::new(width + 2, height + 2);
    let row = 4 * width as usize;
    let rows = || picture.chunks_exact(row);
    let rows = rows().take(1).chain(rows()).chain(rows().rev().take(1));
    for (to, from) in larger.chunks_exact_mut(4 + row + 4).zip(rows) {
        to[..4].copy_from_slice(&from[..4]);
        to[4..][..row].copy_from_slice(from);
        to[4 + row..].copy_from_slice(&from[row - 4..]);
    }
    Frame::from_parts(larger, 0, 0, frame.delay())
}

/// How many pixels a copy has inside its border.
pub(super) fn size_in(copy: &RenderImage, frame: usize) -> Size<f32> {
    copy.size(frame).map(|side| (i32::from(side) - 2) as f32)
}

/// The pixels inside the border, row by row.
#[cfg(test)]
pub(super) fn pixels_in(copy: &RenderImage) -> Vec<[u8; 4]> {
    let width = copy.size(0).width.0 as usize;
    let pixels = copy.as_bytes(0).unwrap().as_chunks().0;
    let rows = pixels[width..pixels.len() - width].chunks_exact(width);
    rows.flat_map(|row| &row[1..width - 1]).copied().collect()
}

/// What the frames take once they have a border.
fn bytes(frames: &[Frame]) -> u64 {
    let pixels = |frame: &Frame| {
        let (width, height) = frame.buffer().dimensions();
        u64::from(width + 2) * u64::from(height + 2)
    };
    4 * frames.iter().map(pixels).sum::<u64>()
}

fn halved(frames: &[Frame]) -> Option<Vec<Frame>> {
    let half_frame = |frame: &Frame| Frame::from_parts(half(frame.buffer()), 0, 0, frame.delay());
    let is_one_pixel = frames[0].buffer().dimensions() == (1, 1);
    (!is_one_pixel).then(|| frames.iter().map(half_frame).collect())
}

/// Makes one pixel of four. A clear pixel has no say in the colour, unless all are.
fn half(picture: &RgbaImage) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let row_length = width as usize;
    let mut taken = Vec::new();
    for (row, down) in weights(height).iter().enumerate() {
        for (column, across) in weights(width).iter().enumerate() {
            taken.push((row * row_length + column, down * across));
        }
    }
    let whole: u32 = taken.iter().map(|(_, weight)| weight).sum();
    let pixels = picture.as_chunks::<4>().0;
    RgbaImage::from_fn((width / 2).max(1), (height / 2).max(1), |x, y| {
        let first = 2 * (y as usize * row_length + x as usize);
        let (mut blue, mut green, mut red, mut alpha, mut say) = (0, 0, 0, 0, 0);
        for &(offset, weight) in &taken {
            let [b, g, r, a] = pixels[first + offset];
            alpha += weight * u32::from(a);
            let weight = weight * (256 * u32::from(a) + 1);
            say += weight;
            blue += weight * u32::from(b);
            green += weight * u32::from(g);
            red += weight * u32::from(r);
        }
        let color = |sum: u32| ((sum + say / 2) / say) as u8;
        let alpha = ((alpha + whole / 2) / whole) as u8;
        Rgba([color(blue), color(green), color(red), alpha])
    })
}

/// How much each pixel of a side counts for the one that takes its place. An odd
/// side has one left over, which goes to both neighbours, so that nothing shifts.
fn weights(side: u32) -> &'static [u32] {
    match side {
        1 => &[1],
        side if side.is_multiple_of(2) => &[1, 1],
        _ => &[1, 2, 1],
    }
}

#[cfg(test)]
mod tests {
    use gpui::size;
    use image::Delay;

    use super::*;

    fn copies(width: u32, height: u32, color: impl Fn(u32) -> [u8; 4]) -> Copies {
        let picture = RgbaImage::from_fn(width, height, |x, _| Rgba(color(x)));
        Copies::new(vec![Frame::new(picture)])
    }

    /// The pixels of the copy that is drawn on that many pixels of the screen.
    fn drawn(copies: &Copies, width: f32, height: f32) -> Vec<[u8; 4]> {
        pixels_in(&copies.for_size(size(width, height))[0])
    }

    #[test]
    fn fine_stripes_become_an_even_grey_when_they_are_drawn_small() {
        let stripes = copies(
            64,
            64,
            |x| {
                if x % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] }
            },
        );
        let small = drawn(&stripes, 16., 16.);
        assert!(
            small.iter().all(|pixel| *pixel == [128, 128, 128, 255]),
            "{:?}",
            &small[..4]
        );
        assert_eq!(small.len(), 16 * 16);
    }

    #[test]
    fn a_copy_never_has_fewer_pixels_than_the_screen_shows() {
        let picture = copies(100, 60, |_| [255; 4]);
        let width = |drawn: Size<f32>| size_in(&picture.for_size(drawn)[0], 0).width;
        assert_eq!(width(size(400., 240.)), 100.);
        assert_eq!(width(size(51., 30.)), 100.);
        assert_eq!(width(size(50., 30.)), 50.);
        assert_eq!(
            width(size(20., 30.)),
            50.,
            "it is not made smaller in height"
        );
        assert_eq!(width(size(12., 7.)), 12.);
        assert_eq!(width(size(0.4, 0.3)), 1.);
    }

    #[test]
    fn the_card_gets_no_picture_without_a_border_in_its_own_colours() {
        let [red, green] = [[0, 0, 200, 255], [0, 200, 0, 255]];
        let [blue, white] = [[200, 0, 0, 255], [200, 200, 200, 255]];
        let picture = RgbaImage::from_raw(2, 2, [red, green, blue, white].concat()).unwrap();
        let sent = Copies::new(vec![Frame::new(picture)]).0;
        let sent = sent.iter().map(|copy| {
            let pixels = copy.as_bytes(0).unwrap().as_chunks().0.to_vec();
            (copy.size(0).map(i32::from), pixels)
        });
        let above = [red, red, green, green];
        let below = [blue, blue, white, white];
        assert_eq!(
            sent.collect::<Vec<_>>(),
            [
                (size(4, 4), [above, above, below, below].concat()),
                (size(3, 3), vec![[100, 100, 100, 255]; 9]),
            ]
        );
    }

    #[test]
    fn a_border_counts_as_a_part_of_the_picture() {
        let line = copies(MAX_DECODED_BYTES as u32 / 4, 1, |_| [255; 4]);
        let bytes = |copy: &Arc<RenderImage>| copy.as_bytes(0).unwrap().len() as u64;
        let kept: u64 = line.iter().map(bytes).sum();
        assert!(kept <= 2 * MAX_DECODED_BYTES, "{kept}");
    }

    #[test]
    fn a_clear_pixel_does_not_colour_its_neighbours() {
        let edge = copies(4, 4, |x| {
            if x == 0 || x == 3 {
                [255, 255, 255, 0]
            } else {
                [0, 0, 200, 255]
            }
        });
        assert_eq!(drawn(&edge, 2., 2.), vec![[0, 0, 200, 128]; 4]);
    }

    #[test]
    fn the_middle_of_a_picture_stays_in_the_middle() {
        let line = copies(5, 1, |x| {
            if x == 2 {
                [240, 240, 240, 255]
            } else {
                [0, 0, 0, 255]
            }
        });
        assert_eq!(drawn(&line, 2., 1.), vec![[60, 60, 60, 255]; 2]);
    }

    #[test]
    fn a_small_animation_has_the_frames_of_the_large_one() {
        let frame = |shade: u8, ms| {
            let pixels = RgbaImage::from_pixel(8, 8, Rgba([shade, shade, shade, 255]));
            Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(ms, 1))
        };
        let animation = Copies::new(vec![frame(10, 200), frame(90, 50)]);
        let small = &animation.for_size(size(2., 2.))[0];
        assert_eq!(size_in(small, 0).width, 2.);
        let shades = [0, 1].map(|frame| small.as_bytes(frame).unwrap()[0]);
        let delays = [0, 1].map(|frame| small.delay(frame).numer_denom_ms());
        assert_eq!((shades, delays), ([10, 90], [(200, 1), (50, 1)]));
    }
}
