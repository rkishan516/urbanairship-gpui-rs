//! What a selection covers, without any drawing.
//!
//! The rules are those of a browser on Windows that shows the Web SDK's page.

use std::ops::Range;

use airship_layout::model::NodeId;
use gpui::SharedString;
use unicode_segmentation::UnicodeSegmentation;

/// How wide the belt inside each edge of a scroll area is in which a drag scrolls it.
const BELT: f32 = 20.;

/// How far a frame scrolls an area from `ends.start` to `ends.end` while a drag that selects
/// is held at `pointer`. A pointer is a pixel wide, so it is in the belt at the end by one more.
pub(crate) fn pull(pointer: f32, ends: Range<f32>) -> f32 {
    let back = (pointer - ends.start - BELT).min(0.);
    let on = (pointer + 1. - ends.end + BELT).max(0.);
    back + on
}

/// Something that text is selected across, in the order of the scene.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    pub node: NodeId,
    pub kind: PartKind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PartKind {
    Words(SharedString),
    /// The label of a button. It cannot be selected, and copied text does not mention it.
    Aside,
    /// Something without text that copied text has an empty line for.
    Blank,
}

impl Part {
    fn text(&self) -> &str {
        match &self.kind {
            PartKind::Words(text) => text,
            PartKind::Aside | PartKind::Blank => "",
        }
    }

    pub fn is_words(&self) -> bool {
        matches!(self.kind, PartKind::Words(_))
    }
}

/// A place between two characters of a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub part: usize,
    pub offset: usize,
}

/// What the pointer is at: the nearest place, and the character under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Spot {
    pub place: Place,
    pub under: Option<usize>,
}

impl From<Place> for Spot {
    fn from(place: Place) -> Self {
        Self { place, under: None }
    }
}

/// What a selection grows by: one click, two, or more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    Character,
    Word,
    Line,
}

impl Unit {
    pub fn of_clicks(count: usize) -> Self {
        match count {
            0 | 1 => Self::Character,
            2 => Self::Word,
            _ => Self::Line,
        }
    }

    /// The word or line at a spot.
    fn around(self, spot: Spot, parts: &[Part]) -> Range<Place> {
        let Place { part, offset } = spot.place;
        let text = parts[part].text();
        let at = spot.under.unwrap_or(offset);
        let within = |range: Range<usize>| {
            let place = |offset| Place { part, offset };
            place(range.start)..place(range.end)
        };
        match self {
            Self::Character => spot.place..spot.place,
            Self::Word => within(word_at(text, at)),
            Self::Line => {
                let start = text[..at].rfind('\n').map_or(0, |ix| ix + 1);
                if let Some(end) = text[at..].find('\n') {
                    return within(start..at + end + 1);
                }
                let mut line = within(start..text.len());
                let is_line = |part: &Part| part.kind != PartKind::Aside;
                if let Some(next) = parts[part + 1..].iter().position(is_line) {
                    line.end = Place {
                        part: part + 1 + next,
                        offset: 0,
                    };
                }
                line
            }
        }
    }
}

