use airship_ui::{Button, DismissReason, FocusScope, Modal};
use gpui::{
    Entity, FocusHandle, InteractiveElement, IntoElement, Modifiers, ParentElement, Styled,
    TestAppContext, VisualTestContext, div, point, prelude::FluentBuilder, px,
};

use crate::{Stage, click, focus, press, stage};

struct Host {
    open: bool,
    /// Draws the second of the modal's buttons.
    second: bool,
    blocking: bool,
    has_below: bool,
    below: FocusHandle,
    initial: Option<FocusHandle>,
    presses: Vec<&'static str>,
    dismissed: Vec<DismissReason>,
}

fn host(cx: &mut TestAppContext) -> (Entity<Stage<Host>>, &mut VisualTestContext) {
    stage(
        cx,
        |window, cx| {
            let below = cx.focus_handle();
            window.focus(&below, cx);
            Host {
                open: false,
                second: true,
                blocking: false,
                has_below: true,
                below,
                initial: None,
                presses: Vec::new(),
                dismissed: Vec::new(),
            }
        },
        |host, _, cx| {
            let button = |name: &'static str| {
                Button::new(name)
                    .debug_selector(move || name.into())
                    .child(name)
                    .on_click(cx.listener(move |stage: &mut Stage<Host>, _, _, _| {
                        stage.state.presses.push(name);
                    }))
            };
            div()
                .focus_scope()
                .size_full()
                .children(host.has_below.then(|| {
                    button("below")
                        .w(px(400.))
                        .h(px(30.))
                        .focus_handle(&host.below)
                }))
                .child(button("also below"))
                .when(host.open, |root| {
                    // The panel has a focus scope of its own, as a whole view would.
                    let panel = div()
                        .focus_scope()
                        .debug_selector(|| "panel".into())
                        .p(px(20.))
                        .child(button("first"))
                        .when(host.second, |panel| panel.child(button("second")));
                    let initial = host.initial.clone();
                    root.child(
                        Modal::new("modal")
                            .label("Offer")
                            .when_some(initial, |modal, focus| modal.initial_focus(&focus))
                            .dismissed_by_escape(!host.blocking)
                            .dismissed_by_scrim(!host.blocking)
                            .on_dismiss(cx.listener(|stage, reason: &DismissReason, _, cx| {
                                stage.state.dismissed.push(*reason);
                                stage.state.open = false;
                                cx.notify();
                            }))
                            .child(panel),
                    )
                })
                .into_any_element()
        },
    )
}

fn change(stage: &Entity<Stage<Host>>, cx: &mut VisualTestContext, change: impl FnOnce(&mut Host)) {
    stage.update(cx, |stage, cx| {
        change(&mut stage.state);
        cx.notify();
    });
    cx.run_until_parked();
}

fn presses(stage: &Entity<Stage<Host>>, cx: &VisualTestContext) -> Vec<&'static str> {
    stage.read_with(cx, |stage, _| stage.state.presses.clone())
}

fn dismissed(stage: &Entity<Stage<Host>>, cx: &VisualTestContext) -> Vec<DismissReason> {
    stage.read_with(cx, |stage, _| stage.state.dismissed.clone())
}

#[gpui::test]
fn tab_stays_inside_and_focus_returns_after_escape(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx);
    change(&stage, cx, |host| host.open = true);
    press(cx, "tab enter tab enter tab enter shift-tab enter");
    assert_eq!(presses(&stage, cx), ["first", "second", "first", "second"]);
    press(cx, "escape");
    assert_eq!(dismissed(&stage, cx), [DismissReason::Escape]);
    press(cx, "enter");
    assert_eq!(presses(&stage, cx).last(), Some(&"below"));
}

#[gpui::test]
fn focus_goes_on_in_the_app_if_it_came_from_what_is_gone(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx);
    change(&stage, cx, |host| host.open = true);
    change(&stage, cx, |host| host.has_below = false);
    press(cx, "escape");
    press(cx, "enter");
    assert_eq!(presses(&stage, cx), ["also below"]);
}

#[gpui::test]
fn the_app_below_gets_no_clicks(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx);
    change(&stage, cx, |host| {
        host.open = true;
        host.blocking = true;
    });
    let below = point(px(5.), px(5.));
    cx.simulate_click(below, Modifiers::none());
    press(cx, "escape");
    assert!(presses(&stage, cx).is_empty());
    assert!(dismissed(&stage, cx).is_empty());

    change(&stage, cx, |host| host.blocking = false);
    let panel = cx.debug_bounds("panel").expect("the panel is drawn");
    cx.simulate_click(panel.origin + point(px(3.), px(3.)), Modifiers::none());
    assert!(dismissed(&stage, cx).is_empty());
    click(cx, "first");
    cx.simulate_click(below, Modifiers::none());
    assert_eq!(presses(&stage, cx), ["first"]);
    assert_eq!(dismissed(&stage, cx), [DismissReason::Scrim]);
    cx.simulate_click(below, Modifiers::none());
    assert_eq!(presses(&stage, cx), ["first", "below"]);
}

#[gpui::test]
fn a_control_that_disappears_leaves_focus_in_the_modal(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx);
    change(&stage, cx, |host| host.open = true);
    press(cx, "tab tab enter");
    change(&stage, cx, |host| host.second = false);
    press(cx, "tab enter escape");
    assert_eq!(presses(&stage, cx), ["second", "first"]);
    assert_eq!(dismissed(&stage, cx), [DismissReason::Escape]);
}

/// The app, or assistive technology, can focus what the modal covers.
#[gpui::test]
fn tab_goes_into_the_modal_from_what_it_covers(cx: &mut TestAppContext) {
    let (stage, cx) = host(cx);
    change(&stage, cx, |host| host.open = true);
    let below = stage.read_with(cx, |stage, _| stage.state.below.clone());
    focus(cx, &below);
    press(cx, "tab enter");
    focus(cx, &below);
    press(cx, "shift-tab enter");
    assert_eq!(presses(&stage, cx), ["first", "second"]);
}
