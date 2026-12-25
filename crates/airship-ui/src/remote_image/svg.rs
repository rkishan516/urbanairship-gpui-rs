//! SVG images from a server. They can bring a program of any size in a few lines,
//! so nothing is read that is not in the file, and what it takes to draw one is
//! known before it is drawn.

mod effort;
mod expansion;
mod shape;

use std::{
    io::Cursor,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    thread,
};

use gpui::{ImageFormat, SMOOTH_SVG_SCALE_FACTOR, px, size};
use image::{Frame, ImageReader, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{
        FontResolver, ImageHrefResolver, ImageKind, Options, Tree,
        fontdb::{Database, Family, Query},
        roxmltree::{Document, Error, ParsingOptions},
    },
};

use super::{
    copies::Copies,
    decode::{ImageError, LoadedImage, MAX_DECODED_BYTES, failure, sniff},
    frames::{gif_frames, sound_webp_frames},
};

const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const NAMESPACE: &str = "http://www.w3.org/2000/svg";
const MAX_NODES: u32 = 200_000;
/// The sizes in pixels that a side can have.
const SIDES: std::ops::RangeInclusive<f32> = 0.01..=1_000_000.;
/// No texture above 8192 pixels works on every graphics card, and [`Copies`] adds two.
const MAX_SIDE: f64 = 8190.;
/// How often an SVG that takes too much is tried at half the size.
const ATTEMPTS: u32 = 5;
/// How many characters may look through all fonts for one that has them.
const MAX_FONT_SEARCHES: usize = 32;
/// `usvg` and `resvg` call themselves for each level of the file.
const STACK_BYTES: usize = 64 * 1024 * 1024;

/// Draws an SVG with twice the pixels of its size, or fewer if that is too much.
///
/// It refuses files that are far too expensive. Images inside it have to be part
/// of the file, and an SVG inside an SVG is left out.
pub(super) fn decode(bytes: Vec<u8>) -> gpui::Result<LoadedImage> {
    // A thread of its own for the stack, and as a panic ends only that.
    let thread = thread::Builder::new()
        .name("airship-svg".into())
        .stack_size(STACK_BYTES);
    let drawing = thread.spawn(move || draw(&bytes))?;
    let result = drawing.join();
    result.unwrap_or_else(|_| Err(failure("the SVG cannot be drawn").into()))
}

fn draw(bytes: &[u8]) -> gpui::Result<LoadedImage> {
    let too_much = || failure("the SVG is too complex");
    if bytes.len() > MAX_FILE_BYTES {
        return Err(too_much().into());
    }
    let text = std::str::from_utf8(bytes)?;
    if !expansion::is_quick_to_parse(text) {
        return Err(too_much().into());
    }
    let parsing = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let document = match Document::parse_with_options(text, parsing) {
        Ok(document) => document,
        Err(Error::NodesLimitReached) => return Err(too_much().into()),
        Err(_) => return Err(ImageError::NotAnImage.into()),
    };
    // A browser takes the file for any other XML without this.
    if !document.root_element().has_tag_name((NAMESPACE, "svg")) {
        return Err(ImageError::NotAnImage.into());
    }
    if !expansion::is_small(&document) {
        return Err(too_much().into());
    }
    let tree = Tree::from_xmltree(&document, &options())?;
    let natural = tree.size();
    if !SIDES.contains(&natural.width()) || !SIDES.contains(&natural.height()) {
        return Err(failure("the SVG has no usable size").into());
    }

    let (width, height) = (f64::from(natural.width()), f64::from(natural.height()));
    // A little less than allowed, as the sides are rounded.
    let most_pixels = MAX_DECODED_BYTES as f64 / 4. * 0.999;
    let largest = f64::from(SMOOTH_SVG_SCALE_FACTOR)
        .min(MAX_SIDE / width.max(height))
        .min((most_pixels / (width * height)).sqrt());
    let scales = (0..ATTEMPTS).map(|halved| (largest / f64::from(1 << halved)) as f32);
    let scale = scales.into_iter().find(|scale| {
        let on_screen = |side: f64| (side * f64::from(*scale)).max(1.);
        effort::is_affordable(tree.root(), *scale, on_screen(width), on_screen(height))
    });
    let scale = scale.ok_or_else(too_much)?;

    let on_screen = |side: f32| (side * scale).round().max(1.) as u32;
    let pixmap = Pixmap::new(on_screen(natural.width()), on_screen(natural.height()));
    let mut pixmap = pixmap.ok_or_else(too_much)?;
    let transform = Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let natural_size = size(px(natural.width()), px(natural.height()));
    Ok(LoadedImage::new(
        Copies::new(vec![frame(pixmap)?]),
        natural_size,
    ))
}

