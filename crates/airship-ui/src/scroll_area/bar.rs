//! The sizes, parts and colours of a scroll bar, as a browser on Windows has them.

use gpui::{Hsla, Rgba};

use super::keys::{Reach, Step};
use crate::{ScrollbarColors, ScrollbarWidth};

/// The sizes of a bar in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sizes {
    pub bar: f32,
    pub thumb: f32,
    /// How long the button at each end is.
    pub button: f32,
    shortest_thumb: f32,
}

impl Sizes {
    pub fn of(width: ScrollbarWidth) -> Option<Self> {
        let [bar, thumb, button, shortest_thumb] = match width {
            ScrollbarWidth::Auto => [15., 9., 18., 17.],
            ScrollbarWidth::Thin => [10., 6., 12., 11.],
            ScrollbarWidth::None => return None,
        };
        Some(Self {
            bar,
            thumb,
            button,
            shortest_thumb,
        })
    }
}

/// What a pointer can press on a bar, from its start to its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    Back,
    Before,
    Thumb,
    After,
    Forward,
}

impl Part {
    /// How the content scrolls when the part is pressed. The thumb is dragged.
    pub fn step(self) -> Option<Step> {
        let (reach, is_forward) = match self {
            Self::Back => (Reach::Line, false),
            Self::Before => (Reach::Page, false),
            Self::Thumb => return None,
            Self::After => (Reach::Page, true),
            Self::Forward => (Reach::Line, true),
        };
        Some(Step { reach, is_forward })
    }
}

/// Where the parts of a bar are, along it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rail {
    pub length: f32,
    pub button: f32,
    /// Start and length. Nothing if there is no room or nothing to scroll.
    pub thumb: Option<(f32, f32)>,
    /// How far the content is scrolled, and how far it can be.
    gone: f32,
    range: f32,
}

impl Rail {
    /// For a bar of `length` that is `gone` on the way through `range`.
    pub fn new(sizes: Sizes, length: f32, gone: f32, range: f32) -> Self {
        let button = sizes.button.min(length / 2.);
        let track = length - 2. * button;
        let thumb = (track > 0. && range > 0.).then(|| {
            let wanted = track * length / (length + range);
            let thumb = wanted.max(sizes.shortest_thumb).min(track);
            let part = (gone / range).clamp(0., 1.);
            (button + (track - thumb) * part, thumb)
        });
        Self {
            length,
            button,
            thumb,
            gone,
            range,
        }
    }

    /// What a pointer meets `along` the bar. An arrow that has nothing left to
    /// scroll does not react.
    pub fn part_at(&self, along: f32) -> Option<Part> {
        if along < self.button {
            return (self.gone > 0.).then_some(Part::Back);
        }
        if along >= self.length - self.button {
            return (self.gone < self.range).then_some(Part::Forward);
        }
        let (start, thumb) = self.thumb?;
        Some(if along < start {
            Part::Before
        } else if along < start + thumb {
            Part::Thumb
        } else {
            Part::After
        })
    }

    /// How far the content goes when the thumb is dragged `way` along the bar.
    pub fn dragged(&self, way: f32) -> f32 {
        let thumb = self.thumb.map_or(0., |(_, thumb)| thumb);
        let free = self.length - 2. * self.button - thumb;
        if free > 0. {
            way * self.range / free
        } else {
            0.
        }
    }

