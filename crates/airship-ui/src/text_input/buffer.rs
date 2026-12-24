use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

const UNDO_LIMIT: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    /// Consecutive typing undoes a word at a time.
    Typing,
    /// Consecutive deletions undo together.
    Deleting,
    /// Always an undo step of its own.
    Whole,
}

struct Snapshot {
    text: String,
    selection: Range<usize>,
}

/// The text of an input with its selection, IME composition and undo history.
///
/// All offsets are byte offsets on grapheme boundaries.
#[derive(Default)]
pub(super) struct Buffer {
    text: String,
    selection: Range<usize>,
    /// The cursor is at the start of the selection.
    reversed: bool,
    marked: Option<Range<usize>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<Edit>,
    /// The most Unicode scalar values the text may hold.
    pub(super) max_length: Option<usize>,
    multi_line: bool,
}

impl Buffer {
    pub(super) fn new(multi_line: bool) -> Self {
        Self {
            multi_line,
            ..Self::default()
        }
    }

    pub(super) fn is_multi_line(&self) -> bool {
        self.multi_line
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub(super) fn selected_text(&self) -> &str {
        &self.text[self.selection.clone()]
    }

    pub(super) fn is_reversed(&self) -> bool {
        self.reversed
    }

    /// The range that an IME is still composing.
    pub(super) fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub(super) fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn anchor(&self) -> usize {
        if self.reversed {
            self.selection.end
        } else {
            self.selection.start
        }
    }

    /// Replaces everything and forgets the history.
    pub(super) fn reset(&mut self, text: &str) {
        self.text.clear();
        self.marked = None;
        self.text = self.fit(text, &(0..0));
        self.selection = self.text.len()..self.text.len();
        self.reversed = false;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
    }

    pub(super) fn select(&mut self, anchor: usize, cursor: usize) {
        self.selection = anchor.min(cursor)..anchor.max(cursor);
        self.reversed = cursor < anchor;
        self.last_edit = None;
    }

    pub(super) fn move_to(&mut self, offset: usize) {
        self.select(offset, offset);
    }

    pub(super) fn select_to(&mut self, offset: usize) {
        self.select(self.anchor(), offset);
    }

    /// Replaces `range` and puts the cursor after the new text. Returns whether anything changed.
    pub(super) fn replace(&mut self, range: Range<usize>, new: &str, edit: Edit) -> bool {
        let new = self.fit(new, &range);
        if new.is_empty() && range.is_empty() {
            self.marked = None;
            return false;
        }
        if self.marked.take().is_none() && !self.continues(edit, &new, range.start) {
            self.remember();
        }
        self.redo.clear();
        self.text.replace_range(range.clone(), &new);
        self.move_to(range.start + new.len());
        self.last_edit = Some(edit);
        true
    }

    /// Replaces `range` with text that an IME is still composing.
    ///
    /// The length limit applies once the composition ends.
    pub(super) fn compose(
        &mut self,
        range: Range<usize>,
        new: &str,
        selected: Option<Range<usize>>,
    ) {
        if self.marked.is_none() {
            self.remember();
            self.redo.clear();
        }
        self.text.replace_range(range.clone(), new);
        let start = range.start;
        self.marked = (!new.is_empty()).then(|| start..start + new.len());
        let selected = selected.unwrap_or(new.len()..new.len());
        self.select(start + selected.start, start + selected.end);
    }

    /// Ends the composition and keeps as much of its text as fits.
    pub(super) fn commit(&mut self) -> bool {
        let Some(range) = self.marked.clone() else {
            return false;
        };
        let composed = self.text[range.clone()].to_owned();
        let kept = self.fit(&composed, &range);
        self.marked = None;
        self.last_edit = None;
        if kept == composed {
            return false;
        }
        self.text.replace_range(range.clone(), &kept);
        self.move_to(range.start + kept.len());
        true
    }

    pub(super) fn undo(&mut self) -> bool {
        self.marked = None;
        while let Some(snapshot) = self.undo.pop() {
            if snapshot.text != self.text {
                let current = self.restore(snapshot);
                self.redo.push(current);
                return true;
            }
        }
        false
    }

    pub(super) fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo.pop() else {
            return false;
        };
        let current = self.restore(snapshot);
        self.undo.push(current);
        true
    }

