use std::{
    fmt,
    io::{self, Cursor},
    iter::Take,
    sync::{Arc, atomic::AtomicUsize},
};

use gpui::{ImageFormat, Pixels, RenderImage, Size, px, size};
use image::{
    AnimationDecoder, ColorType, DynamicImage, Frame, Frames, ImageDecoder, ImageReader,
    ImageResult, Limits, Rgba, RgbaImage,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
    metadata::Orientation,
};

use super::{copies::Copies, frames, header, svg};

/// What the pixels of one image may take in memory, over all its frames. The
/// smaller copies come on top, a third of that at most.
pub(super) const MAX_DECODED_BYTES: u64 = 128 * 1024 * 1024;
/// What a still image may take while it is decoded, so that a large photo can be
/// kept in a smaller size. A file of a few kilobytes can ask for gigabytes.
const MAX_STILL_BYTES: u64 = 512 * 1024 * 1024;
/// The same for a damaged image, which is there twice for a moment.
const MAX_DAMAGED_BYTES: u64 = 384 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
/// A frame costs memory of its own, also when it has only one pixel.
const MAX_FRAMES: u64 = 1000;

/// An image that is decoded and ready to be drawn. Clones share its pixels.
#[derive(Clone)]
pub struct LoadedImage {
    pub(super) copies: Copies,
    /// The size at which one image pixel is one logical pixel.
    pub(super) natural_size: Size<Pixels>,
    /// Whether nothing shows through it.
    pub(super) is_opaque: bool,
    /// How many [`RemoteImage`](super::RemoteImage)s draw it.
    pub(super) shown: Arc<AtomicUsize>,
}

impl LoadedImage {
    /// Reads the file of an image, as [`RemoteImage`](super::RemoteImage) does. It takes long
    /// for a large image, so do it in the background.
    pub fn decode(bytes: Vec<u8>) -> Result<Self, ImageError> {
        let bytes = in_utf8(bytes);
        let may_show = match sniff(&bytes) {
            Some(format) => header::is_enough(format, &bytes),
            None => is_foreign(&bytes),
        };
        if !may_show {
            return Err(ImageError::NotAnImage);
        }
        decode(bytes).map_err(|error| {
            let reason = format!("{error:#}");
            error.downcast().unwrap_or(ImageError::NotDrawable(reason))
        })
    }

    pub(super) fn new(copies: Copies, natural_size: Size<Pixels>) -> Self {
        let picture = copies.largest();
        let mut frames = (0..picture.frame_count()).filter_map(|frame| picture.as_bytes(frame));
        let is_opaque = frames.all(|pixels| {
            let mut pixels = pixels.as_chunks::<4>().0.iter();
            pixels.all(|[.., alpha]| *alpha == u8::MAX)
        });
        Self {
            copies,
            natural_size,
            is_opaque,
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
    /// It is too large, too damaged or of a kind that is not drawn here, such as AVIF. A browser
    /// may show it.
    NotDrawable(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnImage => f.write_str("the file is not an image that a browser shows"),
            Self::NotDrawable(reason) => write!(f, "the image cannot be drawn: {reason}"),
        }
    }
}

impl std::error::Error for ImageError {}

/// A photo that is too large is kept smaller, and an animation that is too long keeps
/// the frames that fit. A damaged image keeps the part before the damage. An image that is
/// far too large is an error.
pub(super) fn decode(bytes: Vec<u8>) -> gpui::Result<LoadedImage> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(failure("the image file is too large").into());
    }
    let bytes = in_utf8(bytes);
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
            match animation(gif.into_frames().take(count)) {
                Err(_) if count > 0 => still(&bytes, || GifDecoder::new(Cursor::new(&bytes)))?,
                frames => frames?,
            }
        }
        ImageFormat::Webp => {
            let webp = WebPDecoder::new(Cursor::new(&bytes))?;
            if webp.has_animation() {
                let most = frames_that_fit(webp.dimensions())?;
                let count = most.min(frames::sound_webp_frames(&bytes));
                animation(webp.into_frames().take(count))?
            } else {
                still(&bytes, || WebPDecoder::new(Cursor::new(&bytes)))?
            }
        }
        _ => still(&bytes, || {
            let reader = ImageReader::new(Cursor::new(&bytes));
            reader.with_guessed_format()?.into_decoder()
        })?,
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

fn still<D: ImageDecoder>(
    bytes: &[u8],
    open: impl Fn() -> ImageResult<D>,
) -> gpui::Result<Vec<Frame>> {
    let mut decoder = open()?;
    let (width, height) = decoder.dimensions();
    let as_kept = u64::from(width) * u64::from(height) * 4;
    if decoder.total_bytes().max(as_kept) > MAX_STILL_BYTES {
        return Err(failure("the image has too many pixels").into());
    }
    // Cameras save a photo as the sensor saw it, and note which side is up.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = match DynamicImage::from_decoder(decoder) {
        Ok(image) if header::ends_early(bytes) => without_gray_end(image),
        Ok(image) => image,
        // Chromium shows nothing of a WebP that ends early.
        Err(error) if sniff(bytes) == Some(ImageFormat::Webp) => return Err(error.into()),
        Err(_) => beginning(open)?,
    };
    image.apply_orientation(orientation);
    let mut pixels = image.into_rgba8();
    blue_first(&mut pixels);
    Ok(vec![Frame::new(pixels)])
}