fn word_at(text: &str, at: usize) -> Range<usize> {
    let words = text.split_word_bound_indices();
    let before = words.take_while(|(ix, _)| *ix <= at).last();
    before.map_or(0..0, |(ix, word)| ix..ix + word.len())
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Selection {
    unit: Unit,
    anchor: Spot,
    head: Spot,
    /// Where in its part it began, which stays when a drag moves the anchor.
    pressed: usize,
    /// Whether it went on after the clicks that began it.
    is_extended: bool,
}

impl Selection {
    pub fn new(unit: Unit, spot: Spot) -> Self {
        // Clicks beside the text find no word.
        let unit = match (unit, spot.under) {
            (Unit::Word, None) => Unit::Character,
            _ => unit,
        };
        Self {
            unit,
            anchor: spot,
            head: spot,
            pressed: spot.place.offset,
            is_extended: false,
        }
    }

    /// All text of the scene.
    pub fn all(parts: &[Part]) -> Option<Self> {
        let first = parts.iter().position(Part::is_words)?;
        let last = parts.iter().rposition(Part::is_words)?;
        let place = |part, offset| Spot::from(Place { part, offset });
        Some(Self {
            unit: Unit::Character,
            anchor: place(first, 0),
            head: place(last, parts[last].text().len()),
            pressed: 0,
            is_extended: true,
        })
    }

    pub fn extend_to(&mut self, spot: Spot) {
        self.anchor.place.offset = self.pressed;
        self.head = spot;
        self.is_extended = true;
    }

    /// Follows the mouse. `ends` says what a drag between two places of one part selects.
    pub fn drag_to(&mut self, spot: Spot, ends: impl FnOnce(usize, usize) -> (usize, usize)) {
        self.extend_to(spot);
        let (anchor, head) = (&mut self.anchor.place, &mut self.head.place);
        if self.unit == Unit::Character && anchor.part == head.part {
            (anchor.offset, head.offset) = ends(anchor.offset, head.offset);
        }
    }

    /// The selected places. It is empty after a click.
    pub fn range(&self, parts: &[Part]) -> Range<Place> {
        let anchor = self.unit.around(self.anchor, parts);
        if self.unit == Unit::Word && !self.is_extended {
            // Two clicks take the spaces after the word too.
            let Place { part, offset } = anchor.end;
            let text = &parts[part].text()[offset..];
            let after = text.split_word_bounds().next();
            let is_space = |it: &&str| !it.contains('\n') && it.trim().is_empty();
            let is_word = !parts[part].text()[anchor.start.offset..offset]
                .trim()
                .is_empty();
            let spaces = after.filter(is_space).filter(|_| is_word);
            let offset = offset + spaces.map_or(0, str::len);
            return anchor.start..Place { part, offset };
        }
        let head = self.unit.around(self.head, parts);
        anchor.start.min(head.start)..anchor.end.max(head.end)
    }

    pub fn covers(&self, spot: Spot, parts: &[Part]) -> bool {
        let Some(offset) = spot.under else {
            return false;
        };
        self.range(parts).contains(&Place {
            offset,
            ..spot.place
        })
    }

    /// What is selected of one part, if it has text.
    pub fn in_part(&self, part: usize, parts: &[Part]) -> Option<Range<usize>> {
        let Range { start, end } = self.range(parts);
        if part < start.part || part > end.part {
            return None;
        }
        let from = if part == start.part { start.offset } else { 0 };
        let to = if part == end.part {
            end.offset
        } else {
            parts[part].text().len()
        };
        (from < to).then_some(from..to)
    }

    /// The text to copy, with a line for each part.
    pub fn text(&self, parts: &[Part]) -> String {
        let range = self.range(parts);
        if range.is_empty() {
            return String::new();
        }
        let lines = (range.start.part..=range.end.part).filter_map(|ix| {
            if parts[ix].kind == PartKind::Aside {
                return None;
            }
            let selected = self.in_part(ix, parts).unwrap_or(0..0);
            Some(&parts[ix].text()[selected])
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// The same selection when the scene consists of `new` parts, or `None` if the text at one
    /// of its ends is gone or another.
    pub fn moved(&self, old: &[Part], new: &[Part]) -> Option<Self> {
        let find = |spot: Spot| {
            let part = new.iter().position(|it| *it == old[spot.place.part])?;
            let place = Place { part, ..spot.place };
            Some(Spot { place, ..spot })
        };
        Some(Self {
            anchor: find(self.anchor)?,
            head: find(self.head)?,
            ..*self
        })
    }
}

#[cfg(test)]
mod tests {
    use airship_layout::model::AirshipLayout;
    use serde_json::json;

    use super::*;

    /// "One two", a label button, a field, and "Three\nfour".
    fn parts() -> Vec<Part> {
        // Only a layout makes ids.
        let items = vec![
            json!({ "size": { "width": "auto", "height": "auto" },
            "view": { "type": "empty_view" } });
            4
        ];
        let layout = json!({
            "version": 1,
            "presentation": { "type": "modal", "default_placement": {
                "size": { "width": "100%", "height": "100%" } } },
            "view": { "type": "linear_layout", "direction": "vertical", "items": items },
        });
        let layout = AirshipLayout::from_value(layout).unwrap();
        let kinds = [
            PartKind::Words("One two".into()),
            PartKind::Aside,
            PartKind::Blank,
            PartKind::Words("Three\nfour".into()),
        ];
        let views = layout.view.children().into_iter();
        let parts = views.zip(kinds).map(|(view, kind)| Part {
            node: view.id,
            kind,
        });
        parts.collect()
    }

    fn spot(part: usize, under: usize) -> Spot {
        let offset = under;
        Spot {
            place: Place { part, offset },
            under: Some(under),
        }
    }

    #[test]
    fn a_selection_grows_by_what_was_clicked() {
        let parts = parts();
        let cases = [
            (1, spot(0, 1), None, ""),
            (1, spot(0, 1), Some(spot(0, 5)), "ne t"),
            (1, spot(0, 4), Some(spot(3, 2)), "two\n\nTh"),
            (1, spot(3, 2), Some(spot(0, 4)), "two\n\nTh"),
            (1, spot(0, 4), Some(spot(2, 0)), "two\n"),
            (2, spot(0, 1), None, "One "),
            (2, spot(0, 1), Some(spot(0, 2)), "One"),
            (2, spot(0, 3), None, " "),
            (2, spot(0, 5), None, "two"),
            (2, spot(3, 1), None, "Three"),
            (2, spot(3, 1), Some(spot(0, 5)), "two\n\nThree"),
            (3, spot(0, 1), None, "One two\n"),
            (3, spot(3, 1), None, "Three\n"),
            (3, spot(3, 7), None, "four"),
            (3, spot(3, 7), Some(spot(3, 1)), "Three\nfour"),
        ];
        for (clicks, from, to, text) in cases {
            let mut selection = Selection::new(Unit::of_clicks(clicks), from);
            if let Some(to) = to {
                selection.extend_to(to);
            }
            assert_eq!(selection.text(&parts), text, "{clicks}: {from:?} {to:?}");
        }
    }

    #[test]
    fn two_clicks_beside_the_text_select_nothing() {
        let beside = Spot::from(Place { part: 0, offset: 7 });
        let selection = Selection::new(Unit::Word, beside);
        assert!(selection.range(&parts()).is_empty());
    }

    #[test]
    fn a_selection_stays_with_its_text() {
        let old = parts();
        let mut selection = Selection::new(Unit::Character, spot(0, 4));
        selection.extend_to(spot(3, 2));
        let mut new = old[1..].to_vec();
        assert_eq!(selection.moved(&old, &new), None);
        new = old.clone();
        new.remove(1);
        let moved = selection.moved(&old, &new).unwrap();
        assert_eq!(moved.text(&new), "two\n\nTh");
    }
}
