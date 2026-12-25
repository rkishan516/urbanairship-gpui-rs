use airship_gpui::scene_view::{HostPatch, HostShade};
use airship_webview::shade::{Shade, covers, script};
use gpui::{Bounds, Corners, Hsla, Pixels, bounds, point, px, red, size};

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

fn shade(bounds: Bounds<Pixels>, color: Hsla) -> HostShade {
    let patch = patch(bounds);
    HostShade { patch, color }
}

#[test]
fn a_shade_lies_in_the_page_where_it_lies_in_the_window() {
    let web = patch(place(100., 50., 300., 200.));
    let mut half = shade(place(90., 60., 40., 30.), red().opacity(0.5));
    half.patch.visible = place(100., 60., 25., 30.);
    half.patch.corners = Corners::all(px(8.));
    let script = script(&Shade::of(&web, &[half]));
    for part in [
        "left: -10px; top: 10px; width: 40px; height: 30px;",
        "border-radius: 8px 8px 8px 8px;",
        "clip-path: inset(0px 5px 0px 10px);",
        "background: rgba(255, 0, 0, 0.5)",
    ] {
        assert!(script.contains(part), "{part} is not in {script}");
    }
}

#[test]
fn a_page_shows_only_shades_that_are_seen_on_it() {
    let web = patch(place(100., 50., 300., 200.));
    let beside = shade(place(0., 0., 100., 50.), red().opacity(0.5));
    let clear = shade(web.bounds, red().opacity(0.));
    assert_eq!(Shade::of(&web, &[beside, clear]), []);
}

#[test]
fn a_page_is_covered_when_shades_lie_over_all_that_shows_of_it() {
    let web = patch(place(100., 50., 300., 200.));
    let of = |places: &[Bounds<Pixels>]| {
        let shades: Vec<_> = places.iter().map(|at| shade(*at, red())).collect();
        covers(&web, &shades)
    };
    let left = place(0., 0., 250., 300.);
    let right = place(250., 50., 150., 200.);
    let top = place(100., 50., 300., 150.);
    assert!(of(&[place(0., 0., 400., 250.)]));
    assert!(of(&[left, right]));
    assert!(of(&[
        place(100., 50., 100., 200.),
        top,
        place(150., 150., 250., 100.)
    ]));
    // The edges of neighbours are rounded.
    assert!(of(&[left, place(250.4, 50., 149.4, 200.)]));

    assert!(!of(&[]));
    assert!(!of(&[top]));
    assert!(!of(&[left, place(260., 50., 140., 200.)]));
    // All four corners are covered, the middle is not.
    let bars = [place(100., 50., 50., 200.), place(350., 50., 50., 200.)];
    assert!(!of(&bars));
    let ends = [place(100., 50., 300., 50.), place(100., 200., 300., 50.)];
    assert!(!of(&ends));
}

#[test]
fn a_clear_shade_covers_what_shows_of_a_page_too() {
    let mut web = patch(place(100., 50., 300., 200.));
    web.visible = place(100., 50., 300., 100.);
    let clear = shade(place(100., 50., 300., 150.), red().opacity(0.));
    assert!(covers(&web, &[clear]));
}
