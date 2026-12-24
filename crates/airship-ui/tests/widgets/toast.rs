use std::time::Duration;

use airship_ui::{Button, Toast, ToastDismissal, ToastEdge, ToastEvent, ToastOptions};
use gpui::{
    AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement,
    Pixels, Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

use crate::{Stage, click, stage};

struct Message;

impl Render for Message {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "message".into())
            .w(px(200.))
            .h(px(40.))
    }
}

struct Host {
    toast: Entity<Toast>,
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
            let message = cx.new(|_| Message);
            let toast = cx.new(|cx| Toast::new(message, options, cx));
            cx.subscribe(&toast, |stage: &mut Stage<Host>, _, event, _| {
                let ToastEvent::Dismissed(dismissal) = event;
                stage.state.dismissed.push(*dismissal);
            })
            .detach();
            Host {
                toast,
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
