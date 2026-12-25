use airship_ui::{Button, FocusScope, Select, TextInput, Toggle};
use gpui::{
    AppContext, Entity, FocusHandle, Focusable, Global, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Styled, TestAppContext, VisualTestContext, actions, div,
    prelude::FluentBuilder, px,
};

use crate::{Stage, click, focus, press, stage};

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

struct Switching {
    is_off: bool,
    button: FocusHandle,
    toggle: FocusHandle,
    input: Entity<TextInput>,
    select: Entity<Select>,
    presses: usize,
}

/// A form turns its controls off while it sends, with focus in one of them.
#[gpui::test]
fn a_control_that_is_turned_off_keeps_its_place(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |window, cx| Switching {
            is_off: false,
            button: cx.focus_handle(),
            toggle: cx.focus_handle(),
            input: cx.new(|cx| TextInput::single_line(window, cx)),
            select: cx.new(|cx| Select::new(Vec::new(), window, cx)),
            presses: 0,
        },
        |state, _, cx| {
            let next = |name| {
                Button::new(name).on_click(cx.listener(
                    move |stage: &mut crate::Stage<Switching>, _, _, _| {
                        assert_eq!(name, "last");
                        stage.state.presses += 1;
                    },
                ))
            };
            let controls = [
                Button::new("button")
                    .focus_handle(&state.button)
                    .disabled(state.is_off)
                    .into_any_element(),
                Toggle::switch("toggle", false)
                    .focus_handle(&state.toggle)
                    .disabled(state.is_off)
                    .into_any_element(),
                state.input.clone().into_any_element(),
                state.select.clone().into_any_element(),
            ];
            div()
                .focus_scope()
                .child(next("first"))
                .children(controls)
                .child(next("last"))
                .into_any_element()
        },
    );
    let set_off = |is_off, cx: &mut gpui::VisualTestContext| {
        stage.update(cx, |stage, cx| {
            let state = &mut stage.state;
            state.is_off = is_off;
            state.input.update(cx, |it, cx| it.set_disabled(is_off, cx));
            state
                .select
                .update(cx, |it, cx| it.set_disabled(is_off, cx));
            cx.notify();
        });
        cx.run_until_parked();
    };
    let handles = stage.read_with(cx, |stage, cx| {
        let state = &stage.state;
        [
            state.button.clone(),
            state.toggle.clone(),
            state.input.focus_handle(cx),
            state.select.focus_handle(cx),
        ]
    });
    for (ix, handle) in handles.iter().enumerate() {
        focus(cx, handle);
        set_off(true, cx);
        press(cx, "enter space a");
        set_off(false, cx);
        assert!(cx.update(|window, _| handle.is_focused(window)), "{ix}");
        set_off(true, cx);
        press(cx, "tab enter");
        let presses = stage.read_with(cx, |stage, _| stage.state.presses);
        assert_eq!(presses, ix + 1);
        // It is no longer a place that Tab goes to.
        press(cx, "shift-tab");
        assert!(!cx.update(|window, _| handle.is_focused(window)), "{ix}");
        set_off(false, cx);
    }
}

actions!(app, [OwnKey]);

/// How often the app got its own key.
#[derive(Default)]
struct OwnKeys(usize);

impl Global for OwnKeys {}

struct OwnTab {
    is_scope: bool,
    presses: Vec<&'static str>,
}

/// Two buttons, and a key of the app itself.
fn app_with_own_tab(
    is_scope: bool,
    cx: &mut TestAppContext,
) -> (Entity<Stage<OwnTab>>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new("tab", OwnKey, None)]);
        cx.on_action(|_: &OwnKey, cx| cx.default_global::<OwnKeys>().0 += 1);
    });
    stage(
        cx,
        |_, _| OwnTab {
            is_scope,
            presses: Vec::new(),
        },
        |app, _, cx| {
            let button = |name: &'static str| {
                Button::new(name).child(name).on_click(cx.listener(
                    move |stage: &mut Stage<OwnTab>, _, _, _| {
                        stage.state.presses.push(name);
                    },
                ))
            };
            div()
                .when(app.is_scope, FocusScope::focus_scope)
                .child(button("first"))
                .child(button("last"))
                .into_any_element()
        },
    )
}

#[gpui::test]
fn tab_enters_a_scope_when_nothing_has_the_keyboard(cx: &mut TestAppContext) {
    let (stage, cx) = app_with_own_tab(true, cx);
    press(cx, "tab enter");
    cx.update(|window, cx| window.blur(cx));
    press(cx, "shift-tab enter");
    let presses = stage.read_with(cx, |stage, _| stage.state.presses.clone());
    assert_eq!(presses, ["first", "last"]);
}

#[gpui::test]
fn tab_is_the_apps_own_without_a_scope(cx: &mut TestAppContext) {
    let (_, cx) = app_with_own_tab(false, cx);
    press(cx, "tab");
    assert!(cx.update(|window, cx| window.focused(cx).is_none()));
    assert_eq!(cx.read_global(|keys: &OwnKeys, _| keys.0), 1);
}

#[gpui::test]
fn a_key_chord_of_the_app_can_end_with_tab(cx: &mut TestAppContext) {
    let (_, cx) = app_with_own_tab(true, cx);
    cx.update(|_, cx| cx.bind_keys([KeyBinding::new("ctrl-k tab", OwnKey, None)]));
    press(cx, "ctrl-k tab");
    assert!(cx.update(|window, cx| window.focused(cx).is_none()));
    assert_eq!(cx.read_global(|keys: &OwnKeys, _| keys.0), 1);
}

#[gpui::test]
fn the_focus_ring_shows_where_the_control_fills_a_box_that_cuts(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            let button = Button::new("save").size_full().focus_ring(gpui::red());
            let tight = div().w(px(100.)).h(px(30.)).overflow_hidden();
            let page = div().size_full().p(px(20.)).focus_scope();
            page.child(tight.child(button.debug_selector(|| "save".into())))
                .into_any_element()
        },
    );
    press(cx, "tab");
    let button = cx.debug_bounds("save").expect("the button is drawn");
    cx.update(|window, _| {
        let quads = window.painted_quads().into_iter();
        let sides = quads.filter(|quad| quad.border_color == gpui::red());
        let ring = sides
            .map(|side| side.bounds.intersect(&side.content_mask.bounds))
            .reduce(|ring, side| ring.union(&side));
        assert_eq!(ring, Some(button.scale(window.scale_factor())));
    });
}
