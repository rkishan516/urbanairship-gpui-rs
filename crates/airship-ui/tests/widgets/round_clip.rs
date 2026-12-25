//! Round corners cut the boxes inside them.

use airship_ui::round_clip;
use gpui::{
    AnyElement, Background, Div, Pixels, Point, Quad, ScaledPixels, TestAppContext,
    VisualTestContext, div, point, prelude::*, px, rgb,
};

use crate::stage;

/// A white card of 200 by 100 points with corners of 20 points.
fn card() -> Div {
    div()
        .debug_selector(|| "card".into())
        .absolute()
        .left(px(50.))
        .top(px(50.))
        .w(px(200.))
        .h(px(100.))
        .rounded(px(20.))
        .overflow_hidden()
        .bg(rgb(0xFFFFFF))
}

/// A red box as wide as the card, `above` points higher and 300 points high.
fn tall(above: f32) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(-above))
        .w_full()
        .h(px(300.))
        .bg(rgb(0xFF0000))
}

/// Whether red shows `inset` points inside each corner of the card. The arc of
/// a corner passes 5.9 points from it.
fn red_in_corners(cx: &mut VisualTestContext, inset: f32) -> [bool; 4] {
    let card = cx.debug_bounds("card").expect("the card is drawn");
    let inset = px(inset);
    let red = Background::from(rgb(0xFF0000));
    [
        point(card.left() + inset, card.top() + inset),
        point(card.right() - inset, card.top() + inset),
        point(card.right() - inset, card.bottom() - inset),
        point(card.left() + inset, card.bottom() - inset),
    ]
    .map(|at| fill_at(cx, at) == Some(red))
}

/// The fill of the box that shows at `position`.
fn fill_at(cx: &mut VisualTestContext, position: Point<Pixels>) -> Option<Background> {
    cx.update(|window, _| {
        let at = position.scale(window.scale_factor());
        let quads = window.painted_quads().into_iter();
        let mut shown = quads.rev().filter(|quad| {
            !quad.background.is_transparent()
                && quad.content_mask.bounds.contains(&at)
                && is_inside(quad, at)
        });
        shown.next().map(|quad| quad.background)
    })
}

fn is_inside(quad: &Quad, at: Point<ScaledPixels>) -> bool {
    let bounds = quad.bounds;
    let radii = quad.corner_radii;
    let corners = [
        (bounds.origin, radii.top_left, (1., 1.)),
        (bounds.top_right(), radii.top_right, (-1., 1.)),
        (bounds.bottom_right(), radii.bottom_right, (-1., -1.)),
        (bounds.bottom_left(), radii.bottom_left, (1., -1.)),
    ];
    bounds.contains(&at)
        && corners.into_iter().all(|(corner, radius, (across, down))| {
            let radius = radius.as_f32();
            let x = (at.x - corner.x).as_f32() * across - radius;
            let y = (at.y - corner.y).as_f32() * down - radius;
            x >= 0. || y >= 0. || x * x + y * y <= radius * radius
        })
}

fn draw(card: AnyElement) -> AnyElement {
    div().size_full().child(card).into_any_element()
}

#[gpui::test]
fn a_plain_box_shows_in_the_round_corners_around_it(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| draw(card().child(tall(30.)).into_any_element()),
    );
    cx.run_until_parked();
    assert_eq!(red_in_corners(cx, 2.), [true; 4]);
}

#[gpui::test]
fn a_box_that_fills_a_round_one_takes_its_corners(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            let fill = div().size_full().bg(rgb(0xFF0000));
            draw(
                round_clip(card())
                    .child(round_clip(fill))
                    .into_any_element(),
            )
        },
    );
    cx.run_until_parked();
    assert_eq!(red_in_corners(cx, 8.), [true; 4]);
    assert_eq!(red_in_corners(cx, 2.), [false; 4]);
}

#[gpui::test]
fn a_box_across_the_edge_is_cut_to_the_round_corners(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            draw(
                round_clip(card())
                    .child(round_clip(tall(30.)))
                    .into_any_element(),
            )
        },
    );
    cx.run_until_parked();
    assert_eq!(red_in_corners(cx, 8.), [true; 4]);
    assert_eq!(red_in_corners(cx, 2.), [false; 4]);
}

#[gpui::test]
fn a_box_in_a_box_is_cut_by_the_round_one_around_both(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            let list = div().size_full().child(round_clip(tall(30.)));
            draw(round_clip(card()).child(list).into_any_element())
        },
    );
    cx.run_until_parked();
    assert_eq!(red_in_corners(cx, 8.), [true; 4]);
    assert_eq!(red_in_corners(cx, 2.), [false; 4]);
}
