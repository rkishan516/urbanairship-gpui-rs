//! What a window of our own makes of the mouse, so that GPUI hears over a web view what it hears
//! from Windows beside one.

use std::time::{Duration, Instant};

use gpui::{MouseButton, NavigationDirection, Point, point};

/// What a wheel or a touchpad sends for one notch. A fine one sends parts of it.
const NOTCH: f32 = 120.;

/// How far the user lets a notch scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wheel {
    /// `u32::MAX` for a whole screen, which GPUI takes as that many lines.
    pub lines: u32,
    pub characters: u32,
}

impl Wheel {
    /// From the texts that Windows keeps them as.
    pub fn of(lines: Option<&str>, characters: Option<&str>) -> Self {
        // A whole screen is kept as -1 or as 4294967295.
        let read = |text: Option<&str>| {
            let number = text?.trim().parse::<i64>().ok()?;
            (-1..=i64::from(u32::MAX))
                .contains(&number)
                .then_some(number as u32)
        };
        Self {
            lines: read(lines).unwrap_or(3),
            characters: read(characters).unwrap_or(3),
        }
    }

    /// The lines that a turn by `distance` scrolls. Shift turns an upright wheel sideways.
    pub fn turned(self, distance: i16, has_shift: bool) -> Point<f32> {
        let notches = f32::from(distance) / NOTCH;
        match has_shift {
            true => point(notches * self.characters as f32, 0.),
            false => point(0., notches * self.lines as f32),
        }
    }

    /// The same of a sideways wheel, which counts to the right.
    pub fn turned_sideways(self, distance: i16) -> Point<f32> {
        point(-f32::from(distance) / NOTCH * self.characters as f32, 0.)
    }
}

/// The button at the side of the mouse that a message of Windows names by its number.
pub fn side_button(number: i16) -> Option<MouseButton> {
    match number {
        1 => Some(MouseButton::Navigate(NavigationDirection::Back)),
        2 => Some(MouseButton::Navigate(NavigationDirection::Forward)),
        _ => None,
    }
}

/// How soon and how near a press follows on another one.
#[derive(Debug, Clone, Copy)]
pub struct Reach {
    pub time: Duration,
    /// In pixels of the screen, as the positions are.
    pub width: i32,
    pub height: i32,
}

/// Counts the presses that follow on each other. Windows itself tells only the second one.
#[derive(Debug, Clone, Default)]
pub struct Clicks {
    last: Option<(MouseButton, Point<i32>, Instant)>,
    count: usize,
}

impl Clicks {
    /// Which one a press of `button` at `at` is.
    pub fn pressed(
        &mut self,
        button: MouseButton,
        at: Point<i32>,
        now: Instant,
        reach: Reach,
    ) -> usize {
        let follows = self.last.is_some_and(|(last, place, time)| {
            last == button
                && now.duration_since(time) < reach.time
                && (at.x - place.x).abs() <= reach.width
                && (at.y - place.y).abs() <= reach.height
        });
        self.count = if follows { self.count + 1 } else { 1 };
        self.last = Some((button, at, now));
        self.count
    }

    /// Which one the last press was. The release of any button carries it.
    pub fn count(&self) -> usize {
        self.count
    }
}
