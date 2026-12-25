use std::{
    fmt,
    io::{self, Cursor},
    iter::Take,
    sync::{Arc, atomic::AtomicUsize},
};

use gpui::{ImageFormat, Pixels, RenderImage, Size, px, size};
use image::{
    AnimationDecoder, DynamicImage, Frame, Frames, ImageDecoder, ImageReader, Limits, RgbaImage,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
    metadata::Orientation,
};

use super::{copies::Copies, frames, svg};

/// What the pixels of one image may take in memory, over all its frames. The
/// smaller copies come on top, a third of that at most.
pub(super) const MAX_DECODED_BYTES: u64 = 128 * 1024 * 1024;
/// What a still image may take while it is decoded, so that a large photo can be
/// kept in a smaller size. A file of a few kilobytes can ask for gigabytes.
const MAX_STILL_BYTES: u64 = 512 * 1024 * 1024;
/// How far into a file `<svg` is looked for. A licence can come before it.
const SVG_HEAD_BYTES: usize = 16 * 1024;
const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
/// A frame costs memory of its own, also when it has only one pixel.
const MAX_FRAMES: u64 = 1000;

/// An image that is decoded and ready to be drawn. Clones share its pixels.
#[derive(Clone)]
pub struct LoadedImage {
    pub(super) copies: Copies,
    /// The size at which one image pixel is one logical pixel.
    pub(super) natural_size: Size<Pixels>,
    /// How many [`RemoteImage`](super::RemoteImage)s draw it.
    pub(super) shown: Arc<AtomicUsize>,
}

impl LoadedImage {
    /// Reads the file of an image, as [`RemoteImage`](super::RemoteImage) does. It takes long
    /// for a large image, so do it in the background.
    pub fn decode(bytes: Vec<u8>) -> Result<Self, ImageError> {
        let is_foreign = is_foreign(&bytes);
        let is_known = sniff(&bytes).is_some();
        decode(bytes).map_err(|error| {
            if is_foreign || is_known {
                ImageError::NotDrawable(format!("{error:#}"))
            } else {
                ImageError::NotAnImage
            }
        })
    }

    pub(super) fn new(copies: Copies, natural_size: Size<Pixels>) -> Self {
        Self {
            copies,
            natural_size,
            shown: Arc::default(),
        }
    }

    /// The memory that the pixels take, over all frames and sizes.
    pub fn bytes(&self) -> usize {
        let pixels = |copy: &Arc<RenderImage>| {
            let frames = 0..copy.frame_count();
            let frames = frames.filter_map(|frame| copy.as_bytes(frame));
            frames.map(<[u8]>::len).sum::<usize>()
        };
        self.copies.iter().map(pixels).sum()
    }
}

/// Why a file does not become a [`LoadedImage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    /// No browser would show it either.
    NotAnImage,
    /// It starts like an image, but it is damaged, too large or of a kind that is not drawn
    /// here, such as AVIF. A browser may show it.
    NotDrawable(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnImage => f.write_str("the file is not an image"),
            Self::NotDrawable(reason) => write!(f, "the image cannot be drawn: {reason}"),
        }
    }
}

impl std::error::Error for ImageError {}

/// A photo that is too large is kept smaller, and an animation that is too long keeps
/// the frames that fit. An image that is far too large is an error.
pub(super) fn decode(bytes: Vec<u8>) -> gpui::Result<LoadedImage> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(failure("the image file is too large").into());
    }
    let format = sniff(&bytes).ok_or_else(|| failure("unknown image format"))?;
    let frames = match format {
        ImageFormat::Svg => return svg::decode(bytes),
        ImageFormat::Gif => {
            let mut gif = GifDecoder::new(Cursor::new(&bytes))?;
            gif.set_limits(Limits::default())?;
            let most = frames_that_fit(gif.dimensions())?;
            // Each can be larger than the picture, and takes memory and time for
            // its own size.
            let mut pixels_left = MAX_DECODED_BYTES / 4;
            let sizes = frames::gif_frames(&bytes).take(most);
            let fitting = sizes.take_while(|(width, height)| {
                let left = pixels_left.checked_sub(u64::from(*width) * u64::from(*height));
                pixels_left = left.unwrap_or(0);
                left.is_some()
            });
            let count = fitting.count();
            animation(gif.into_frames().take(count))?
        }
        ImageFormat::Webp => {
            let webp = WebPDecoder::new(Cursor::new(&bytes))?;
            if webp.has_animation() {
                let most = frames_that_fit(webp.dimensions())?;
                let count = most.min(frames::sound_webp_frames(&bytes));
                animation(webp.into_frames().take(count))?
            } else {
                still(webp)?
            }
        }
        _ => {
            let reader = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
            still(reader.into_decoder()?)?
        }
    };
    let (width, height) = frames[0].buffer().dimensions();
    if width == 0 || height == 0 {
        return Err(failure("the image has no pixels").into());
    }
    let natural_size = size(px(width as f32), px(height as f32));
    Ok(LoadedImage::new(Copies::new(frames), natural_size))
}