    fn restore(&mut self, snapshot: Snapshot) -> Snapshot {
        let current = Snapshot {
            text: std::mem::replace(&mut self.text, snapshot.text),
            selection: self.selection.clone(),
        };
        self.select(snapshot.selection.start, snapshot.selection.end);
        current
    }

    fn remember(&mut self) {
        if self.undo.len() == UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.undo.push(Snapshot {
            text: self.text.clone(),
            selection: self.selection.clone(),
        });
    }

    fn continues(&self, edit: Edit, new: &str, at: usize) -> bool {
        if edit == Edit::Whole || self.last_edit != Some(edit) {
            return false;
        }
        let starts_word =
            self.text[..at].ends_with(char::is_whitespace) && !new.starts_with(char::is_whitespace);
        edit == Edit::Deleting || !starts_word
    }

    /// What of `new` may stand in place of `range`.
    fn fit(&self, new: &str, range: &Range<usize>) -> String {
        let mut new = new.replace("\r\n", "\n").replace('\r', "\n");
        if !self.multi_line {
            new = new.replace(['\n', '\t'], " ");
        }
        new.retain(|c| !c.is_control() || c == '\n' || c == '\t');
        let Some(max) = self.max_length else {
            return new;
        };
        let kept = self.text.chars().count() - self.text[range.clone()].chars().count();
        let mut room = max.saturating_sub(kept);
        let end = new
            .grapheme_indices(true)
            .find_map(|(ix, grapheme)| {
                let length = grapheme.chars().count();
                if length > room {
                    return Some(ix);
                }
                room -= length;
                None
            })
            .unwrap_or(new.len());
        new.truncate(end);
        new
    }

    /// The last place at or before `offset` that the cursor can be at. `offset`
    /// can be from another text.
    pub(super) fn nearest(&self, offset: usize) -> usize {
        if offset >= self.text.len() {
            return self.text.len();
        }
        self.text
            .grapheme_indices(true)
            .map(|(ix, _)| ix)
            .take_while(|ix| *ix <= offset)
            .last()
            .unwrap_or(0)
    }

    pub(super) fn previous_grapheme(&self, offset: usize) -> usize {
        self.text[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(ix, _)| ix)
    }

    pub(super) fn next_grapheme(&self, offset: usize) -> usize {
        self.text[offset..]
            .graphemes(true)
            .next()
            .map_or(offset, |grapheme| offset + grapheme.len())
    }

    /// The start of the word before `offset`.
    pub(super) fn previous_word(&self, offset: usize) -> usize {
        self.text[..offset]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(ix, _)| ix)
    }

    /// The end of the word after `offset`.
    pub(super) fn next_word(&self, offset: usize) -> usize {
        self.text[offset..]
            .unicode_word_indices()
            .next()
            .map_or(self.text.len(), |(ix, word)| offset + ix + word.len())
    }

    /// The word, or run of spaces or punctuation, around `offset`.
    pub(super) fn word_at(&self, offset: usize) -> Range<usize> {
        let line = self.line_at(offset);
        self.text[line.clone()]
            .split_word_bound_indices()
            .map(|(ix, word)| line.start + ix..line.start + ix + word.len())
            .take_while(|word| word.start <= offset)
            .last()
            .unwrap_or(offset..offset)
    }

    /// The hard line around `offset`, without its newline.
    pub(super) fn line_at(&self, offset: usize) -> Range<usize> {
        let start = self.text[..offset].rfind('\n').map_or(0, |ix| ix + 1);
        let end = self.text[offset..]
            .find('\n')
            .map_or(self.text.len(), |ix| offset + ix);
        start..end
    }

    pub(super) fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        offset_to_utf16(&self.text, range.start)..offset_to_utf16(&self.text, range.end)
    }

    pub(super) fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = offset_from_utf16(&self.text, range.start);
        start..offset_from_utf16(&self.text, range.end).max(start)
    }
}

