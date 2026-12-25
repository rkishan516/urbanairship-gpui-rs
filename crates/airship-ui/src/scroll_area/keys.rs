//! What the keys of a browser on Windows do in an area that scrolls.

use gpui::{Axis, Modifiers};

/// The key context of what has the focus and leaves the space key to the area
/// around it, as a link does.
pub(crate) const IDLE: &str = "AirshipIdle";

/// What has the focus inside the area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Focused {
    /// The area itself, or something that has no use for the space key.
    Idle,
    Control,
    TextInput,
}

/// How far a key or a part of the bar scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reach {
    Line,
    Page,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Step {
    pub reach: Reach,
    pub is_forward: bool,
}

impl Step {
    /// How many pixels an area scrolls that is `length` long.
    pub fn distance(self, length: f32) -> f32 {
        let distance = match self.reach {
            Reach::Line => 40.,
            Reach::Page => (length * 0.875).floor(),
            Reach::End => f32::INFINITY,
        };
        if self.is_forward { distance } else { -distance }
    }

    pub fn of_key(key: &str, held: Modifiers, axis: Axis, focused: Focused) -> Option<Self> {
        let only = |modifiers: Modifiers| held == modifiers;
        let is_plain = only(Modifiers::none());
        let is_vertical = axis == Axis::Vertical;
        let is_in_text = focused == Focused::TextInput;
        let reach = match key {
            "left" | "right" if !is_vertical && is_plain && !is_in_text => Reach::Line,
            _ if !is_vertical => return None,
            "up" | "down" if is_plain && !is_in_text => Reach::Line,
            "up" | "down" if only(Modifiers::alt()) && !is_in_text => Reach::Page,
            "pageup" | "pagedown" if is_plain => Reach::Page,
            "home" | "end" if (is_plain || only(Modifiers::control())) && !is_in_text => Reach::End,
            "space" if focused == Focused::Idle && (is_plain || only(Modifiers::shift())) => {
                Reach::Page
            }
            _ => return None,
        };
        let is_forward = match key {
            "space" => !held.shift,
            _ => matches!(key, "right" | "down" | "pagedown" | "end"),
        };
        Some(Self { reach, is_forward })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Keystroke;

    /// What `key` scrolls in an area that is 293 pixels long.
    fn distance(key: &'static str, axis: Axis, focused: Focused) -> f32 {
        let key = Keystroke::parse(key).unwrap();
        let step = Step::of_key(&key.key, key.modifiers, axis, focused);
        step.map_or(0., |step| step.distance(293.))
    }

    #[test]
    fn keys_scroll_as_in_a_browser() {
        const END: f32 = f32::INFINITY;
        // With the focus on the area, on a button and in a text input.
        let table = [
            ("down", [40., 40., 0.]),
            ("up", [-40., -40., 0.]),
            ("alt-down", [256., 256., 0.]),
            ("alt-up", [-256., -256., 0.]),
            ("ctrl-down", [0.; 3]),
            ("shift-down", [0.; 3]),
            ("left", [0.; 3]),
            ("right", [0.; 3]),
            ("pagedown", [256.; 3]),
            ("pageup", [-256.; 3]),
            ("home", [-END, -END, 0.]),
            ("end", [END, END, 0.]),
            ("ctrl-home", [-END, -END, 0.]),
            ("ctrl-end", [END, END, 0.]),
            ("space", [256., 0., 0.]),
            ("shift-space", [-256., 0., 0.]),
            ("ctrl-space", [0.; 3]),
            ("alt-space", [0.; 3]),
            ("a", [0.; 3]),
        ];
        for (key, expected) in table {
            let seen = [Focused::Idle, Focused::Control, Focused::TextInput]
                .map(|focused| distance(key, Axis::Vertical, focused));
            assert_eq!(seen, expected, "{key}");
        }
    }

    #[test]
    fn an_area_that_scrolls_sideways_knows_left_and_right() {
        let table = [
            ("right", 40.),
            ("left", -40.),
            ("down", 0.),
            ("pagedown", 0.),
            ("space", 0.),
            ("end", 0.),
        ];
        for (key, expected) in table {
            let seen = distance(key, Axis::Horizontal, Focused::Idle);
            assert_eq!(seen, expected, "{key}");
        }
    }

    #[test]
    fn a_page_is_seven_eighths_of_the_area() {
        let page = Step {
            reach: Reach::Page,
            is_forward: true,
        };
        let measured = [
            (40., 35.),
            (60., 52.),
            (100., 87.),
            (150., 131.),
            (200., 175.),
            (293., 256.),
            (400., 350.),
            (600., 525.),
            (1000., 875.),
        ];
        for (length, expected) in measured {
            assert_eq!(page.distance(length), expected, "{length}");
        }
    }
}
