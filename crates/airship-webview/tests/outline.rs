use airship_gpui::scene_view::HostPatch;
use airship_webview::outline::{Area, Outline};
use gpui::{Bounds, Corners, Pixels, bounds, point, px, size};

fn place(left: f32, top: f32, width: f32, height: f32) -> Bounds<Pixels> {
    bounds(point(px(left), px(top)), size(px(width), px(height)))
}

fn patch(bounds: Bounds<Pixels>) -> HostPatch {
    HostPatch {
        bounds,
        visible: bounds,
        corners: Corners::default(),
    }
}

fn round(bounds: Bounds<Pixels>, radius: f32) -> HostPatch {
    HostPatch {
        corners: Corners::all(px(radius)),
        ..patch(bounds)
    }
}

#[test]
fn a_web_view_that_nothing_touches_shows_whole() {
    let web = patch(place(10.3, 20.7, 300.5, 200.));
    assert_eq!(Outline::of(&web, &[], 1.25), None);
}

#[test]
fn a_button_over_a_web_view_leaves_a_hole() {
    let web = patch(place(100., 50., 300., 200.));
    let close = patch(place(352., 50., 48., 48.));
    let outline = Outline::of(&web, &[close], 1.).unwrap();
    assert!(!outline.shows_at(252, 0));
    assert!(!outline.shows_at(299, 47));
    assert!(outline.shows_at(251, 0));
    assert!(outline.shows_at(299, 48));
}

#[test]
fn a_hole_is_where_the_screen_shows_the_button() {
    let web = patch(place(100., 50., 300., 200.));
    let close = patch(place(352., 50., 48., 48.));
    let outline = Outline::of(&web, &[close], 1.5).unwrap();
    let hole = Area {
        left: 378,
        top: 0,
        right: 450,
        bottom: 72,
    };
    assert_eq!(outline.holes, [hole]);
}

#[test]
fn a_hole_is_as_round_as_what_is_in_it() {
    let web = patch(place(0., 0., 300., 200.));
    let disc = round(place(100., 100., 28., 28.), 14.);
    let outline = Outline::of(&web, &[disc], 1.).unwrap();
    assert!(!outline.shows_at(114, 114));
    assert!(!outline.shows_at(114, 100));
    assert!(outline.shows_at(100, 100));
    assert!(outline.shows_at(127, 127));
}

#[test]
fn only_the_part_of_a_button_that_shows_leaves_a_hole() {
    let web = patch(place(0., 0., 300., 200.));
    let half = HostPatch {
        visible: place(0., 0., 300., 20.),
        ..patch(place(100., 0., 40., 40.))
    };
    let outline = Outline::of(&web, &[half], 1.).unwrap();
    assert!(!outline.shows_at(110, 19));
    assert!(outline.shows_at(110, 20));
}

#[test]
fn a_web_view_in_a_round_frame_is_round() {
    let web = round(place(40., 40., 200., 100.), 20.);
    let outline = Outline::of(&web, &[], 1.).unwrap();
    for (x, y) in [(0, 0), (199, 0), (0, 99), (199, 99), (5, 5)] {
        assert!(!outline.shows_at(x, y), "{x}, {y}");
    }
    for (x, y) in [(20, 0), (0, 20), (100, 50), (6, 6), (199, 79)] {
        assert!(outline.shows_at(x, y), "{x}, {y}");
    }
}

#[test]
fn only_the_corners_that_are_round_are_cut() {
    let web = HostPatch {
        corners: Corners {
            top_left: px(20.),
            top_right: px(20.),
            ..Corners::default()
        },
        ..patch(place(0., 0., 200., 100.))
    };
    let outline = Outline::of(&web, &[], 1.).unwrap();
    assert!(!outline.shows_at(0, 0));
    assert!(outline.shows_at(0, 99));
    assert!(outline.shows_at(199, 99));
}

#[test]
fn a_radius_larger_than_the_frame_gives_a_disc() {
    let web = round(place(0., 0., 31., 31.), 500.);
    let outline = Outline::of(&web, &[], 1.).unwrap();
    assert!(!outline.shows_at(2, 2));
    assert!(outline.shows_at(15, 0));
    assert!(outline.shows_at(15, 30));
    assert!(outline.shows_at(0, 15));
}

/// The arc of 40 points passes 11.7 points from a corner.
#[test]
fn corners_at_one_side_can_be_rounder_than_half_of_the_frame() {
    let corners = Corners {
        top_left: px(40.),
        bottom_right: px(40.),
        ..Corners::default()
    };
    let bounds = place(0., 0., 300., 46.);
    let web = HostPatch {
        corners,
        ..patch(bounds)
    };
    let outline = Outline::of(&web, &[], 1.).unwrap();
    for (x, y, shows) in [
        (10, 10, false),
        (12, 12, true),
        (289, 35, false),
        (287, 33, true),
        (299, 0, true),
        (0, 45, true),
    ] {
        assert_eq!(outline.shows_at(x, y), shows, "{x}, {y}");
    }
}

#[test]
fn a_web_view_that_is_scrolled_half_out_shows_its_other_half() {
    let web = HostPatch {
        visible: place(0., 0., 300., 100.),
        ..patch(place(0., -100., 300., 200.))
    };
    let outline = Outline::of(&web, &[], 1.).unwrap();
    assert!(!outline.shows_at(10, 99));
    assert!(outline.shows_at(10, 100));
}

#[test]
fn a_web_view_that_is_scrolled_away_shows_nothing() {
    let web = HostPatch {
        visible: place(0., 0., 0., 0.),
        ..patch(place(0., -400., 300., 200.))
    };
    assert_eq!(Outline::of(&web, &[], 1.), Some(Outline::default()));
}

#[test]
fn the_mouse_is_kept_from_what_lies_under_a_faint_layer() {
    let web = round(place(100., 50., 300., 200.), 20.);
    let layer = |left, top, width, height| patch(place(left, top, width, height));
    // Half of it lies beside the web view, and only 100 of its height shows.
    let mut right = layer(250., 0., 300., 300.);
    right.visible = place(250., 100., 300., 100.);
    let low = layer(100., 240., 50., 50.);
    let button = layer(300., 120., 40., 20.);
    let kept = |shades: &[HostPatch], scale| Outline::shaded(&web, shades, &[button], scale);
    let outline = kept(&[right, low], 1.).unwrap();
    for (what, x, y, is_kept) in [
        ("the layer", 160, 60, true),
        ("its edge", 150, 50, true),
        ("left of it", 149, 60, false),
        ("above what shows of it", 160, 49, false),
        ("below what shows of it", 160, 150, false),
        ("a solid button on it", 210, 80, false),
        ("beside the button", 199, 80, true),
        ("a second layer", 40, 195, true),
        ("where the web view is round", 0, 199, false),
        ("beside the web view", 300, 60, false),
    ] {
        assert_eq!(outline.shows_at(x, y), is_kept, "{what}");
    }
    let outline = kept(&[right], 1.5).unwrap();
    assert!(outline.shows_at(225, 75) && !outline.shows_at(224, 75));

    let in_window = kept(&[right, low], 1.).unwrap().moved(100, 40);
    assert!(in_window.shows_at(250, 90) && !in_window.shows_at(249, 90));
    assert!(in_window.shows_at(299, 120) && !in_window.shows_at(310, 120));

    assert_eq!(kept(&[], 1.), None);
    assert_eq!(kept(&[layer(0., 0., 100., 300.)], 1.), None);
}
