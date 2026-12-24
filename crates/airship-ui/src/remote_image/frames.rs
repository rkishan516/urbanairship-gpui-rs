//! The frames of an animation, read without decoding them. The size in the header
//! of a file is only a claim, while a decoder makes a frame as large as that says.

use std::iter;

/// The size of each frame of a GIF, up to where it is broken.
pub(super) fn gif_frames(bytes: &[u8]) -> impl Iterator<Item = (u32, u32)> {
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let mut decoder = options.read_info(bytes).ok();
    iter::from_fn(move || {
        let frame = decoder.as_mut()?.next_frame_info().ok()??;
        Some((frame.width.into(), frame.height.into()))
    })
}

/// How many frames of a WebP come before one that is not as large as the file
/// says. The decoder finds out when it has that one in memory, or panics.
pub(super) fn sound_webp_frames(bytes: &[u8]) -> usize {
    let Some((b"VP8X", header)) = chunk(bytes, 12) else {
        // There is only one size.
        return 1;
    };
    let is_animated = header.first().is_some_and(|flags| flags & 2 != 0);
    let wanted = if is_animated { b"ANMF" } else { b"VP8 " };
    let mut at = 12;
    while let Some((name, content)) = chunk(bytes, at) {
        if name != wanted {
            at += 8 + content.len().next_multiple_of(2);
        } else if is_animated {
            return sound_animation_frames(bytes, at);
        } else {
            return usize::from(is_sound(content, header.get(4..)));
        }
    }
    1
}

fn sound_animation_frames(bytes: &[u8], mut at: usize) -> usize {
    let frames = iter::from_fn(|| {
        let (b"ANMF", frame) = chunk(bytes, at)? else {
            return None;
        };
        // As the decoder does, which is not what the format says of an odd length.
        at += 8 + frame.len();
        Some(frame)
    });
    let is_sound_frame = |frame: &&[u8]| {
        let mut picture = chunk(frame, 16);
        if let Some((b"ALPH", alpha)) = picture {
            picture = chunk(frame, 24 + alpha.len().next_multiple_of(2));
        }
        match picture {
            Some((b"VP8L", _)) => true,
            Some((_, picture)) => is_sound(picture, frame.get(6..)),
            None => false,
        }
    };
    frames.take_while(is_sound_frame).count()
}

/// Whether a lossy picture has the size that `declared` begins with, in three
/// bytes for each side.
fn is_sound(picture: &[u8], declared: Option<&[u8]>) -> bool {
    let (Some(real), Some(declared)) = (picture.get(6..10), declared.and_then(|it| it.get(..6)))
    else {
        return false;
    };
    let real = |at: usize| u32::from(u16::from_le_bytes([real[at], real[at + 1]]) & 0x3FFF);
    let declared = |at: usize| {
        let [low, middle, high] = [declared[at], declared[at + 1], declared[at + 2]];
        u32::from_le_bytes([low, middle, high, 0]) + 1
    };
    (real(0), real(2)) == (declared(0), declared(3))
}

