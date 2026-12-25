use airship_webview::mouse::Wheel;
use gpui::point;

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