pub(super) fn failure(message: &'static str) -> io::Error {
    io::Error::other(message)
}

/// How many frames of this size may be kept, at least one.
fn frames_that_fit((width, height): (u32, u32)) -> gpui::Result<usize> {
    let frame = (u64::from(width) * u64::from(height) * 4).max(1);
    match (MAX_DECODED_BYTES / frame).min(MAX_FRAMES) {
        0 => Err(failure("the image has too many pixels").into()),
        count => Ok(count as usize),
    }
}

fn still(mut decoder: impl ImageDecoder) -> gpui::Result<Vec<Frame>> {
    let (width, height) = decoder.dimensions();
    let as_kept = u64::from(width) * u64::from(height) * 4;
    if decoder.total_bytes().max(as_kept) > MAX_STILL_BYTES {
        return Err(failure("the image has too many pixels").into());
    }
    // Cameras save a photo as the sensor saw it, and note which side is up.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let mut pixels = image.into_rgba8();
    blue_first(&mut pixels);
    Ok(vec![Frame::new(pixels)])
}

fn animation(frames: Take<Frames<'_>>) -> gpui::Result<Vec<Frame>> {
    // Ends at a broken frame, and shows what came before it.
    let mut frames: Vec<Frame> = frames.map_while(Result::ok).collect();
    if frames.is_empty() {
        return Err(failure("the image has no frames").into());
    }
    for frame in &mut frames {
        blue_first(frame.buffer_mut());
    }
    Ok(frames)
}

/// The order of the colours that GPUI wants.
fn blue_first(pixels: &mut RgbaImage) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

pub(super) fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    if starts(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if starts(b"\xff\xd8\xff") {
        Some(ImageFormat::Jpeg)
    } else if starts(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(ImageFormat::Webp)
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(SVG_HEAD_BYTES)]);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        (head.starts_with('<') && head.contains("<svg")).then_some(ImageFormat::Svg)
    }
}