/// The name and the content of the RIFF chunk that begins here.
fn chunk(bytes: &[u8], at: usize) -> Option<(&[u8; 4], &[u8])> {
    let (name, rest) = bytes.get(at..)?.split_first_chunk()?;
    let (length, rest) = rest.split_first_chunk()?;
    let length = u32::from_le_bytes(*length) as usize;
    // A file that ends early is no reason to stop here, as the decoder will.
    Some((name, &rest[..length.min(rest.len())]))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// How many pixels a frame of [`gif_with_large_frames`] has.
    pub const LARGE_FRAME: (u32, u32) = (2800, 2989);

    /// A GIF that says it has one pixel. Its frames are of one colour, which
    /// takes 6 KB for each.
    pub fn gif_with_large_frames(count: usize) -> Vec<u8> {
        let (mut bits, mut width) = (Vec::new(), 3);
        let mut put =
            |code: u16, width: u16| bits.extend((0..width).map(|bit| (code >> bit & 1) as u8));
        put(4, width);
        put(0, width);
        // Each code stands for one pixel more than the one before.
        for code in 6..4096u16 {
            put(code, width);
            if code + 1 == 1 << width && width < 12 {
                width += 1;
            }
        }
        put(5, width);
        let byte = |bits: &[u8]| bits.iter().rev().fold(0, |byte, bit| byte << 1 | bit);
        let bytes: Vec<u8> = bits.chunks(8).map(byte).collect();

        let mut frame = vec![0x2C, 0, 0, 0, 0];
        frame.extend((LARGE_FRAME.0 as u16).to_le_bytes());
        frame.extend((LARGE_FRAME.1 as u16).to_le_bytes());
        frame.extend([0, 2]);
        for block in bytes.chunks(255) {
            frame.push(block.len() as u8);
            frame.extend(block);
        }
        frame.push(0);

        let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\0".to_vec();
        gif.extend(frame.repeat(count));
        gif.push(0x3B);
        gif
    }

    fn named(name: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let length = (content.len() as u32).to_le_bytes();
        let padding = &[0][..content.len() % 2];
        [name, &length[..], content, padding].concat()
    }

    /// One less than each side, in three bytes.
    fn declared(side: u16) -> [u8; 6] {
        let [low, high] = (side - 1).to_le_bytes();
        [low, high, 0, low, high, 0]
    }

    /// A lossy picture of a single colour.
    fn lossy(side: u16) -> Vec<u8> {
        let first_part = 4096u32;
        let mut picture = (first_part << 5 | 0x10).to_le_bytes()[..3].to_vec();
        picture.extend([0x9D, 0x01, 0x2A]);
        picture.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
        picture.extend([0; 8192]);
        picture
    }

    fn webp(chunks: &[u8]) -> Vec<u8> {
        named(b"RIFF", &[b"WEBP", chunks].concat())
    }

    /// A picture of `says` by `says` that has the pixels of a picture of `real`.
    pub fn still_webp(says: u16, real: u16) -> Vec<u8> {
        let header = [&[0; 4][..], &declared(says)].concat();
        webp(&[named(b"VP8X", &header), named(b"VP8 ", &lossy(real))].concat())
    }

    /// The frames say that they are as large as the picture, and are transparent.
    pub fn animated_webp(says: u16, frames: &[u16]) -> Vec<u8> {
        let mut chunks = named(b"VP8X", &[&[0x12, 0, 0, 0][..], &declared(says)].concat());
        chunks.extend(named(b"ANIM", &[0; 6]));
        for real in frames {
            let mut alpha = vec![0];
            alpha.resize(usize::from(says) * usize::from(says) + 1, 255);
            let mut frame = [&[0; 6][..], &declared(says), &[10, 0, 0, 0]].concat();
            frame.extend(named(b"ALPH", &alpha));
            frame.extend(named(b"VP8 ", &lossy(*real)));
            chunks.extend(named(b"ANMF", &frame));
        }
        webp(&chunks)
    }

    #[test]
    fn the_real_sizes_are_found_without_decoding() {
        let sizes: Vec<_> = gif_frames(&gif_with_large_frames(3)).collect();
        assert_eq!(sizes, [LARGE_FRAME; 3]);
        assert_eq!(gif_frames(b"GIF89a").count(), 0);

        assert_eq!(sound_webp_frames(&webp(&named(b"VP8 ", &lossy(8)))), 1);
        assert_eq!(sound_webp_frames(&still_webp(8, 8)), 1);
        assert_eq!(sound_webp_frames(&still_webp(8, 4000)), 0);
        assert_eq!(sound_webp_frames(&animated_webp(8, &[8, 8, 8])), 3);
        assert_eq!(sound_webp_frames(&animated_webp(8, &[8, 8, 9, 8])), 2);
    }
}