fn frame(pixmap: Pixmap) -> gpui::Result<Frame> {
    let (width, height) = (pixmap.width(), pixmap.height());
    let mut pixels = pixmap.take();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *pixel;
        // GPUI wants blue first, and colours that are not multiplied by alpha.
        let plain = |channel: u8| match u32::from(alpha) {
            0 | 255 => channel,
            alpha => (u32::from(channel) * 255 / alpha).min(255) as u8,
        };
        *pixel = [plain(blue), plain(green), plain(red), alpha];
    }
    let pixels = RgbaImage::from_raw(width, height, pixels);
    let pixels = pixels.ok_or_else(|| failure("the SVG has no pixels"))?;
    Ok(Frame::new(pixels))
}

/// Refuses everything outside the file. The defaults read any path that the file
/// names, which on Windows can also be on another computer.
fn options() -> Options<'static> {
    let pixels_left = AtomicU64::new(MAX_DECODED_BYTES / 4);
    Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(move |_, data, _| embedded(data, &pixels_left)),
            resolve_string: Box::new(|_, _| None),
        },
        font_resolver: fonts(),
        ..Default::default()
    }
}

/// An image that is part of the file, told by its content and not by its name.
/// All of them together must fit in the limit for one image.
fn embedded(data: Arc<Vec<u8>>, pixels_left: &AtomicU64) -> Option<ImageKind> {
    let format = sniff(&data)?;
    let kind = match format {
        ImageFormat::Png => ImageKind::PNG,
        ImageFormat::Jpeg => ImageKind::JPEG,
        ImageFormat::Gif => ImageKind::GIF,
        ImageFormat::Webp => ImageKind::WEBP,
        _ => return None,
    };
    let reader = ImageReader::new(Cursor::new(data.as_slice())).with_guessed_format();
    let (width, height) = reader.ok()?.into_dimensions().ok()?;
    // A frame is decoded at its own size, whatever the size of the picture.
    let is_honest = match format {
        ImageFormat::Gif => gif_frames(&data)
            .next()
            .is_some_and(|frame| frame.0 <= width && frame.1 <= height),
        ImageFormat::Webp => sound_webp_frames(&data) > 0,
        _ => true,
    };
    if !is_honest {
        return None;
    }
    let pixels = u64::from(width) * u64::from(height);
    let take = |left: u64| left.checked_sub(pixels);
    let taken = pixels_left.try_update(Ordering::Relaxed, Ordering::Relaxed, take);
    taken.ok().map(|_| kind(data))
}

/// The fonts of this computer, which are looked up when the first text needs them.
fn fonts() -> FontResolver<'static> {
    static INSTALLED: LazyLock<Arc<Database>> = LazyLock::new(|| {
        let mut fonts = Database::new();
        fonts.load_system_fonts();
        Arc::new(fonts)
    });
    let select = FontResolver::default_font_selector();
    let search = FontResolver::default_fallback_selector();
    let searches = AtomicUsize::new(0);
    FontResolver {
        select_font: Box::new(move |font, fonts| {
            if fonts.is_empty() {
                *fonts = INSTALLED.clone();
            }
            let sans_serif = Query {
                families: &[Family::SansSerif],
                ..Default::default()
            };
            select(font, fonts)
                .or_else(|| fonts.query(&sans_serif))
                .or_else(|| fonts.faces().next().map(|face| face.id))
        }),
        select_fallback: Box::new(move |character, used, fonts| {
            if searches.fetch_add(1, Ordering::Relaxed) >= MAX_FONT_SEARCHES {
                return None;
            }
            search(character, used, fonts)
        }),
    }
}

#[cfg(test)]
mod tests;