/// Whether browsers know the format and this crate does not: AVIF, BMP or ICO.
fn is_foreign(bytes: &[u8]) -> bool {
    let is_avif =
        bytes.get(4..8) == Some(b"ftyp") && matches!(bytes.get(8..12), Some(b"avif" | b"avis"));
    is_avif || bytes.starts_with(b"BM") || bytes.starts_with(b"\0\0\x01\0")
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            copies::size_in,
            frames::tests::{animated_webp, gif_with_large_frames, still_webp},
        },
        *,
    };

    #[test]
    fn formats_are_told_by_content() {
        assert_eq!(
            sniff(b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<svg/>"),
            Some(ImageFormat::Svg)
        );
        let licence = "Permission is hereby granted, free of charge. ".repeat(100);
        let licensed = format!("<!--{licence}-->\n<svg/>");
        assert_eq!(sniff(licensed.as_bytes()), Some(ImageFormat::Svg));
        assert_eq!(sniff(b"<!DOCTYPE html><html></html>"), None);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn a_file_that_browsers_may_show_is_told_from_one_that_is_no_image() {
        let error = |bytes: &[u8]| LoadedImage::decode(bytes.to_vec()).err();
        let drawable = include_bytes!("../../tests/fixtures/red.png");
        assert_eq!(error(drawable), None);
        for bytes in [&b""[..], b"\0\0\0", b"<!DOCTYPE html><html></html>"] {
            assert_eq!(error(bytes), Some(ImageError::NotAnImage));
        }
        for bytes in [
            &drawable[..40],
            b"\0\0\0\x20ftypavif\0\0\0\0",
            b"BM\x46\0\0\0",
            b"\0\0\x01\0\x01\0",
        ] {
            let error = error(bytes);
            assert!(
                matches!(error, Some(ImageError::NotDrawable(_))),
                "{error:?}"
            );
        }
    }

    fn decoded(bytes: Vec<u8>) -> gpui::Result<Arc<RenderImage>> {
        decode(bytes).map(|decoded| decoded.copies.largest().clone())
    }

    /// Frames of one pixel on a canvas of `side` by `side`.
    fn gif(side: u16, frames: usize) -> Vec<u8> {
        let mut gif = b"GIF89a".to_vec();
        gif.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
        gif.extend([0x80, 0, 0, 0, 0, 0, 255, 255, 255]);
        for _ in 0..frames {
            gif.extend([0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
            gif.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
            gif.extend([2, 2, 0x44, 1, 0]);
        }
        gif.push(0x3B);
        gif
    }

    #[test]
    fn a_long_animation_keeps_the_frames_that_fit() {
        let frames = |side, count| decoded(gif(side, count)).unwrap().frame_count();
        assert_eq!(frames(100, 50), 50);
        assert_eq!(frames(2000, 50), 8, "each takes 16 MB");
        assert_eq!(frames(1, 5000), 1000);
    }

    #[test]
    fn frames_that_are_larger_than_the_picture_count_with_their_own_size() {
        let animation = decoded(gif_with_large_frames(100)).unwrap();
        assert_eq!(animation.frame_count(), 4, "each has 8 million pixels");
        assert_eq!(size_in(&animation, 0), gpui::size(1., 1.));
    }

    #[test]
    fn a_webp_shows_the_frames_that_are_as_large_as_it_says() {
        assert!(decoded(still_webp(8, 8)).is_ok());
        assert!(decoded(still_webp(8, 100)).is_err());
        let frames = |real: &[u16]| decoded(animated_webp(8, real)).map(|it| it.frame_count());
        assert_eq!(frames(&[8, 8, 8]).unwrap(), 3);
        assert_eq!(frames(&[8, 8, 100, 8]).unwrap(), 2);
        assert!(frames(&[100]).is_err());
    }

    #[test]
    fn a_broken_frame_ends_an_animation() {
        let mut bytes = gif(10, 3);
        bytes.truncate(bytes.len() - 10);
        assert_eq!(decoded(bytes).unwrap().frame_count(), 2);
        assert!(decoded(gif(10, 0)).is_err());
    }

    #[test]
    fn an_image_without_pixels_is_an_error() {
        assert!(decoded(gif(0, 1)).is_err());
    }

    #[test]
    fn an_image_that_is_too_large_is_not_decoded() {
        let mut png = include_bytes!("../../tests/fixtures/red.png").to_vec();
        assert!(decoded(png.clone()).is_ok());
        png[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        png[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
        let ihdr = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&ihdr.to_be_bytes());
        let error = decoded(png).unwrap_err().to_string();
        assert!(error.contains("too many pixels"), "{error}");
        assert!(decoded(gif(60_000, 1)).is_err());

        let mut padded = gif(1, 1);
        padded.resize(MAX_FILE_BYTES + 1, 0);
        assert!(decoded(padded).is_err());
    }

    #[test]
    fn a_photo_is_turned_the_right_way_up() {
        let mut jpeg = Vec::new();
        let photo = image::RgbImage::from_fn(16, 8, |x, _| image::Rgb([(x < 8) as u8 * 255, 0, 0]));
        let format = image::ImageFormat::Jpeg;
        photo.write_to(&mut Cursor::new(&mut jpeg), format).unwrap();
        let red_and_size = |jpeg: Vec<u8>| {
            let decoded = decode(jpeg).unwrap();
            let last_row = decoded.copies.largest().as_bytes(0).unwrap();
            let last_row = last_row.rchunks(4).next();
            let is_red = last_row.is_some_and(|pixel| pixel[2] > 128);
            let size = decoded.natural_size.map(f32::from);
            (is_red, (size.width, size.height))
        };
        assert_eq!(red_and_size(jpeg.clone()), (false, (16., 8.)));

        // Orientation 8: to be turned to the left by a quarter.
        let exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x08\0\0\0\0\0\0\0";
        let mut segment = vec![0xFF, 0xE1, 0, exif.len() as u8 + 2];
        segment.extend(exif);
        jpeg.splice(2..2, segment);
        assert_eq!(red_and_size(jpeg), (true, (8., 16.)));
    }

    /// The checksum of a PNG chunk.
    fn crc32(bytes: &[u8]) -> u32 {
        let step = |crc: u32, _| (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        !bytes
            .iter()
            .fold(!0, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), step))
    }
}