/// The decoder of JPEG draws the rows that did not come in this gray. Browsers leave them clear.
fn without_gray_end(image: DynamicImage) -> DynamicImage {
    let mut pixels = image.into_rgba8();
    let missing = pixels.pixels().rev();
    let missing = missing.take_while(|pixel| **pixel == Rgba([128, 128, 128, 255]));
    let missing = missing.count() / pixels.width().max(1) as usize;
    let first = pixels.height() - missing as u32;
    for row in pixels.rows_mut().skip(first as usize) {
        row.for_each(|pixel| *pixel = Rgba([0; 4]));
    }
    pixels.into()
}

/// What can be decoded of a damaged image. The rest is transparent, as in a browser.
fn beginning<D: ImageDecoder>(open: impl Fn() -> ImageResult<D>) -> gpui::Result<DynamicImage> {
    if open()?.total_bytes() > MAX_DAMAGED_BYTES {
        return Err(failure("the damaged image has too many pixels").into());
    }
    let over = |ground| {
        let decoder = open()?;
        DynamicImage::from_decoder(Tolerant { decoder, ground })
    };
    // The decoders do not tell how far they came. What they leave alone keeps the ground.
    let (image, other) = (over(0)?, over(u8::MAX)?);
    let missing = differences(&image, &other);
    // Before the pixels take their final form, which can be four times as large.
    drop(other);
    let mut pixels = image.into_rgba8();
    for (ix, pixel) in pixels.pixels_mut().enumerate() {
        if missing[ix / 8] >> (ix % 8) & 1 == 1 {
            *pixel = Rgba([0; 4]);
        }
    }
    Ok(pixels.into())
}

/// One bit for each pixel in which two images of the same kind differ.
fn differences(one: &DynamicImage, other: &DynamicImage) -> Vec<u8> {
    let pixel = usize::from(one.color().bytes_per_pixel());
    let eight = one.as_bytes().chunks(pixel * 8);
    eight
        .zip(other.as_bytes().chunks(pixel * 8))
        .map(|(one, other)| {
            if one == other {
                return 0;
            }
            let pairs = one.chunks(pixel).zip(other.chunks(pixel)).enumerate();
            pairs.fold(0, |bits, (ix, (one, other))| {
                bits | u8::from(one != other) << ix
            })
        })
        .collect()
}

/// Decodes over a ground of equal bytes, and takes an error for the end of the image.
struct Tolerant<D> {
    decoder: D,
    ground: u8,
}

impl<D: ImageDecoder> ImageDecoder for Tolerant<D> {
    fn dimensions(&self) -> (u32, u32) {
        self.decoder.dimensions()
    }

    fn color_type(&self) -> ColorType {
        self.decoder.color_type()
    }

    fn read_image(self, pixels: &mut [u8]) -> ImageResult<()> {
        pixels.fill(self.ground);
        let color = self.color_type();
        let is_deep = color.bytes_per_pixel() / color.channel_count() == 2;
        if self.decoder.read_image(pixels).is_err() && is_deep {
            // Only the decoder of PNG has such colours. It turns the bytes round at the end.
            for level in pixels.as_chunks_mut::<2>().0 {
                *level = u16::from_be_bytes(*level).to_ne_bytes();
            }
        }
        Ok(())
    }

