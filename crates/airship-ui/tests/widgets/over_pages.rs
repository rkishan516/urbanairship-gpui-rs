//! What a native view hears of the layers over it.

use std::{cell::RefCell, rc::Rc};

use airship_ui::{HostPatch, HostShade, NativePlace, over_pages, shade_over_pages};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Pixels, Render,
    StyleRefinement, Styled, TestAppContext, VisualTestContext, Window, black, canvas, div, point,
    px, size,
};

use crate::{Stage, stage};

/// Stands for a native view. It asks at the end of each frame that paints it, as a web view does.
struct Native {
    heard: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

fn native(heard: &Rc<RefCell<Vec<Bounds<Pixels>>>>) -> impl IntoElement + use<> {
    let heard = heard.clone();
    canvas(
        |_, window, cx| NativePlace::prepaint(window, cx),
        move |bounds, _, window, cx| {
            let patch = HostPatch::painted(bounds, Default::default(), window);
            let place = NativePlace::paint("native", patch, window, cx);
            window.defer(cx, move |_, _| {
                *heard.borrow_mut() = place.layers().iter().map(|it| it.bounds).collect();
            });
        },
    )
    .size_full()
}

impl Render for Native {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(native(&self.heard))
    }
}

struct App {
    page: Entity<Native>,
    heard: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// The left edges of two layers, one that is drawn before the page and one after it.
    below: Option<f32>,
    above: Option<f32>,
}

fn square(left: f32) -> gpui::Div {
    let square = div().absolute().top(px(10.)).left(px(left));
    square.w(px(20.)).h(px(20.))
}

fn at(left: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(left), px(10.)), size(px(20.), px(20.)))
}

fn app(cx: &mut TestAppContext) -> (Entity<Stage<App>>, &mut VisualTestContext) {
    let draw = |app: &mut App, _: &mut Window, _: &mut Context<Stage<App>>| -> AnyElement {
        // GPUI takes a cached view from its last frame until the view itself changes.
        let whole = StyleRefinement::default().size_full();
        let page = gpui::AnyView::from(app.page.clone()).cached(whole);
        div()
            .size_full()
            .relative()
            .children(app.below.map(|left| over_pages("below", square(left))))
            .child(page)
            .children(app.above.map(|left| over_pages("above", square(left))))
            .into_any_element()
    };
    let state = |_: &mut Window, cx: &mut Context<Stage<App>>| {
        let heard = Rc::<RefCell<_>>::default();
        App {
            page: cx.new(|_| Native {
                heard: heard.clone(),
            }),
            heard,
            below: None,
            above: None,
        }
    };
    stage(cx, state, draw)
}

#[gpui::test]
fn a_native_view_hears_of_a_layer_that_comes_moves_and_goes(cx: &mut TestAppContext) {
    let (app, cx) = app(cx);
    let mut heard_with = |below: Option<f32>, above: Option<f32>| {
        app.update(cx, |stage, cx| {
            (stage.state.below, stage.state.above) = (below, above);
            cx.notify();
        });
        cx.run_until_parked();
        // A test window releases what a frame dropped with the next update.
        cx.update(|_, _| {});
        cx.run_until_parked();
        app.read_with(cx, |stage, _| stage.state.heard.borrow().clone())
    };
    assert_eq!(heard_with(None, None), []);
    assert_eq!(heard_with(None, Some(10.)), [at(10.)]);
    assert_eq!(heard_with(None, Some(40.)), [at(40.)]);
    assert_eq!(heard_with(Some(10.), Some(40.)), [at(40.)]);
    assert_eq!(heard_with(Some(10.), None), []);
}

/// What a native view hears under a shade of this strength with a panel in it.
fn heard_under(alpha: f32, cx: &mut TestAppContext) -> (Vec<Bounds<Pixels>>, Vec<HostShade>) {
    let heard = Rc::<RefCell<_>>::default();
    let (_app, cx) = stage(
        cx,
        |_, _| (heard.clone(), alpha),
        |(heard, alpha), _, _| {
            let heard = heard.clone();
            let native = canvas(
                |_, window, cx| NativePlace::prepaint(window, cx),
                move |bounds, _, window, cx| {
                    let patch = HostPatch::painted(bounds, Default::default(), window);
                    let place = NativePlace::paint("native", patch, window, cx);
                    window.defer(cx, move |_, _| {
                        let layers = place.layers().iter().map(|it| it.bounds).collect();
                        *heard.borrow_mut() = (layers, place.shades());
                    });
                },
            );
            let panel = div()
                .size(px(5.))
                .child(over_pages("panel", div().size_full()));
            let shade = square(10.).child(panel);
            div()
                .size_full()
                .relative()
                .child(native.size_full())
                .child(shade_over_pages("shade", shade, black().opacity(*alpha)))
                .into_any_element()
        },
    );
    cx.run_until_parked();
    heard.take()
}

#[gpui::test]
fn a_shade_is_no_layer_unless_it_lets_nothing_through(cx: &mut TestAppContext) {
    let panel = Bounds::new(point(px(10.), px(10.)), size(px(5.), px(5.)));
    let (layers, shades) = heard_under(0.5, cx);
    assert_eq!(layers, [panel]);
    let shades: Vec<_> = shades
        .iter()
        .map(|it| (it.patch.bounds, it.color))
        .collect();
    assert_eq!(shades, [(at(10.), black().opacity(0.5))]);

    let (layers, shades) = heard_under(1., cx);
    assert_eq!(layers, [at(10.), panel]);
    assert_eq!(shades, []);
}

#[gpui::test]
fn a_native_view_in_a_layer_is_above_it(cx: &mut TestAppContext) {
    let heard = Rc::new(RefCell::new(vec![at(0.)]));
    let (_app, cx) = stage(
        cx,
        |_, _| heard.clone(),
        |heard, _, _| {
            let layer = square(10.).child(native(heard));
            div().child(over_pages("layer", layer)).into_any_element()
        },
    );
    cx.run_until_parked();
    assert_eq!(*heard.borrow(), []);
}
