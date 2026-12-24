use airship_ui::{Button, FocusScope, Toggle};
use gpui::{InteractiveElement, IntoElement, ParentElement, Styled, TestAppContext, div, px};

use crate::{click, press, stage};

#[derive(Default)]
struct Controls {
    agreed: bool,
    choice: usize,
    enabled: bool,
    presses: Vec<&'static str>,
}

fn controls(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::Stage<Controls>>,
    &mut gpui::VisualTestContext,
) {
    stage(
        cx,
        |_, _| Controls::default(),
        |state, _, cx| {
            let press = |name| {
                cx.listener(move |stage: &mut crate::Stage<Controls>, _, _, _| {
                    stage.state.presses.push(name);
                })
            };
            div()
                .focus_scope()
                .child(
                    Button::new("save")
                        .debug_selector(|| "save".into())
                        .p(px(8.))
                        .child("Save")
                        .on_click(press("save")),
                )
                .child(
                    Button::new("off")
                        .debug_selector(|| "off".into())
                        .disabled(true)
                        .child("Off")
                        .on_click(press("off")),
                )
                .child(
                    Toggle::checkbox("agree", state.agreed)
                        .debug_selector(|| "agree".into())
                        .child("I agree")
                        .on_change(cx.listener(|stage, on: &bool, _, cx| {
                            stage.state.agreed = *on;
                            cx.notify();
                        })),
                )
                .children((1..=2).map(|ix| {
                    Toggle::radio(("choice", ix), state.choice == ix)
                        .debug_selector(move || format!("choice-{ix}"))
                        .on_change(cx.listener(move |stage, _: &bool, _, cx| {
                            stage.state.choice = ix;
                            stage.state.presses.push("choice");
                            cx.notify();
                        }))
                }))
                .child(
                    Toggle::switch("enabled", state.enabled)
                        .debug_selector(|| "enabled".into())
                        .on_change(cx.listener(|stage, on: &bool, _, cx| {
                            stage.state.enabled = *on;
                            cx.notify();
                        })),
                )
                .into_any_element()
        },
    )
}

#[gpui::test]
fn the_mouse_operates_every_control(cx: &mut TestAppContext) {
    let (stage, cx) = controls(cx);
    for selector in ["save", "off", "agree", "choice-2", "choice-2", "enabled"] {
        click(cx, selector);
    }
    stage.read_with(cx, |stage, _| {
        let state = &stage.state;
        assert!(state.agreed && state.enabled);
        assert_eq!(state.choice, 2);
        // The second click on the chosen radio button changes nothing.
        assert_eq!(state.presses, ["save", "choice"]);
    });
    click(cx, "agree");
    stage.read_with(cx, |stage, _| assert!(!stage.state.agreed));
}

#[gpui::test]
fn the_keyboard_operates_every_enabled_control_in_order(cx: &mut TestAppContext) {
    let (stage, cx) = controls(cx);
    click(cx, "save");
    press(
        cx,
        "enter tab space tab space tab enter tab space tab space",
    );
    stage.read_with(cx, |stage, _| {
        let state = &stage.state;
        assert!(state.agreed && state.enabled);
        assert_eq!(state.choice, 2);
        assert_eq!(state.presses, ["save", "save", "choice", "choice", "save"]);
    });
    press(cx, "shift-tab space");
    stage.read_with(cx, |stage, _| assert!(!stage.state.enabled));
}
