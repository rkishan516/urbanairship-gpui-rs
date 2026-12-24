use std::time::Duration;

use airship_ui::{Button, Modal, Toast, ToastDismissal, ToastEdge, ToastEvent, ToastOptions};
use gpui::{
    AppContext, Bounds, Context, Entity, FocusHandle, InteractiveElement, IntoElement, Modifiers,
    ParentElement, Pixels, Render, Styled, TestAppContext, VisualTestContext, Window, div, point,
    px,
};

use crate::{Stage, click, focus, stage};

struct Message {
    undo: FocusHandle,
}

impl Render for Message {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "message".into())
            .w(px(200.))
            .h(px(40.))
            .child(Button::new("undo").focus_handle(&self.undo))
    }
}

struct Host {
    toast: Entity<Toast>,
    undo: FocusHandle,
    dismissed: Vec<ToastDismissal>,
    clicks: usize,
}

fn host(
    cx: &mut TestAppContext,
    duration: Option<Duration>,
) -> (Entity<Stage<Host>>, &mut VisualTestContext) {
    stage(
        cx,
        move |_, cx| {
            let options = ToastOptions {
                edge: ToastEdge::Bottom,
                margin: px(10.),
                duration,
                slide: Duration::from_millis(200),
                ..Default::default()
            };
            let undo = cx.focus_handle();
            let message = cx.new(|_| Message { undo: undo.clone() });
            let toast = cx.new(|cx| Toast::new(message, options, cx));
            cx.subscribe(&toast, |stage: &mut Stage<Host>, _, event, _| {
                let ToastEvent::Dismissed(dismissal) = event;
                stage.state.dismissed.push(*dismissal);
            })
            .detach();
            Host {
                toast,
                undo,
                dismissed: Vec::new(),
                clicks: 0,
            }
        },
        |host, _, cx| {
            div()
                .size_full()
                .child(
                    Button::new("below")
                        .debug_selector(|| "below".into())
                        .size_full()
                        .on_click(cx.listener(|stage: &mut Stage<Host>, _, _, _| {
                            stage.state.clicks += 1;
                        })),
                )
                .child(host.toast.clone())
                .into_any_element()
        },
    )
}

/// Lets time pass and draws a frame.
fn wait(cx: &mut VisualTestContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

fn message(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds("message")
}

fn dismissed(stage: &Entity<Stage<Host>>, cx: &VisualTestContext) -> Vec<ToastDismissal> {
    stage.read_with(cx, |stage, _| stage.state.dismissed.clone())
}

#[gpui::test]
fn slides_in_stays_and_slides_out_on_time(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx, Some(Duration::from_secs(1)));
    let window = cx.update(|window, _| window.viewport_size());
    assert!(message(cx).expect("drawn").top() >= window.height);
    wait(cx, 200);
    let at_rest = message(cx).expect("drawn");
    assert_eq!(at_rest.bottom(), window.height - px(10.));
    assert_eq!(at_rest.center().x, window.width / 2.);

    wait(cx, 1000);
    wait(cx, 100);
    assert!(message(cx).expect("still leaving").bottom() > at_rest.bottom());
    assert!(dismissed(&stage, cx).is_empty());
    wait(cx, 100);
    assert_eq!(message(cx), None);
    assert_eq!(dismissed(&stage, cx), [ToastDismissal::Timeout]);
}

#[gpui::test]
fn stays_while_the_pointer_is_over_it(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx, Some(Duration::from_secs(1)));
    wait(cx, 700);
    let over = message(cx).expect("drawn").center();
    cx.simulate_mouse_move(over, None, Modifiers::none());
    wait(cx, 60_000);
    assert!(message(cx).is_some());
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    wait(cx, 400);
    assert!(dismissed(&stage, cx).is_empty());
    wait(cx, 100);
    wait(cx, 200);
    assert_eq!(dismissed(&stage, cx), [ToastDismissal::Timeout]);
}

