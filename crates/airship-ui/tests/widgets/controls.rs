use airship_ui::{Button, FocusScope, Select, TextInput, Toggle, track_presses};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, FocusHandle, Focusable, Global,
    InteractiveElement, IntoElement, KeyBinding, Modifiers, MouseButton, ParentElement, Styled,
    TestAppContext, VisualTestContext, Window, actions, div, point, prelude::FluentBuilder, px,
};

use crate::{Stage, click, focus, press, press_with, stage};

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

/// As in a browser, also with other keys held.
#[gpui::test]
fn enter_and_space_press_a_control_whatever_is_held_with_them(cx: &mut TestAppContext) {
    let (stage, cx) = controls(cx);
    click(cx, "save");
    let presses = |stage: &Entity<Stage<Controls>>, cx: &VisualTestContext| {
        stage.read_with(cx, |stage, _| stage.state.presses.len())
    };
    let keys = [
        "shift-enter",
        "ctrl-enter",
        "alt-enter",
        "ctrl-shift-enter",
        "shift-space",
        "ctrl-space",
        "alt-space",
        "ctrl-shift-space",
    ];
    for (ix, key) in keys.into_iter().enumerate() {
        press(cx, key);
        assert_eq!(presses(&stage, cx), ix + 2, "{key}");
    }
    let count = presses(&stage, cx);
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("shift-enter").unwrap(),
        is_held: true,
        prefer_character_input: false,
    });
    press(cx, "cmd-enter ctrl-a");
    assert_eq!(presses(&stage, cx), count, "a held key is no new press");

    press(cx, "tab ctrl-space");
    assert!(stage.read_with(cx, |stage, _| stage.state.agreed));
    press(cx, "shift-enter tab alt-enter");
    stage.read_with(cx, |stage, _| {
        assert!(!stage.state.agreed);
        assert_eq!(stage.state.choice, 1);
    });
}

/// The key goes down, repeats and comes up, and the other key ends or begins in between.
#[gpui::test]
fn a_stroke_is_one_press_whatever_is_held_with_it(cx: &mut TestAppContext) {
    let (stage, cx) = controls(cx);
    click(cx, "save");
    stage.update(cx, |stage, _| stage.state.presses.clear());
    let strokes = [
        ["shift-enter", "enter", "enter"],
        ["ctrl-space", "space", "space"],
        ["enter", "enter", "shift-enter"],
        ["space", "shift-space", "shift-space"],
        ["enter", "enter", "enter"],
    ];
    for [down, again, up] in strokes {
        for (key, is_held) in [(down, false), (again, true), (again, true)] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(),
                is_held,
                prefer_character_input: false,
            });
        }
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(up).unwrap(),
        });
        stage.update(cx, |stage, _| {
            let presses = std::mem::take(&mut stage.state.presses);
            assert_eq!(presses.len(), 1, "{down}, {again}, {up}");
        });
    }
}

/// In Edge the left button ends without a click once another button went down and up.
#[gpui::test]
fn the_release_of_another_mouse_button_is_no_click(cx: &mut TestAppContext) {
    let (stage, cx) = controls(cx);
    for other in [MouseButton::Right, MouseButton::Middle] {
        for selector in ["save", "agree", "choice-2", "enabled"] {
            let at = cx.debug_bounds(selector).expect("it is drawn").center();
            press_with(cx, at, other);
        }
        stage.read_with(cx, |stage, _| {
            let state = &stage.state;
            assert!(!state.agreed && !state.enabled, "{other:?}");
            assert_eq!((state.choice, state.presses.len()), (0, 0), "{other:?}");
        });
    }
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

type Step = fn(&mut VisualTestContext);

/// Whether a button has its ring when the app gives it the focus after `before`. The window draws
/// another button too.
fn has_ring_after(
    before: Step,
    draw: fn(&mut FocusHandle, &mut Window, &mut Context<Stage<FocusHandle>>) -> AnyElement,
    cx: &mut TestAppContext,
) -> bool {
    let (stage, cx) = stage(cx, |_, cx| cx.focus_handle(), draw);
    cx.run_until_parked();
    before(cx);
    let handle = stage.read_with(cx, |stage, _| stage.state.clone());
    focus(cx, &handle);
    cx.update(|window, _| {
        let quads = window.painted_quads();
        quads.iter().any(|quad| quad.border_color.a > 0.)
    })
}

fn two_buttons(handle: &FocusHandle) -> Div {
    let button = |id: &'static str| Button::new(id).debug_selector(move || id.into()).size_8();
    div()
        .child(button("used"))
        .child(button("focused").focus_handle(handle))
}

#[gpui::test]
fn a_ring_shows_before_anybody_has_pressed_the_mouse(cx: &mut TestAppContext) {
    // What happened in the window, and whether a browser shows the ring then.
    let cases: [(&str, Step, bool); 5] = [
        ("nothing", |_| (), true),
        ("the mouse moved", move_mouse, true),
        ("a click", |cx| click(cx, "used"), false),
        ("a letter, then a click", letter_and_click, false),
        ("a click, then a letter", click_and_letter, true),
    ];
    for (name, before, is_shown) in cases {
        let shows = has_ring_after(
            before,
            |handle, _, _| {
                let buttons = two_buttons(handle);
                buttons.child(track_presses()).into_any_element()
            },
            cx,
        );
        assert_eq!(shows, is_shown, "after {name}");
    }
}

/// GPUI does not tell whether the user has pressed the mouse before.
#[gpui::test]
fn a_window_that_does_not_track_presses_shows_no_ring_at_first(cx: &mut TestAppContext) {
    let draw = |handle: &mut FocusHandle, _: &mut Window, _: &mut Context<Stage<FocusHandle>>| {
        two_buttons(handle).into_any_element()
    };
    assert!(!has_ring_after(|_| (), draw, cx));
}

fn move_mouse(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::none());
}

fn letter_and_click(cx: &mut VisualTestContext) {
    press(cx, "a");
    click(cx, "used");
}

fn click_and_letter(cx: &mut VisualTestContext) {
    click(cx, "used");
    press(cx, "a");
}

#[gpui::test]
fn a_disabled_button_can_stay_a_stop_that_hears_only_of_keys(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| Controls::default(),
        |_, _, cx| {
            let press = cx.listener(|stage: &mut crate::Stage<Controls>, _, _, _| {
                stage.state.presses.push("send");
            });
            let send = Button::new("send").p(px(8.)).stop_when_disabled();
            let send = send.debug_selector(|| "send".into());
            div()
                .focus_scope()
                .child(
                    Button::new("first")
                        .p(px(8.))
                        .debug_selector(|| "first".into()),
                )
                .child(send.disabled(true).on_click(press))
                .child(Button::new("last"))
                .into_any_element()
        },
    );
    click(cx, "first");
    press(cx, "tab enter space");
    click(cx, "send");
    stage.read_with(cx, |stage, _| assert_eq!(stage.state.presses, ["send"; 2]));
}
