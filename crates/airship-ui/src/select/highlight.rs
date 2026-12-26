//! Which row of an open list is highlighted and what closing the list chooses, as Chromium has it
//! on Windows, also when rows come and go meanwhile.
//!
//! | | |
//! | --- | --- |
//! | Highlight | stays in its row, whatever stands there now, and goes for good with that row |
//! | Enter, Tab | choose the highlighted row, and nothing without one |
//! | Escape, a press elsewhere, Alt with Up or Down | choose the row that a key led to last, whatever stands there now, and nothing if no key moved the highlight. If that row is gone, no option is chosen any more |
//! | Up, Down, Page Up, Page Down without a highlight | start at the row where the list opened. If that is gone too, they come in from above or below |
//! | a letter without a highlight | searches from the first row on |

use super::keys::{Step, step};

pub(super) struct Highlight {
    /// `None` if nothing was chosen and no row says so.
    opened_at: Option<usize>,
    row: Option<usize>,
    /// The row that a key led to last. The mouse only highlights.
    reached: Option<usize>,
}

impl Highlight {
    pub(super) fn new(opened_at: Option<usize>) -> Self {
        Self {
            opened_at,
            row: opened_at,
            reached: None,
        }
    }

    pub(super) fn row(&self) -> Option<usize> {
        self.row
    }

    pub(super) fn reached(&self) -> Option<usize> {
        self.reached
    }

    /// Follows the mouse. Says whether that is another row.
    pub(super) fn point_at(&mut self, row: usize) -> bool {
        self.row.replace(row) != Some(row)
    }

    /// Follows a key. One that leads nowhere else counts as none.
    pub(super) fn go_to(&mut self, row: usize) {
        if self.point_at(row) {
            self.reached = Some(row);
        }
    }

    /// The list has `count` rows now.
    pub(super) fn rows_changed(&mut self, count: usize) {
        self.row.take_if(|row| *row >= count);
    }

    /// The row that `key` leads to, if it leads anywhere.
    pub(super) fn after(&self, key: Step, count: usize, page: usize) -> Option<usize> {
        let is_up = matches!(key, Step::Previous | Step::PageUp);
        let from = self.row.or(match self.opened_at {
            Some(row) if row >= count => is_up.then_some(count),
            opened_at => opened_at,
        });
        let is_jump = matches!(key, Step::First | Step::Last);
        step(from, key, count, page).filter(|row| is_jump || from != Some(*row))
    }

    /// The row that a search by letters starts from.
    pub(super) fn search_from(&self) -> Option<usize> {
        self.row.or(self.opened_at.map(|_| 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE: char = 'm';

    /// Follows letters for keys, `m` for the mouse on row 4 and a digit for a new count of rows.
    fn follow(highlight: &mut Highlight, keys: &str) {
        let mut count = 6;
        for key in keys.chars() {
            let key = match key {
                MOUSE => {
                    highlight.point_at(4);
                    continue;
                }
                '0'..='9' => {
                    count = key as usize - '0' as usize;
                    highlight.rows_changed(count);
                    continue;
                }
                'd' => Step::Next,
                'u' => Step::Previous,
                'D' => Step::PageDown,
                'U' => Step::PageUp,
                'h' => Step::First,
                'e' => Step::Last,
                _ => unreachable!("{key}"),
            };
            if let Some(row) = highlight.after(key, count, 5) {
                highlight.go_to(row);
            }
        }
    }

    /// Measured in the popup of Edge 159 with six rows, opened with the row of 2 chosen: the rows
    /// that enter and escape choose.
    #[test]
    fn closing_chooses_the_rows_that_it_does_in_a_browser() {
        for (keys, enter, escape) in [
            ("", Some(2), None),
            ("d", Some(3), Some(3)),
            ("du", Some(2), Some(2)),
            ("m", Some(4), None),
            ("dm", Some(4), Some(3)),
            ("mu", Some(3), Some(3)),
            // A key at the end of the list leads nowhere.
            ("m5d", Some(4), None),
            ("m5e", Some(4), None),
            ("m5D", Some(4), None),
            ("d5dd", Some(4), Some(4)),
            // The highlighted row is gone.
            ("d3", None, Some(3)),
            ("m3", None, None),
            ("2", None, None),
            // The row where the list opened is still there.
            ("ddd5d", Some(3), Some(3)),
            ("ddd5u", Some(1), Some(1)),
            ("ddd5D", Some(4), Some(4)),
            ("ddd5U", Some(0), Some(0)),
            ("ddd5h", Some(0), Some(0)),
            ("ddd5e", Some(4), Some(4)),
            ("dd4d", Some(3), Some(3)),
            ("dd3d", None, Some(4)),
            ("dd3e", Some(2), Some(2)),
            ("m4d", Some(3), Some(3)),
            // That is gone too.
            ("2d", Some(0), Some(0)),
            ("2u", Some(1), Some(1)),
            ("ddd2d", Some(0), Some(0)),
            ("ddd2u", Some(1), Some(1)),
            ("ddd2D", Some(1), Some(1)),
            ("ddd2U", Some(0), Some(0)),
            ("1d", Some(0), Some(0)),
            ("1u", Some(0), Some(0)),
            ("0d", None, None),
            // More rows do not bring the highlight back.
            ("dd36", None, Some(4)),
            ("dd06", None, Some(4)),
            ("dd26d", Some(3), Some(3)),
            ("dd26u", Some(1), Some(1)),
        ] {
            let mut highlight = Highlight::new(Some(2));
            follow(&mut highlight, keys);
            let chosen = (highlight.row(), highlight.reached());
            assert_eq!(chosen, (enter, escape), "{keys}");
        }
    }

    #[test]
    fn letters_search_from_the_highlight_or_from_the_first_row() {
        for (opened_at, keys, from) in [
            (Some(2), "", Some(2)),
            (Some(2), "d", Some(3)),
            (Some(2), "ddd5", Some(0)),
            (Some(2), "ddd2", Some(0)),
            (None, "", None),
        ] {
            let mut highlight = Highlight::new(opened_at);
            follow(&mut highlight, keys);
            assert_eq!(highlight.search_from(), from, "{keys}");
        }
    }
}
