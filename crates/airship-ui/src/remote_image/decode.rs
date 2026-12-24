use std::{
    io::{self, Cursor},
    sync::Arc,
};

use gpui::{
    Image, ImageFormat, Pixels, RenderImage, SMOOTH_SVG_SCALE_FACTOR, Size, SvgRenderer, px,
};
use image::{
    AnimationDecoder, Frame, Frames, ImageDecoder, ImageReader, Limits,
    codecs::{gif::GifDecoder, webp::WebPDecoder},
};

/// What the pixels of one image may take in memory, over all its frames. Enough
/// for a photo of 8K. A file of a few kilobytes can ask for gigabytes.
const MAX_DECODED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
/// A frame costs memory of its own, also when it has only one pixel.
const MAX_FRAMES: u64 = 1000;

pub(super) struct Decoded {
    pub image: Arc<RenderImage>,
    /// The size at which one image pixel is one logical pixel.
    pub natural_size: Size<Pixels>,
}

/// An image that is too large is an error. An animation that is too long keeps
/// the frames that fit.
pub(super) fn decode(bytes: Vec<u8>, svg: SvgRenderer) -> gpui::Result<Decoded> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(failure("the image file is too large").into());
    }
    let format = sniff(&bytes).ok_or_else(|| failure("unknown image format"))?;
    let still = |bytes| Image::from_bytes(format, bytes).to_image_data(svg);
    let mut density = 1.;
    let image = match format {
        ImageFormat::Gif => {
            let mut gif = GifDecoder::new(Cursor::new(&bytes))?;
            gif.set_limits(Limits::default())?;
            let size = gif.dimensions();
            animation(size, gif.into_frames())?
        }
        ImageFormat::Webp => {
            let webp = WebPDecoder::new(Cursor::new(&bytes))?;
            let size = webp.dimensions();
            if webp.has_animation() {
                animation(size, webp.into_frames())?
            } else {
                frames_that_fit(size)?;
                still(bytes)?
            }
        }
        ImageFormat::Svg => {
            // GPUI draws no SVG larger than 8192 by 8192.
            density = SMOOTH_SVG_SCALE_FACTOR;
            still(bytes)?
        }
        _ => {
            let reader = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
            frames_that_fit(reader.into_dimensions()?)?;
            still(bytes)?
        }
    };
    let natural_size = image
        .size(0)
        .map(|pixels| px(i32::from(pixels) as f32 / density));
    Ok(Decoded {
        image,
        natural_size,
    })
}

fn failure(message: &'static str) -> io::Error {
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

fn animation(size: (u32, u32), frames: Frames<'_>) -> gpui::Result<Arc<RenderImage>> {
    // Ends at a broken frame, and shows what came before it.
    let frames = frames.take(frames_that_fit(size)?).map_while(Result::ok);
    let mut frames: Vec<Frame> = frames.collect();
    if frames.is_empty() {
        return Err(failure("the image has no frames").into());
    }
    for frame in &mut frames {
        // GPUI wants blue first.
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Ok(Arc::new(RenderImage::new(frames)))
}

fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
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
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        (head.starts_with('<') && head.contains("<svg")).then_some(ImageFormat::Svg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_told_by_content() {
        assert_eq!(
            sniff(b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<svg/>"),
            Some(ImageFormat::Svg)
        );
        assert_eq!(sniff(b"<!DOCTYPE html><html></html>"), None);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(sniff(b""), None);
    }

    fn decoded(bytes: Vec<u8>) -> gpui::Result<Arc<RenderImage>> {
        let svg = SvgRenderer::new(Arc::new(()));
        decode(bytes, svg).map(|decoded| decoded.image)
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
    fn a_broken_frame_ends_an_animation() {
        let mut bytes = gif(10, 3);
        bytes.truncate(bytes.len() - 10);
        assert_eq!(decoded(bytes).unwrap().frame_count(), 2);
        assert!(decoded(gif(10, 0)).is_err());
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

    /// The checksum of a PNG chunk.
    fn crc32(bytes: &[u8]) -> u32 {
        let step = |crc: u32, _| (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        !bytes
            .iter()
            .fold(!0, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), step))
    }
}