    fn read_image_boxed(self: Box<Self>, pixels: &mut [u8]) -> ImageResult<()> {
        (*self).read_image(pixels)
    }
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

/// The text of a file in UTF-16, which browsers know by its first two bytes. Any other file stays
/// as it is.
fn in_utf8(bytes: Vec<u8>) -> Vec<u8> {
    let unit = match bytes.first_chunk() {
        Some(b"\xff\xfe") => u16::from_le_bytes,
        Some(b"\xfe\xff") => u16::from_be_bytes,
        _ => return bytes,
    };
    let units = bytes[2..].as_chunks().0.iter().map(|two| unit(*two));
    let text = char::decode_utf16(units).collect::<Result<String, _>>();
    text.map_or(bytes, String::into_bytes)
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
        let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let is_svg = text.trim_ascii_start().starts_with(b"<")
            && text
                .windows(4)
                .any(|four| matches!(four, b"<svg" | b":svg"));
        is_svg.then_some(ImageFormat::Svg)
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
        let far = format!("<!--{}-->\n<svg/>", "x".repeat(20_000));
        assert_eq!(sniff(far.as_bytes()), Some(ImageFormat::Svg));
        assert_eq!(sniff(b"<!DOCTYPE html><html></html>"), None);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn a_file_that_browsers_may_show_is_told_from_one_that_is_no_image() {
        let error = |bytes: &[u8]| LoadedImage::decode(bytes.to_vec()).err();
        let drawable = include_bytes!("../../tests/fixtures/red.png");
        assert_eq!(error(drawable), None);
        let (cut, unnamed) = (
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="5"><g>"#,
            br#"<svg width="5" height="5"/>"#,
        );
        for bytes in [
            &b""[..],
            b"\0\0\0",
            b"<!DOCTYPE html><html></html>",
            cut,
            unnamed,
        ] {
            assert_eq!(error(bytes), Some(ImageError::NotAnImage));
        }
        for bytes in [
            &b"\0\0\0\x20ftypavif\0\0\0\0"[..],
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

    #[test]
    fn an_svg_with_a_prefix_for_its_namespace_shows() {
        let file = |uri: &str| {
            format!(r##"<s:svg xmlns:s="{uri}" width="8" height="4"><s:rect/></s:svg>"##)
        };
        let size_of = |uri| {
            let picture = LoadedImage::decode(file(uri).into_bytes());
            picture.map(|it| it.natural_size)
        };
        let shown = size_of("http://www.w3.org/2000/svg");
        assert_eq!(shown, Ok(size(px(8.), px(4.))));
        assert_eq!(
            size_of("https://example.com/svg"),
            Err(ImageError::NotAnImage)
        );
    }

    #[test]
    fn an_svg_in_utf_16_shows_if_it_begins_with_a_byte_order_mark() {
        let text = concat!(
            r#"<?xml version="1.0" encoding="UTF-16"?>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4">"#,
            "<desc>\u{1F388}</desc></svg>",
        );
        let size_of = |bytes: Vec<u8>| LoadedImage::decode(bytes).map(|it| it.natural_size);
        let marked = || std::iter::once(0xFEFF).chain(text.encode_utf16());
        let little: Vec<u8> = marked().flat_map(u16::to_le_bytes).collect();
        let big: Vec<u8> = marked().flat_map(u16::to_be_bytes).collect();
        for bytes in [little.clone(), big] {
            assert_eq!(size_of(bytes), Ok(size(px(8.), px(4.))));
        }
        assert_eq!(size_of(little[2..].to_vec()), Err(ImageError::NotAnImage));
    }

    fn file(format: image::ImageFormat, picture: impl Into<DynamicImage>) -> Vec<u8> {
        let mut file = Vec::new();
        let picture: DynamicImage = picture.into();
        picture
            .write_to(&mut Cursor::new(&mut file), format)
            .unwrap();
        file
    }

    #[test]
    fn a_picture_that_ends_early_shows_the_part_that_came() {
        // Noise, so that no format packs it to nothing.
        let level = |x: u32, y: u32| 100 + (x * 37 + y * 101 + x * y * 53) as u8 % 128;
        let rgb = image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([level(x, y); 3]));
        let deep = DynamicImage::ImageRgb8(rgb.clone()).into_rgb16();
        for (name, file) in [
            ("png", file(image::ImageFormat::Png, rgb.clone())),
            ("deep png", file(image::ImageFormat::Png, deep)),
            ("jpeg", file(image::ImageFormat::Jpeg, rgb.clone())),
            ("gif", file(image::ImageFormat::Gif, rgb.clone())),
        ] {
            let half = file[..file.len() * 6 / 10].to_vec();
            let loaded = decode(half).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(loaded.natural_size, size(px(64.), px(64.)), "{name}");
            let pixels = loaded.copies.largest().as_bytes(0).unwrap();
            // The copy has an edge of one pixel.
            let pixel = |x: usize, y: usize| &pixels[((y + 1) * 66 + x + 1) * 4..][..4];
            let first = i32::from(pixel(20, 2)[1]) - i32::from(level(20, 2));
            assert!(first.abs() < 30, "{name}: {first}");
            assert_eq!(pixel(20, 2)[3], 255, "{name}");
            assert_eq!(pixel(20, 62), [0; 4], "{name}");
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
    fn a_damaged_image_may_be_less_large_than_a_whole_one() {
        let damaged = |side: u32| {
            let mut png = file(image::ImageFormat::Png, RgbaImage::new(1, 1));
            png[16..20].copy_from_slice(&side.to_be_bytes());
            png[20..24].copy_from_slice(&side.to_be_bytes());
            let ihdr = crc32(&png[12..29]);
            png[29..33].copy_from_slice(&ihdr.to_be_bytes());
            decode(png)
        };
        assert!(damaged(1000).is_ok());
        let error = damaged(11_000).err().unwrap().to_string();
        assert!(error.contains("too many pixels"), "{error}");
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
