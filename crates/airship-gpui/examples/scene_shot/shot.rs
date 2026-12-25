//! One picture of the window, and the rectangles the window painted for it.
//!
//! The picture is the frame that GPUI drew, read back from the renderer. Nothing is copied from
//! the screen, so other windows may cover this one.

use std::path::Path;

use airship_gpui::ui::text_baseline;
use gpui::{
    App, Bounds, FontStyle, FontWeight, Hsla, ScaledPixels, SharedString, Window, font, px,
};
use image::{RgbImage, RgbaImage};

use crate::{
    args::Viewport,
    tree::{Corners, Glyph, PaintedQuad, QuadPart, Rect, Rows, TextStyle},
};

pub const METHOD: &str = "the window is drawn again at scale 1 and that frame is read back from \
                          the renderer; the picture is its top left corner of the size of the \
                          viewport";

#[derive(PartialEq)]
pub struct Picture {
    pub image: RgbImage,
    pub quads: Vec<PaintedQuad>,
    pub glyphs: Vec<Glyph>,
}

/// Draws the window at scale 1, whatever the scale of its display is. The display makes the
/// window its own scale again when the window moves, so this comes before every reading.
pub fn draw_at_scale_one(window: &mut Window, cx: &mut App) {
    window.set_scale_factor(1.0);
    window.draw(cx).clear(cx);
}

pub fn take(
    window: &mut Window,
    cx: &mut App,
    viewport: Viewport,
    stage: [u8; 3],
) -> Result<Picture, String> {
    let quads = quads(window, cx);
    let glyphs = glyphs_of(window);
    let frame = window
        .render_to_image()
        .map_err(|error| format!("the frame could not be read back: {error}"))?;
    let image = crop(&frame, viewport, stage)?;
    Ok(Picture {
        image,
        quads,
        glyphs,
    })
}

/// The rectangles of the window as it draws itself now.
fn quads(window: &mut Window, cx: &mut App) -> Vec<PaintedQuad> {
    draw_at_scale_one(window, cx);
    PaintedQuad::from_parts(&parts_of(window))
}

/// The top left corner of `frame`, over the colour of the stage where the frame is not opaque.
fn crop(frame: &RgbaImage, viewport: Viewport, stage: [u8; 3]) -> Result<RgbImage, String> {
    if frame.width() < viewport.w || frame.height() < viewport.h {
        return Err(format!(
            "the frame is {}x{} pixels, which is smaller than the viewport of {}x{}",
            frame.width(),
            frame.height(),
            viewport.w,
            viewport.h
        ));
    }
    Ok(RgbImage::from_fn(viewport.w, viewport.h, |x, y| {
        let [red, green, blue, alpha] = frame.get_pixel(x, y).0;
        let over = |front: u8, back: u8| {
            let alpha = u32::from(alpha);
            ((u32::from(front) * alpha + u32::from(back) * (255 - alpha) + 127) / 255) as u8
        };
        image::Rgb([
            over(red, stage[0]),
            over(green, stage[1]),
            over(blue, stage[2]),
        ])
    }))
}

pub fn save(image: &RgbImage, file: &Path) -> Result<(), String> {
    image
        .save_with_format(file, image::ImageFormat::Png)
        .map_err(|error| format!("{} could not be written: {error}", file.display()))
}

/// How high a row of a text is where the file asks for no height, in parts of the font size.
const LINE_HEIGHT: f64 = 1.2;

/// What a text of the scene is written with. The first family of the file counts, or that of the
/// page when the file names none. `None` when this computer does not have it, because another
/// font then stands in for it.
pub fn rows_of(style: &TextStyle, page_font: Option<&str>, window: &Window) -> Option<Rows> {
    if style.line_height.is_some() {
        return None;
    }
    let family = style.font_family.as_deref().or(page_font)?;
    let mut wanted = font(SharedString::from(family.to_owned()));
    wanted.weight = FontWeight(style.font_weight? as f32);
    if style.is_italic {
        wanted.style = FontStyle::Italic;
    }
    let fonts = window.text_system();
    let id = fonts.resolve_font(&wanted);
    if fonts.get_font_for_id(id)?.family != wanted.family {
        return None;
    }
    let size = style.font_size?;
    let height = size * LINE_HEIGHT;
    let in_pixels = px(size as f32);
    let below = |letter| {
        let bounds = fonts.typographic_bounds(id, in_pixels, letter).ok()?;
        Some((letter, -f64::from(bounds.origin.y)))
    };
    Some(Rows {
        height,
        baseline: f64::from(text_baseline(&wanted, in_pixels, px(height as f32), window)),
        below: style.text.chars().filter_map(below).collect(),
    })
}

