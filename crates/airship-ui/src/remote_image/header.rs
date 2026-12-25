//! What the first bytes of a picture say, and whether that is enough for a browser. Chromium
//! counts a picture as loaded once it knows the size and has reached the pixels, also if these
//! are damaged or end early.

use gpui::ImageFormat;

use super::frames::gif_frames;

/// Chromium refuses a picture with more.
const MOST_PIXELS: u64 = (1 << 29) - 1;
const LONGEST_PNG_SIDE: u32 = 1_000_000;

/// Whether a browser counts this file as a picture. A format that is not judged here counts.
pub(super) fn is_enough(format: ImageFormat, bytes: &[u8]) -> bool {
    let size = match format {
        ImageFormat::Png => {
            png_size(bytes).filter(|(width, height)| *width.max(height) <= LONGEST_PNG_SIDE)
        }
        ImageFormat::Jpeg => jpeg_scan(bytes).map(|(size, _)| size),
        ImageFormat::Gif => return gif_frames(bytes).next().is_some(),
        _ => return true,
    };
    size.is_some_and(|(width, height)| {
        (1..=MOST_PIXELS).contains(&(u64::from(width) * u64::from(height)))
    })
}

/// Whether this is a JPEG that stops before its end. Its decoder does not tell.
pub(super) fn ends_early(bytes: &[u8]) -> bool {
    let has_end = |scan: usize| bytes[scan..].windows(2).any(|it| it == b"\xff\xd9");
    bytes.starts_with(b"\xff\xd8") && jpeg_scan(bytes).is_some_and(|(_, scan)| !has_end(scan))
}

/// The size of a PNG that has begun with its pixels.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?));
    let size = (number(16)?, number(20)?);
    let mut at = 8_usize;
    while bytes.get(at + 4..at + 8)? != b"IDAT" {
        at = at.checked_add(12)?.checked_add(number(at)? as usize)?;
    }
    Some(size)
}

/// The size of a JPEG, and where its pixels begin.
fn jpeg_scan(bytes: &[u8]) -> Option<((u32, u32), usize)> {
    let number = |at: usize| Some(u16::from_be_bytes(*bytes.get(at..)?.first_chunk()?));
    let mut size = None;
    let mut at = 2;
    loop {
        // Anything can lie before a marker, and more than one byte can begin it.
        at += bytes.get(at..)?.iter().position(|byte| *byte == 0xFF)?;
        at += bytes.get(at..)?.iter().position(|byte| *byte != 0xFF)?;
        let marker = bytes[at];
        at += 1;
        // Those without a segment.
        if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD9) {
            continue;
        }
        let end = at + usize::from(number(at)?);
        match marker {
            0xC4 | 0xC8 | 0xCC => {}
            0xC0..=0xCF => size = Some((number(at + 5)?.into(), number(at + 3)?.into())),
            0xDA if end <= bytes.len() => return Some((size?, end)),
            _ => {}
        }
        at = end;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn file(format: image::ImageFormat) -> Vec<u8> {
        let mut file = Vec::new();
        let picture = image::RgbImage::new(20, 10);
        let written = picture.write_to(&mut Cursor::new(&mut file), format);
        written.unwrap();
        file
    }

    /// Where `name` ends in `file`.
    fn after(file: &[u8], name: &[u8]) -> usize {
        let at = file.windows(name.len()).position(|it| it == name);
        at.unwrap() + name.len()
    }

    #[test]
    fn a_browser_shows_a_file_once_its_pixels_begin() {
        let png = file(image::ImageFormat::Png);
        let pixels = after(&png, b"IDAT");
        assert!(!is_enough(ImageFormat::Png, &png[..pixels - 1]));
        assert!(is_enough(ImageFormat::Png, &png[..pixels]));

        let jpeg = file(image::ImageFormat::Jpeg);
        let scan = after(&jpeg, b"\xff\xda");
        let pixels = scan + usize::from(u16::from_be_bytes([jpeg[scan], jpeg[scan + 1]]));
        assert!(!is_enough(ImageFormat::Jpeg, &jpeg[..pixels - 1]));
        assert!(is_enough(ImageFormat::Jpeg, &jpeg[..pixels]));
        assert_eq!(jpeg_scan(&jpeg), Some(((20, 10), pixels)));
        assert!(!ends_early(&jpeg));
        assert!(ends_early(&jpeg[..jpeg.len() - 1]));

        let gif = file(image::ImageFormat::Gif);
        assert!(!is_enough(ImageFormat::Gif, &gif[..20]));
        assert!(is_enough(ImageFormat::Gif, &gif));
    }

    /// The sizes were tried in Chromium.
    #[test]
    fn a_browser_shows_no_picture_without_a_size_or_with_too_large_a_one() {
        let png = |width: u32, height: u32| {
            let mut png = file(image::ImageFormat::Png);
            png[16..20].copy_from_slice(&width.to_be_bytes());
            png[20..24].copy_from_slice(&height.to_be_bytes());
            is_enough(ImageFormat::Png, &png)
        };
        for (width, height) in [(23_170, 23_170), (1_000_000, 1), (32_768, 16_383)] {
            assert!(png(width, height), "{width} by {height}");
        }
        for (width, height) in [
            (0, 5),
            (5, 0),
            (23_171, 23_171),
            (60_000, 60_000),
            (1_000_001, 1),
            (1, 1_000_001),
        ] {
            assert!(!png(width, height), "{width} by {height}");
        }
    }
}
