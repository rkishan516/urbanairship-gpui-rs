use std::time::{Duration, Instant};

use airship_webview::mouse::{Clicks, Reach, Wheel, side_button};
use gpui::{MouseButton, NavigationDirection, point};

const USUAL: Wheel = Wheel {
    lines: 3,
    characters: 3,
};

#[test]
fn a_wheel_scrolls_as_far_as_the_user_set_it() {
    let own = Wheel {
        lines: 5,
        characters: 2,
    };
    for (wheel, distance, has_shift, lines) in [
        (USUAL, 120, false, point(0., 3.)),
        (USUAL, -120, false, point(0., -3.)),
        (USUAL, -360, false, point(0., -9.)),
        (own, -120, false, point(0., -5.)),
        (own, -120, true, point(-2., 0.)),
        // A touchpad sends parts of a notch.
        (USUAL, -4, false, point(0., -0.1)),
        (USUAL, 40, true, point(1., 0.)),
    ] {
        let turned = wheel.turned(distance, has_shift);
        let off = (turned - lines).map(f32::abs);
        assert!(
            off.x < 1e-6 && off.y < 1e-6,
            "{wheel:?} {distance} {has_shift}: {turned:?}"
        );
    }
}

#[test]
fn a_sideways_wheel_scrolls_by_characters() {
    let own = Wheel {
        lines: 5,
        characters: 2,
    };
    for (distance, x) in [(120, -2.), (-120, 2.), (60, -1.)] {
        assert_eq!(own.turned_sideways(distance), point(x, 0.));
    }
    assert!(USUAL.turned_sideways(i16::MIN).x > 0.);
}

#[test]
fn the_settings_of_a_wheel_are_read_as_windows_keeps_them() {
    let of = |lines, characters| {
        let wheel = Wheel::of(lines, characters);
        (wheel.lines, wheel.characters)
    };
    for (lines, characters, wheel) in [
        (Some("3"), Some("3"), (3, 3)),
        (Some("10"), Some("1"), (10, 1)),
        (Some("0"), Some("0"), (0, 0)),
        (Some("-1"), None, (u32::MAX, 3)),
        (Some("4294967295"), Some(" 4 "), (u32::MAX, 4)),
        (None, None, (3, 3)),
        (Some("many"), Some("-7"), (3, 3)),
    ] {
        assert_eq!(of(lines, characters), wheel, "{lines:?} {characters:?}");
    }
}

#[test]
fn presses_count_while_they_follow_on_each_other() {
    let reach = Reach {
        time: Duration::from_millis(500),
        width: 4,
        height: 2,
    };
    let back = side_button(1).unwrap();
    let left = MouseButton::Left;
    let start = Instant::now();
    let mut clicks = Clicks::default();
    assert_eq!(clicks.count(), 0);
    for (what, button, (x, y), at, count) in [
        ("the first", left, (10, 10), 0, 1),
        ("the second", left, (14, 12), 400, 2),
        ("counted from the last", left, (18, 10), 800, 3),
        ("too late", left, (18, 10), 1300, 1),
        ("another button", back, (18, 10), 1400, 1),
        ("that one again", back, (18, 10), 1500, 2),
        ("too far to the left", back, (13, 10), 1600, 1),
        ("too far below", back, (13, 13), 1700, 1),
    ] {
        let now = start + Duration::from_millis(at);
        assert_eq!(
            clicks.pressed(button, point(x, y), now, reach),
            count,
            "{what}"
        );
        assert_eq!(clicks.count(), count, "{what}");
    }
}

#[test]
fn the_buttons_at_the_side_go_back_and_forward() {
    let to = |way| Some(MouseButton::Navigate(way));
    assert_eq!(side_button(1), to(NavigationDirection::Back));
    assert_eq!(side_button(2), to(NavigationDirection::Forward));
    assert_eq!(side_button(3), None);
}