#[gpui::test]
fn only_the_toast_blocks_the_app_and_it_leaves_once(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx, None);
    wait(cx, 200);
    click(cx, "message");
    click(cx, "below");
    stage.read_with(cx, |stage, _| assert_eq!(stage.state.clicks, 1));
    wait(cx, 3_600_000);
    assert!(message(cx).is_some());

    let toast = stage.read_with(cx, |stage, _| stage.state.toast.clone());
    toast.update(cx, |toast, cx| toast.dismiss(cx));
    toast.update(cx, |toast, cx| toast.dismiss(cx));
    wait(cx, 200);
    assert_eq!(message(cx), None);
    assert_eq!(dismissed(&stage, cx), [ToastDismissal::Requested]);
}

#[gpui::test]
fn reduced_motion_skips_the_slide(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (stage, cx) = host(cx, None);
    wait(cx, 0);
    let window = cx.update(|window, _| window.viewport_size());
    assert_eq!(
        message(cx).expect("drawn").bottom(),
        window.height - px(10.)
    );
    let toast = stage.read_with(cx, |stage, _| stage.state.toast.clone());
    toast.update(cx, |toast, cx| toast.dismiss(cx));
    wait(cx, 0);
    assert_eq!(message(cx), None);
}

#[gpui::test]
fn the_longest_duration_there_is_keeps_it(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx, Some(Duration::MAX));
    wait(cx, 3_600_000);
    assert!(message(cx).is_some());
    assert!(dismissed(&stage, cx).is_empty());
}

#[gpui::test]
fn stays_while_it_has_the_keyboard(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx, Some(Duration::from_secs(1)));
    wait(cx, 700);
    let undo = stage.read_with(cx, |stage, _| stage.state.undo.clone());
    focus(cx, &undo);
    wait(cx, 60_000);
    assert!(message(cx).is_some());

    // Neither does it go when the pointer passes by.
    let over = message(cx).expect("drawn").center();
    cx.simulate_mouse_move(over, None, Modifiers::none());
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::none());
    wait(cx, 60_000);
    assert!(message(cx).is_some());

    cx.update(|window, cx| window.blur(cx));
    wait(cx, 400);
    assert!(dismissed(&stage, cx).is_empty());
    wait(cx, 100);
    wait(cx, 200);
    assert_eq!(dismissed(&stage, cx), [ToastDismissal::Timeout]);
}

#[gpui::test]
fn a_click_on_it_leaves_the_keyboard_where_it_is(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx, None);
    wait(cx, 200);
    let below = cx.update(|window, cx| {
        stage.update(cx, |_, cx| {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            handle
        })
    });
    click(cx, "message");
    assert!(cx.update(|window, _| below.is_focused(window)));
}

#[gpui::test]
fn an_open_modal_covers_it_unless_it_says_otherwise(cx: &mut TestAppContext) {
    for above_modals in [false, true] {
        let (stage, cx) = stage(
            cx,
            move |_, cx| {
                let options = ToastOptions {
                    above_modals,
                    ..Default::default()
                };
                let undo = cx.focus_handle();
                let message = cx.new(|_| Message { undo });
                (cx.new(|cx| Toast::new(message, options, cx)), 0)
            },
            |(toast, _), _, cx| {
                let modal = Modal::new("modal")
                    .on_dismiss(cx.listener(|stage: &mut Stage<_>, _, _, _| stage.state.1 += 1));
                div()
                    .size_full()
                    .child(toast.clone())
                    .child(modal)
                    .into_any_element()
            },
        );
        wait(cx, 250);
        click(cx, "message");
        let hits_modal = stage.read_with(cx, |stage, _| stage.state.1 == 1);
        assert_eq!(hits_modal, !above_modals);
    }
}

#[gpui::test]
fn a_toast_can_appear_and_leave_without_a_slide(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, cx| {
            let undo = cx.focus_handle();
            let message = cx.new(|_| Message { undo });
            let options = ToastOptions {
                slide: Duration::ZERO,
                ..Default::default()
            };
            cx.new(|cx| Toast::new(message, options, cx))
        },
        |toast: &mut Entity<Toast>, _, _| div().child(toast.clone()).into_any_element(),
    );
    cx.executor().advance_clock(Duration::from_millis(20));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("message").unwrap().top(), px(16.));
    let toast = stage.read_with(cx, |stage, _| stage.state.clone());
    toast.update(cx, |toast, cx| toast.dismiss(cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("message").is_none());
}
