//! What the keys do in a dropdown, as Chromium has it on Windows.
//!
//! | Key | Closed | Open |
//! | --- | --- | --- |
//! | Down, Right | next option | Down: next option, Right: nothing |
//! | Up, Left | option before | Up: option before, Left: nothing |
//! | Page Down, Page Up | [`CLOSED_PAGE`] options on | the rows in view less one |
//! | Home, End | first, last option | the same |
//! | a letter | [`TypeAhead`] | [`TypeAhead`] |
//! | Enter | opens | chooses and closes |
//! | Space | opens, or belongs to what is typed | nothing, or belongs to what is typed |
//! | F4 | opens | nothing |
//! | Alt with Up or Down | opens | chooses and closes |
//! | Shift with Enter, Space, F4 or Escape | as without it | as without it |
//! | Control or Alt with Enter | nothing | chooses and closes |
//! | Shift or Control with a key that steps up or down | nothing | as without it |
//! | Escape, Tab | as anywhere else | chooses and closes |
//!
//! Closed, each step is a choice of its own. Open, a step only highlights, and closing chooses. The
//! module `highlight` says which row.

use std::time::{Duration, Instant};

pub(super) const CLOSED_PAGE: usize = 3;
/// A pause this long starts a new search by typing.
const TYPING_PAUSE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Next,
    Previous,
    PageDown,
    PageUp,
    First,
    Last,
}

/// The row that a key leads to in a list with `count` rows. `None` stands before the first.
pub(super) fn step(from: Option<usize>, step: Step, count: usize, page: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let down = |rows: usize| from.map_or(rows - 1, |row| row + rows).min(last);
    let up = |rows| from.map(|row| row.saturating_sub(rows));
    match step {
        Step::Next => Some(down(1)),
        Step::Previous => up(1),
        Step::PageDown => Some(down(page.max(1))),
        Step::PageUp => up(page.max(1)),
        Step::First => Some(0),
        Step::Last => Some(last),
    }
}

/// Finds a row by the letters that a person types.
///
/// One letter, also again and again, leads to the next row that starts with it. Several letters
/// lead to the next row that starts with all of them, which may be the row that is current.
#[derive(Default)]
pub(super) struct TypeAhead {
    typed: String,
    at: Option<Instant>,
}

impl TypeAhead {
    /// Whether a letter would go on with a search instead of starting one.
    pub(super) fn is_going_on(&self, now: Instant) -> bool {
        self.at
            .is_some_and(|at| now.duration_since(at) <= TYPING_PAUSE)
    }

    pub(super) fn find(
        &mut self,
        letters: &str,
        from: Option<usize>,
        names: &[String],
        now: Instant,
    ) -> Option<usize> {
        if !self.is_going_on(now) {
            self.typed.clear();
        }
        self.at = Some(now);
        self.typed.push_str(&letters.to_lowercase());
        let first = self.typed.chars().next()?;
        let (wanted, start) = if self.typed.chars().all(|letter| letter == first) {
            (first.to_string(), from.map_or(0, |row| row + 1))
        } else {
            (self.typed.clone(), from.unwrap_or(0))
        };
        (start..start + names.len())
            .map(|row| row % names.len())
            .find(|&row| names[row].trim_start().to_lowercase().starts_with(&wanted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured in Edge 159 with eleven entries, the first of which is the placeholder.
    #[test]
    fn a_step_leads_where_it_does_in_a_browser() {
        use Step::*;
        let table = [
            (Some(0), Next, 3, Some(1)),
            (Some(10), Next, 3, Some(10)),
            (Some(2), Previous, 3, Some(1)),
            (Some(0), Previous, 3, Some(0)),
            (Some(0), PageDown, 3, Some(3)),
            (Some(9), PageDown, 3, Some(10)),
            (Some(9), PageUp, 3, Some(6)),
            (Some(1), PageUp, 3, Some(0)),
            (Some(0), PageDown, 10, Some(10)),
            (Some(9), PageUp, 10, Some(0)),
            (Some(4), First, 3, Some(0)),
            (Some(4), Last, 3, Some(10)),
            // A placeholder that cannot be chosen is no row, but it is where the steps start.
            (None, Next, 3, Some(0)),
            (None, Previous, 3, None),
            (None, PageDown, 3, Some(2)),
            (None, PageUp, 3, None),
        ];
        for (from, key, page, to) in table {
            assert_eq!(step(from, key, 11, page), to, "{key:?} from {from:?}");
        }
        assert_eq!(step(None, Next, 0, 3), None);
    }

    /// Letters with a `|` for a pause, and the entry that each leads to. A dash is none.
    #[test]
    fn letters_find_what_they_find_in_a_browser() {
        let names = ["Pick", "Alpha", "Nadia", "Nile", "Norway", "Oslo"];
        let places = [
            "Pick",
            "Newark",
            "New Delhi",
            "New York",
            "Nepal",
            "nnn",
            "A b",
            "ab",
        ];
        let table: [(&[&str], usize, &str, &str); 7] = [
            (&names, 0, "nnnn", "2 3 4 2"),
            (&names, 2, "|no|o", "3 4 5"),
            (&names, 5, "zq", "- -"),
            (&names, 1, "p", "0"),
            (&places, 0, "new y", "1 1 1 2 3"),
            (&places, 4, "nnn|nen", "5 1 2 3 3 -"),
            (&places, 3, "a b|ab", "6 6 6 7 7"),
        ];
        for (names, from, letters, found) in table {
            let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            let (mut search, mut now, mut from) = (TypeAhead::default(), Instant::now(), from);
            let mut rows = Vec::new();
            for letter in letters.chars() {
                if letter == '|' {
                    now += Duration::from_millis(1200);
                    continue;
                }
                let row = search.find(&letter.to_string(), Some(from), &names, now);
                rows.push(row.map_or("-".to_owned(), |row| row.to_string()));
                from = row.unwrap_or(from);
            }
            assert_eq!(rows.join(" "), found, "{letters} in {names:?}");
        }
    }
}
