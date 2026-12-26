//! Text of both directions for GPUI, which has the system lay out every text as one from left to
//! right. The system does not know the rule for brackets (N0 of UAX #9), so the places of all
//! characters are worked out before and written into the text.

use std::ops::Range;

use unicode_bidi::Level;

/// What follows, up to the [`BACK`] that belongs to it, runs from left to right whatever it is.
const LEFT_TO_RIGHT: char = '\u{202d}';
const RIGHT_TO_LEFT: char = '\u{202e}';
const BACK: char = '\u{202c}';
/// Takes no room and has no direction.
const NOTHING: &str = "\u{200b}";

/// Characters that change the direction of others, all as long as [`NOTHING`].
fn is_control(character: char) -> bool {
    matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A text with characters between its parts that put each part on its level.
#[derive(Default)]
pub(crate) struct Levelled {
    pub(crate) text: String,
    /// Where each part starts in `text`, and its place in the text without those characters.
    parts: Vec<(usize, Range<usize>)>,
    depth: u8,
}

impl Levelled {
    /// `levels` has the level of each byte of `text`.
    pub(crate) fn new(text: &str, levels: &[Level]) -> Self {
        // Without the first one, characters on level 0 would still follow those beside them.
        let mut levelled = Self {
            text: LEFT_TO_RIGHT.into(),
            ..Self::default()
        };
        let mut start = 0;
        for part in levels.chunk_by(|a, b| a == b) {
            let end = start + part.len();
            levelled.go_to(part[0]);
            levelled.keep(start..end, &text[start..end]);
            start = end;
        }
        // The system moves blanks at the very end to the right.
        if levels.last().is_some_and(Level::is_rtl) {
            levelled.text.push('\u{200f}');
        }
        levelled
    }

    fn go_to(&mut self, level: Level) {
        while self.depth > level.number() {
            self.depth -= 1;
            self.text.push(BACK);
        }
        while self.depth < level.number() {
            self.depth += 1;
            let is_rtl = self.depth % 2 == 1;
            self.text
                .push(if is_rtl { RIGHT_TO_LEFT } else { LEFT_TO_RIGHT });
        }
    }

    fn keep(&mut self, place: Range<usize>, part: &str) {
        self.parts.push((self.text.len(), place));
        // The system puts a tab where it stands in a text from left to right, but not a blank.
        let part = part.replace('\t', " ").replace(is_control, NOTHING);
        self.text.push_str(&part);
    }

    /// The place in the text without the added characters, or `None` for one of those.
    pub(crate) fn place(&self, index: usize) -> Option<usize> {
        let after = self.parts.partition_point(|(start, _)| *start <= index);
        let (start, part) = &self.parts[after.checked_sub(1)?];
        let at = part.start + (index - start);
        (at < part.end).then_some(at)
    }
}