    /// `distance`, or less if the thumb gets to the pointer before.
    pub fn until_thumb(&self, part: Part, along: f32, distance: f32) -> f32 {
        let Some((start, thumb)) = self.thumb else {
            return 0.;
        };
        // One pixel further, so that the pointer is on the thumb and not beside it.
        match part {
            Part::Before => distance.max(self.dragged(along - 1. - start)),
            Part::After => distance.min(self.dragged(along + 1. - start - thumb)),
            _ => distance,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Palette {
    pub track: Hsla,
    /// Of the thumb and the arrows.
    pub thumb: Hsla,
    /// Of what is under the pointer or pressed.
    pub active: Hsla,
}

impl Palette {
    pub fn of(colors: Option<ScrollbarColors>) -> Self {
        let Some(ScrollbarColors { thumb, track }) = colors else {
            let grey = |value: u32| gpui::rgb(value * 0x01_01_01).into();
            return Self {
                track: grey(252),
                thumb: grey(139),
                active: grey(99),
            };
        };
        Self {
            track,
            thumb,
            active: active(thumb.into(), track.into()).into(),
        }
    }
}

/// The colour of a thumb under the pointer, which stands out from the thumb and
/// from the track. A thumb that is out of sight stays so.
fn active(thumb: Rgba, track: Rgba) -> Rgba {
    if thumb.a == 0. {
        return thumb;
    }
    let face = Rgba { a: 1., ..thumb };
    let track = if track.a == 0. {
        gpui::rgb(0)
    } else {
        Rgba { a: 1., ..track }
    };
    differ(differ(face, face, 1.8), track, 3.)
}

/// `color`, or the nearest one towards white or black whose contrast with
/// `other` is `ratio`.
fn differ(color: Rgba, other: Rgba, ratio: f32) -> Rgba {
    if contrast(color, other) >= ratio {
        return color;
    }
    let end = if luminance(other) < 0.1791 { 1. } else { 0. };
    let mixed = |share: f32| {
        let mix = |from: f32| from + (end - from) * share;
        Rgba {
            r: mix(color.r),
            g: mix(color.g),
            b: mix(color.b),
            a: 1.,
        }
    };
    let (mut too_little, mut enough) = (0., 1.);
    for _ in 0..12 {
        let share = (too_little + enough) / 2.;
        if contrast(mixed(share), other) >= ratio {
            enough = share;
        } else {
            too_little = share;
        }
    }
    mixed(enough)
}

fn contrast(one: Rgba, other: Rgba) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn luminance(color: Rgba) -> f32 {
    let linear = |value: f32| {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUTO: ScrollbarWidth = ScrollbarWidth::Auto;
    const THIN: ScrollbarWidth = ScrollbarWidth::Thin;

    fn rail(width: ScrollbarWidth, length: f32, content: f32, gone: f32) -> Rail {
        let sizes = Sizes::of(width).unwrap();
        Rail::new(sizes, length, gone, content - length)
    }

    #[test]
    fn a_thumb_is_as_long_as_the_part_that_shows() {
        let cases = [
            (AUTO, 293., 319., 0., Some((18., 236.))),
            (AUTO, 293., 319., 26., Some((39., 236.))),
            (AUTO, 384., 2000., 0., Some((18., 66.8))),
            (AUTO, 384., 100_000., 0., Some((18., 17.))),
            (THIN, 384., 100_000., 99_616., Some((361., 11.))),
            (AUTO, 50., 500., 0., Some((18., 14.))),
            (AUTO, 30., 500., 0., None),
            (AUTO, 100., 100., 0., None),
        ];
        for (width, length, content, gone, expected) in cases {
            let thumb = rail(width, length, content, gone).thumb;
            let is_near = match (thumb, expected) {
                (Some(thumb), Some(expected)) => {
                    f32::abs(thumb.0 - expected.0) < 1. && f32::abs(thumb.1 - expected.1) < 1.
                }
                (thumb, expected) => thumb == expected,
            };
            assert!(is_near, "{length} of {content} at {gone}: {thumb:?}");
        }
        assert_eq!(rail(AUTO, 30., 500., 0.).button, 15.);
    }

    #[test]
    fn a_bar_has_five_parts() {
        let parts = |gone| {
            let rail = rail(AUTO, 293., 2000., gone);
            [0., 17.9, 18., 60., 200., 274.9, 275., 293.].map(|along| rail.part_at(along))
        };
        let [back, forward] = [Some(Part::Back), Some(Part::Forward)];
        let [before, thumb, after] = [Part::Before, Part::Thumb, Part::After].map(Some);
        assert_eq!(
            parts(0.),
            [None, None, thumb, after, after, after, forward, forward]
        );
        assert_eq!(
            parts(1707.),
            [back, back, before, before, before, thumb, None, None]
        );
    }

    #[test]
    fn a_page_stops_when_the_thumb_is_under_the_pointer() {
        let bar = rail(AUTO, 293., 2000., 0.);
        assert_eq!(bar.until_thumb(Part::After, 200., 256.), 256.);
        let reached = bar.until_thumb(Part::After, 200., 5000.);
        let there = rail(AUTO, 293., 2000., reached);
        assert_eq!(there.part_at(200.), Some(Part::Thumb));
        assert_eq!(there.part_at(202.), Some(Part::After));

        let reached = reached + there.until_thumb(Part::Before, 100., -5000.);
        let there = rail(AUTO, 293., 2000., reached);
        assert_eq!(there.part_at(100.), Some(Part::Thumb));
        assert_eq!(there.part_at(98.), Some(Part::Before));
    }

    /// Thumb, track, and what a browser shows under the pointer.
    #[test]
    fn a_thumb_under_the_pointer_stands_out() {
        const BLACK: u32 = 0;
        const WHITE: u32 = 0xff_ff_ff;
        const BLUE: u32 = 0x00_00_ff;
        let rows = [
            (0x000000, BLACK, [90, 90, 90]),
            (0x404040, BLACK, [102, 102, 102]),
            (0x808080, BLACK, [90, 90, 90]),
            (0x8b8b8b, BLACK, [97, 97, 97]),
            (0xffffff, BLACK, [193, 193, 193]),
            (0xff0000, BLACK, [181, 8, 8]),
            (0x00ff00, BLACK, [0, 191, 0]),
            (0x0000ff, BLACK, [92, 92, 255]),
            (0xc86432, BLACK, [139, 70, 37]),
            (0x143c5a, BLACK, [67, 99, 123]),
            (0xfae678, BLACK, [187, 172, 90]),
            (0xc89664, BLACK, [144, 108, 72]),
            (0x000000, WHITE, [57, 57, 57]),
            (0x303030, WHITE, [87, 87, 87]),
            (0x707070, WHITE, [148, 148, 148]),
            (0x808080, WHITE, [88, 88, 88]),
            (0x8b8b8b, WHITE, [97, 97, 97]),
            (0xd0d0d0, WHITE, [148, 148, 148]),
            (0xffffff, WHITE, [148, 148, 148]),
            (0xff0000, WHITE, [179, 0, 0]),
            (0x00ff00, WHITE, [0, 173, 0]),
            (0x0000ff, WHITE, [92, 92, 255]),
            (0xfae678, WHITE, [162, 149, 78]),
            (0x000000, BLUE, [153, 153, 153]),
            (0xc89664, BLUE, [175, 149, 123]),
            (0xffffff, BLUE, [193, 193, 193]),
        ];
        for (thumb, track, expected) in rows {
            let shown = active(gpui::rgb(thumb), gpui::rgb(track));
            let shown = [shown.r, shown.g, shown.b].map(|it| it * 255.);
            let off = shown
                .iter()
                .zip(expected)
                .map(|(a, b)| (a - b as f32).abs());
            let off = off.fold(0., f32::max);
            assert!(off <= 2., "{thumb:06x} on {track:06x}: {shown:?}");
        }
    }

    #[test]
    fn a_clear_track_counts_as_black() {
        let thumb = gpui::rgba(0xc8_96_64_4d);
        let clear = gpui::rgba(0xff_ff_ff_00);
        assert_eq!(
            active(thumb, clear),
            active(gpui::rgb(0xc89664), gpui::rgb(0))
        );
    }

    /// Someone who hides the thumb does not get one under the pointer, but the
    /// faintest one is as clear there as any.
    #[test]
    fn a_thumb_without_a_colour_stays_out_of_sight() {
        for track in [0x00_00_00_00, 0x00_00_ff_33] {
            let shown = |thumb| active(gpui::rgba(thumb), gpui::rgba(track)).a;
            assert_eq!(shown(0xc8_96_64_00), 0.);
            assert_eq!(shown(0xc8_96_64_05), 1.);
        }
    }
}