pub(super) fn offset_to_utf16(text: &str, offset: usize) -> usize {
    text[..offset].encode_utf16().count()
}

/// Clamps to the text and rounds up to a character boundary.
pub(super) fn offset_from_utf16(text: &str, offset: usize) -> usize {
    let mut units = 0;
    text.char_indices()
        .find_map(|(ix, c)| {
            let here = units;
            units += c.len_utf16();
            (here >= offset).then_some(ix)
        })
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> Buffer {
        let mut buffer = Buffer::default();
        buffer.reset(text);
        buffer
    }

    fn typed(buffer: &mut Buffer, text: &str) {
        for grapheme in text.graphemes(true) {
            buffer.replace(buffer.selection(), grapheme, Edit::Typing);
        }
    }

    #[test]
    fn moves_by_grapheme_and_word() {
        let buffer = buffer("a 👩‍👩‍👧 né, wörld");
        let end_of_family = 2 + "👩‍👩‍👧".len();
        assert_eq!(buffer.next_grapheme(2), end_of_family);
        assert_eq!(buffer.previous_grapheme(end_of_family), 2);
        assert_eq!(
            buffer.previous_word(buffer.text().len()),
            buffer.text().find('w').unwrap()
        );
        assert_eq!(
            buffer.next_word(end_of_family),
            buffer.text().find(',').unwrap()
        );
    }

    #[test]
    fn utf16_offsets_round_trip_and_clamp() {
        let buffer = buffer("é😀x");
        assert_eq!(buffer.range_to_utf16(&(2..6)), 1..3);
        assert_eq!(buffer.range_from_utf16(&(1..3)), 2..6);
        assert_eq!(buffer.range_from_utf16(&(3..99)), 6..7);
    }

    #[test]
    fn undo_steps_are_words_and_redo_restores_them() {
        let mut buffer = buffer("");
        typed(&mut buffer, "hello big world");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "hello big ");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "hello ");
        assert!(buffer.redo());
        assert_eq!(buffer.text(), "hello big ");
        typed(&mut buffer, "x");
        assert!(!buffer.redo());
    }

    #[test]
    fn a_composition_is_one_undo_step() {
        let mut buffer = buffer("ab");
        buffer.compose(2..2, "n", None);
        buffer.compose(2..3, "ni", None);
        buffer.replace(2..4, "你", Edit::Typing);
        assert_eq!(buffer.text(), "ab你");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "ab");
        assert!(!buffer.undo());
    }

    #[test]
    fn a_cancelled_composition_leaves_nothing_to_undo() {
        let mut buffer = buffer("ab");
        buffer.compose(2..2, "n", None);
        buffer.compose(2..3, "", None);
        assert_eq!(buffer.marked(), None);
        assert!(!buffer.undo());
    }

    #[test]
    fn max_length_truncates_pastes_and_committed_compositions() {
        let mut buffer = buffer("");
        buffer.max_length = Some(4);
        buffer.replace(0..0, "abcdef", Edit::Whole);
        assert_eq!(buffer.text(), "abcd");
        buffer.replace(1..3, "xyz", Edit::Whole);
        assert_eq!(buffer.text(), "axyd");
        buffer.compose(4..4, "long", None);
        assert!(buffer.commit());
        assert_eq!(buffer.text(), "axyd");
    }

    #[test]
    fn max_length_never_splits_a_grapheme() {
        let mut buffer = buffer("");
        buffer.max_length = Some(3);
        buffer.replace(0..0, "a👩‍👩‍👧", Edit::Whole);
        assert_eq!(buffer.text(), "a");
    }

    #[test]
    fn line_breaks_are_normalised() {
        let mut one = buffer("");
        one.replace(0..0, "a\r\nb\tc\u{8}", Edit::Whole);
        assert_eq!(one.text(), "a b c");
        let mut many = Buffer::new(true);
        many.replace(0..0, "a\r\nb\rc", Edit::Whole);
        assert_eq!(many.text(), "a\nb\nc");
    }
}