fn rect_of(bounds: Bounds<ScaledPixels>, scale: f64) -> Rect {
    Rect {
        x: f64::from(bounds.origin.x) / scale,
        y: f64::from(bounds.origin.y) / scale,
        w: f64::from(bounds.size.width) / scale,
        h: f64::from(bounds.size.height) / scale,
    }
}

fn corners_of(radii: gpui::Corners<ScaledPixels>, scale: f64) -> Corners {
    [
        radii.top_left,
        radii.top_right,
        radii.bottom_right,
        radii.bottom_left,
    ]
    .map(|radius| f64::from(radius) / scale)
}

fn bytes_of(colour: Hsla) -> [u8; 4] {
    let colour = colour.to_rgb();
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        byte(colour.r),
        byte(colour.g),
        byte(colour.b),
        byte(colour.a),
    ]
}

/// The letters of the last frame. The scene view draws its icons as paths, so every sprite of
/// one colour is a letter. A sprite of many colours is an image or a picture letter.
fn glyphs_of(window: &Window) -> Vec<Glyph> {
    let scale = f64::from(window.scale_factor());
    let scene = window.rendered_scene();
    let plain = scene
        .monochrome_sprites
        .iter()
        .map(|it| (it.bounds, it.content_mask, Some(it.color), None, it.order));
    let smoothed = scene
        .subpixel_sprites
        .iter()
        .map(|it| (it.bounds, it.content_mask, Some(it.color), None, it.order));
    let coloured = scene.polychrome_sprites.iter().map(|it| {
        (
            it.bounds,
            it.content_mask,
            None,
            Some(it.corner_radii),
            it.order,
        )
    });
    plain
        .chain(smoothed)
        .chain(coloured)
        .filter_map(|(bounds, mask, color, radii, order)| {
            let mask = rect_of(mask.bounds, scale);
            Some(Glyph {
                rect: rect_of(bounds, scale).common(mask)?,
                mask,
                color: color.map(bytes_of),
                radius: radii.map_or([0.0; 4], |radii| corners_of(radii, scale)),
                order,
            })
        })
        .collect()
}

fn parts_of(window: &Window) -> Vec<QuadPart> {
    let scale = f64::from(window.scale_factor());
    let rect = |bounds| rect_of(bounds, scale);
    window
        .painted_quads()
        .into_iter()
        .map(|quad| {
            let widths = quad.border_widths;
            let has_width = [widths.top, widths.right, widths.bottom, widths.left]
                .into_iter()
                .any(|width| f64::from(width) > 0.0);
            QuadPart {
                rect: rect(quad.bounds),
                background: quad.background.as_solid().map(bytes_of),
                radius: corners_of(quad.corner_radii, scale),
                bordered: has_width && !quad.border_color.is_transparent(),
                mask: rect(quad.content_mask.bounds),
                order: quad.order,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    const VIEWPORT: Viewport = Viewport { w: 2, h: 1 };

    #[test]
    fn the_picture_is_the_top_left_corner_of_the_frame() {
        let mut frame = RgbaImage::from_pixel(4, 2, Rgba([9, 9, 9, 255]));
        frame.put_pixel(0, 0, Rgba([10, 20, 30, 255]));
        frame.put_pixel(1, 0, Rgba([40, 50, 60, 255]));

        let picture = crop(&frame, VIEWPORT, [0, 0, 0]).unwrap();

        assert_eq!(picture.dimensions(), (2, 1));
        assert_eq!(picture.into_raw(), [10, 20, 30, 40, 50, 60]);
    }

    #[test]
    fn what_the_frame_leaves_open_shows_the_stage() {
        let mut frame = RgbaImage::from_pixel(2, 1, Rgba([255, 255, 255, 0]));
        frame.put_pixel(1, 0, Rgba([200, 100, 0, 128]));

        let picture = crop(&frame, VIEWPORT, [0x1f, 0x23, 0x29]).unwrap();

        assert_eq!(picture.get_pixel(0, 0).0, [0x1f, 0x23, 0x29]);
        assert_eq!(picture.get_pixel(1, 0).0, [116, 68, 20]);
    }

    #[test]
    fn a_frame_smaller_than_the_viewport_is_an_error() {
        let frame = RgbaImage::new(1, 1);

        let error = crop(&frame, VIEWPORT, [0, 0, 0]).unwrap_err();

        assert!(error.contains("1x1"), "{error}");
        assert!(error.contains("2x1"), "{error}");
    }
}
