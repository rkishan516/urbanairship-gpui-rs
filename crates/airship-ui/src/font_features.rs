use std::sync::Arc;

use gpui::{FontFeatures, Pixels, px};

/// The features of a font that a browser uses for text with this much room after each
/// character, besides those that are already `named`.
///
/// GPUI on Windows replaces the features that DirectWrite uses by itself. Pairs of letters such
/// as "Ta" are only drawn close together if `kern` is named.
pub fn font_features(named: &FontFeatures, letter_spacing: Pixels) -> FontFeatures {
    let mut features = named.tag_value_list().to_vec();
    let mut name = |tag: &str, value| {
        if features.iter().all(|it| it.0 != tag) {
            features.push((tag.to_owned(), value));
        }
    };
    name("kern", 1);
    if letter_spacing != px(0.) {
        // Letters that are apart cannot be drawn as one.
        name("liga", 0);
        name("clig", 0);
    }
    FontFeatures(Arc::new(features))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kerning_is_on_and_ligatures_are_off_in_spaced_text() {
        for (named, spacing, wanted) in [
            (&[][..], 0., &[("kern", 1)][..]),
            (&[], 2., &[("kern", 1), ("liga", 0), ("clig", 0)]),
            (&[], -1., &[("kern", 1), ("liga", 0), ("clig", 0)]),
            (&[("kern", 0)], 0., &[("kern", 0)]),
            (&[("tnum", 1)], 0., &[("tnum", 1), ("kern", 1)]),
        ] {
            let owned = |tags: &[(&str, u32)]| {
                let tags = tags.iter().map(|(tag, value)| (tag.to_string(), *value));
                FontFeatures(Arc::new(tags.collect()))
            };
            assert_eq!(font_features(&owned(named), px(spacing)), owned(wanted));
        }
    }
}
