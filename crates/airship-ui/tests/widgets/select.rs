use std::time::Duration;

use airship_ui::{
    DismissReason, FocusScope, Modal, Select, SelectColors, SelectEvent, SelectOption,
};
use gpui::{
    AppContext, Entity, Focusable, InteractiveElement, IntoElement, Modifiers, ParentElement,
    Pixels, ScrollDelta, ScrollEvent, Styled, TestAppContext, VisualTestContext, div, point, px,
    size,
};

use crate::{Stage, click, press, stage};

const ROW: f32 = 28.;

struct Host {
    select: Entity<Select>,
    dismissed: usize,
}

/// A select inside a modal, with room below it.
fn host(cx: &mut TestAppContext) -> (Entity<Select>, Entity<Stage<Host>>, &mut VisualTestContext) {
    let (stage, cx) = stage(
        cx,
        |window, cx| {
            let options = [
                "Åland",
                "Germany",
                "India",
                "Indonesia",
                "New Zealand",
                "Nepal",
            ]
            .map(|name| SelectOption::new(name.to_lowercase(), name));
            let select = cx.new(|cx| Select::new(options.into(), window, cx));
            Host {
                select,
                dismissed: 0,
            }
        },
        |host, _, cx| {
            let trigger = div()
                .debug_selector(|| "select".into())
                .w(px(200.))
                .line_height(px(ROW - 8.))
                .child(host.select.clone());
            Modal::new("modal")
                .on_dismiss(
                    cx.listener(|stage: &mut Stage<Host>, _: &DismissReason, _, _| {
                        stage.state.dismissed += 1;
                    }),
                )
                .child(div().focus_scope().w(px(300.)).h(px(100.)).child(trigger))
                .into_any_element()
        },
    );
    let select = stage.read_with(cx, |stage, _| stage.state.select.clone());
    (select, stage, cx)
}

fn selected(select: &Entity<Select>, cx: &VisualTestContext) -> Option<String> {
    select.read_with(cx, |select, _| {
        select.selected().map(|option| option.value.to_string())
    })
}

fn is_open(select: &Entity<Select>, cx: &VisualTestContext) -> bool {
    select.read_with(cx, |select, _| select.is_open())
}

/// Clicks the option in this row of the open list.
fn click_row(cx: &mut VisualTestContext, row: usize) {
    let trigger = cx.debug_bounds("select").expect("the select is drawn");
    let middle: Pixels = px(1. + ROW * (row as f32 + 0.5));
    cx.simulate_click(
        trigger.bottom_left() + point(px(20.), middle),
        Modifiers::none(),
    );
}

/// Presses the keys one by one and says after each which option is chosen and whether the options
/// are open. A `*` marks a change that the app hears of.
fn after_each(
    select: &Entity<Select>,
    keys: &'static str,
    cx: &mut VisualTestContext,
) -> Vec<String> {
    let mut events = cx.events(select);
    let keys = keys.split(' ').map(|key| {
        press(cx, key);
        let changed = std::iter::from_fn(|| events.try_recv().ok()).count();
        let chosen = selected(select, cx).unwrap_or("none".into());
        let open = if is_open(select, cx) { " open" } else { "" };
        format!("{key}: {chosen}{open}{}", "*".repeat(changed))
    });
    keys.collect()
}

/// Measured in Edge, as are the other tables here.
#[gpui::test]
fn keys_choose_at_once_while_the_options_are_closed(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab");
    let keys = "up down right left up pagedown pagedown pageup home end down n n n g";
    assert_eq!(
        after_each(&select, keys, cx),
        [
            "up: none",
            "down: åland*",
            "right: germany*",
            "left: åland*",
            "up: åland",
            "pagedown: indonesia*",
            "pagedown: nepal*",
            "pageup: india*",
            "home: åland*",
            "end: nepal*",
            "down: nepal",
            "n: new zealand*",
            "n: nepal*",
            "n: new zealand*",
            "g: new zealand",
        ]
    );
}

#[gpui::test]
fn enter_space_f4_and_alt_with_an_arrow_open_the_options(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab");
    for opens in ["enter", "space", "f4", "alt-down", "alt-up"] {
        press(cx, opens);
        assert!(is_open(&select, cx), "{opens}");
        press(cx, "escape");
        assert!(!is_open(&select, cx), "{opens}, then escape");
        assert_eq!(selected(&select, cx), None);
    }
}

#[gpui::test]
fn keys_highlight_in_the_open_options_until_they_close(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab");
    for (keys, chosen) in [
        ("enter down down enter", "germany"),
        ("f4 down right left space f4 escape", "india"),
        ("f4 home tab", "åland"),
        ("f4 n n shift-tab", "nepal"),
        ("f4 up alt-down", "new zealand"),
        ("f4 pageup alt-up", "åland"),
        ("f4 pagedown enter", "nepal"),
        ("f4 home end up escape", "new zealand"),
    ] {
        cx.executor().advance_clock(Duration::from_secs(2));
        let seen = after_each(&select, keys, cx);
        let (last, while_open) = seen.split_last().unwrap();
        assert!(last.ends_with(&format!(": {chosen}*")), "{seen:?}");
        for step in while_open {
            assert!(step.ends_with(" open"), "{step} in {keys}");
        }
        let focused = select.update_in(cx, |select, window, cx| {
            gpui::Focusable::focus_handle(select, cx).is_focused(window)
        });
        assert!(focused, "{keys} took the focus away");
    }
}

#[gpui::test]
fn shift_and_control_change_what_some_keys_do(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab");
    let mut after = |keys: &'static str| {
        cx.executor().advance_clock(Duration::from_secs(2));
        select.update(cx, |select, cx| select.set_selected(Some("india"), cx));
        let seen = after_each(&select, keys, cx);
        press(cx, "escape");
        seen
    };
    for (keys, chosen) in [
        ("f4 up enter", "germany*"),
        ("f4 shift-up enter", "germany*"),
        ("f4 ctrl-up enter", "germany*"),
        ("f4 shift-down enter", "indonesia*"),
        ("f4 ctrl-down enter", "indonesia*"),
        ("f4 shift-home enter", "åland*"),
        ("f4 ctrl-home enter", "åland*"),
        ("f4 shift-end enter", "nepal*"),
        ("f4 ctrl-end enter", "nepal*"),
        ("f4 shift-pageup enter", "åland*"),
        ("f4 ctrl-pageup enter", "åland*"),
        ("f4 shift-pagedown enter", "nepal*"),
        ("f4 ctrl-pagedown enter", "nepal*"),
        ("f4 up shift-enter", "germany*"),
        ("f4 up ctrl-enter", "germany*"),
        ("f4 up alt-enter", "germany*"),
        ("f4 up shift-escape", "germany*"),
        ("f4 shift-f4 enter", "india"),
        ("f4 shift-right enter", "india"),
        ("f4 ctrl-right enter", "india"),
        ("f4 shift-space enter", "india"),
        ("f4 ctrl-space enter", "india"),
    ] {
        let seen = after(keys);
        assert!(seen[1].ends_with(" open"), "{seen:?}");
        assert!(seen[2].ends_with(&format!(": {chosen}")), "{seen:?}");
    }
    for (key, now) in [
        ("shift-enter", "india open"),
        ("shift-space", "india open"),
        ("shift-f4", "india open"),
        ("ctrl-enter", "india"),
        ("ctrl-space", "india"),
        ("ctrl-f4", "india"),
        ("alt-enter", "india"),
        ("down", "indonesia*"),
        ("shift-down", "india"),
        ("ctrl-down", "india"),
        ("up", "germany*"),
        ("shift-up", "india"),
        ("ctrl-up", "india"),
        ("home", "åland*"),
        ("shift-home", "india"),
        ("ctrl-home", "india"),
        ("end", "nepal*"),
        ("shift-end", "india"),
        ("pagedown", "nepal*"),
        ("shift-pagedown", "india"),
        ("ctrl-pagedown", "india"),
        ("pageup", "åland*"),
        ("shift-pageup", "india"),
        ("ctrl-pageup", "india"),
    ] {
        assert_eq!(after(key), [format!("{key}: {now}")]);
    }
}

/// The mouse shows an option, and only a click on it chooses.
#[gpui::test]
fn the_option_under_the_mouse_is_not_chosen_by_escape(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab enter down");
    let trigger = cx.debug_bounds("select").expect("the select is drawn");
    let row = trigger.bottom_left() + point(px(20.), px(ROW * 3.5));
    cx.simulate_mouse_move(row, None, Modifiers::none());
    press(cx, "escape");
    assert_eq!(selected(&select, cx).as_deref(), Some("åland"));
}

#[gpui::test]
fn choosing_the_same_option_changes_nothing(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    select.update(cx, |select, cx| select.set_selected(Some("india"), cx));
    let mut events = cx.events(&select);
    press(cx, "tab enter enter");
    assert!(!is_open(&select, cx));
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn typing_finds_a_label(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab");
    cx.simulate_input("indo");
    assert_eq!(selected(&select, cx).as_deref(), Some("indonesia"));
    // A space belongs to the search once it has begun.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.simulate_input("new");
    press(cx, "space");
    cx.simulate_input("z");
    assert_eq!(selected(&select, cx).as_deref(), Some("new zealand"));
    assert!(!is_open(&select, cx));
    // After a pause the search starts over, and a space opens the options.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.simulate_input("i");
    assert_eq!(selected(&select, cx).as_deref(), Some("india"));
    cx.executor().advance_clock(Duration::from_secs(2));
    press(cx, "space");
    assert!(is_open(&select, cx));
}

#[gpui::test]
fn the_mouse_chooses(cx: &mut TestAppContext) {
    let (select, stage, cx) = host(cx);
    click(cx, "select");
    assert!(is_open(&select, cx));
    click_row(cx, 4);
    assert_eq!(selected(&select, cx).as_deref(), Some("new zealand"));
    assert!(!is_open(&select, cx));

    click(cx, "select");
    click(cx, "select");
    assert!(!is_open(&select, cx));
    assert_eq!(stage.read_with(cx, |stage, _| stage.state.dismissed), 0);
}

#[gpui::test]
fn an_option_without_a_label_has_a_row_as_tall_as_the_others(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    let options = [("none", ""), ("some", "Some"), ("all", "All")];
    let options = options.map(|(value, label)| SelectOption::new(value, label));
    select.update(cx, |select, cx| {
        select.set_options(options.into(), cx);
    });

    click(cx, "select");
    click_row(cx, 1);
    assert_eq!(selected(&select, cx).as_deref(), Some("some"));
}

#[gpui::test]
fn escape_closes_the_options_before_the_modal(cx: &mut TestAppContext) {
    let (select, stage, cx) = host(cx);
    let dismissed = |cx: &VisualTestContext| stage.read_with(cx, |stage, _| stage.state.dismissed);
    press(cx, "tab enter down escape");
    assert!(!is_open(&select, cx));
    assert_eq!(selected(&select, cx).as_deref(), Some("åland"));
    assert_eq!(dismissed(cx), 0);
    press(cx, "escape");
    assert_eq!(dismissed(cx), 1);
}

#[gpui::test]
fn the_options_close_when_focus_or_the_mouse_goes_elsewhere(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    press(cx, "tab enter down");
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert!(!is_open(&select, cx));
    assert_eq!(selected(&select, cx).as_deref(), Some("åland"));

    click(cx, "select");
    press(cx, "down");
    let trigger = cx.debug_bounds("select").expect("the select is drawn");
    let beside = trigger.top_right() + point(px(20.), px(5.));
    cx.simulate_click(beside, Modifiers::none());
    assert!(!is_open(&select, cx));
    assert_eq!(selected(&select, cx).as_deref(), Some("germany"));

    click(cx, "select");
    press(cx, "down");
    click(cx, "select");
    assert_eq!(selected(&select, cx).as_deref(), Some("india"));
}

#[gpui::test]
fn a_long_list_opens_at_the_selected_option(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    select.update(cx, |select, cx| {
        let options = (0..100).map(|n| SelectOption::new(n.to_string(), format!("Option {n}")));
        select.set_options(options.collect(), cx);
        select.set_selected(Some("99"), cx);
    });
    cx.run_until_parked();
    click(cx, "select");
    // The last row that fits is the last option.
    click_row(cx, 5);
    let chosen: usize = selected(&select, cx).unwrap().parse().unwrap();
    assert!(chosen > 90, "chose {chosen}");
}

#[gpui::test]
fn new_options_keep_the_selected_value(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    let us = || SelectOption::new("us", "United States");
    select.update(cx, |select, cx| {
        select.set_selected(Some("india"), cx);
        select.set_options(vec![us(), SelectOption::new("india", "Bharat")], cx);
        assert_eq!(
            select.selected().map(|option| option.label.as_ref()),
            Some("Bharat")
        );
        select.set_options(vec![us()], cx);
        assert_eq!(select.selected(), None);
    });
}

#[gpui::test]
fn a_disabled_select_does_not_open(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    select.update(cx, |select, cx| select.set_disabled(true, cx));
    cx.run_until_parked();
    click(cx, "select");
    press(cx, "tab enter");
    assert!(!is_open(&select, cx));
}

#[gpui::test]
fn a_select_that_is_disabled_while_open_chooses_what_the_keys_led_to(cx: &mut TestAppContext) {
    for (keys, chosen) in [("tab f4 down down", Some("germany")), ("tab f4", None)] {
        let mut cx = cx.clone();
        let (select, _, cx) = host(&mut cx);
        press(cx, keys);
        let mut events = cx.events(&select);
        select.update(cx, |select, cx| select.set_disabled(true, cx));
        cx.run_until_parked();
        assert!(!is_open(&select, cx));
        assert_eq!(selected(&select, cx).as_deref(), chosen);
        let changes = std::iter::from_fn(|| events.try_recv().ok()).count();
        assert_eq!(changes, usize::from(chosen.is_some()));
        press(cx, "down");
        select.update(cx, |select, cx| select.set_disabled(false, cx));
        cx.run_until_parked();
        assert!(!is_open(&select, cx));
        assert_eq!(selected(&select, cx).as_deref(), chosen);
    }
}

/// Measured in the popup of Edge 159: the highlight and what the keys led to stay in their rows,
/// whatever option stands there now.
#[gpui::test]
fn new_options_leave_the_highlight_in_its_row(cx: &mut TestAppContext) {
    let options = |rows: &[usize]| -> Vec<_> {
        let of = |row: &usize| SelectOption::new(row.to_string(), format!("Row {row}"));
        rows.iter().map(of).collect()
    };
    // The list has rows 0 to 5 with row 2 chosen. A star is a change that the app hears of.
    for (before, now, table) in [
        (
            "tab f4",
            &[9, 0, 1, 2, 3, 4, 5][..],
            &[
                ("escape", "2"),
                ("alt-up", "2"),
                ("tab", "1*"),
                ("shift-tab", "1*"),
                ("enter", "1*"),
                ("down enter", "2"),
                ("down escape", "2"),
                ("up escape", "0*"),
                ("r escape", "2"),
            ][..],
        ),
        (
            "tab f4",
            &[1, 2, 3, 4, 5],
            &[("escape", "2"), ("enter", "3*"), ("down enter", "4*")],
        ),
        (
            "tab f4",
            &[0, 1, 3, 4, 5],
            &[("escape", "none"), ("enter", "3*")],
        ),
        (
            "tab f4",
            &[1, 2],
            &[("escape", "2"), ("enter", "2"), ("down enter", "1*")],
        ),
        (
            "tab f4",
            &[2, 3],
            &[("up enter", "3*"), ("down escape", "2")],
        ),
        (
            "tab f4 down",
            &[0, 1, 2, 3, 4, 5],
            &[("escape", "3*"), ("alt-down", "3*"), ("tab", "3*")],
        ),
        (
            "tab f4 down",
            &[9, 0, 1, 2, 3, 4, 5],
            &[("escape", "2"), ("tab", "2"), ("down enter", "3*")],
        ),
        (
            "tab f4 down up",
            &[9, 0, 1, 2, 3, 4, 5],
            &[("escape", "1*")],
        ),
        (
            "tab f4 down",
            &[0, 1, 2, 4, 5],
            &[("escape", "4*"), ("enter", "4*")],
        ),
        (
            "tab f4 down",
            &[1, 2, 3, 4, 5],
            &[("escape", "4*"), ("up enter", "3*")],
        ),
        // No row is left where the keys had led. Escape then leaves nothing chosen.
        (
            "tab f4 down",
            &[1, 2],
            &[
                ("escape", "none*"),
                ("enter", "2"),
                ("tab", "2"),
                ("down escape", "1*"),
                ("up enter", "2"),
            ],
        ),
        (
            "tab f4 down",
            &[0, 1, 2],
            &[
                ("down escape", "none*"),
                ("up enter", "1*"),
                ("home enter", "0*"),
            ],
        ),
        ("tab f4 down", &[], &[("escape", "none"), ("enter", "none")]),
    ] {
        for (keys, chosen) in table {
            let mut cx = cx.clone();
            let (select, _, cx) = host(&mut cx);
            select.update(cx, |select, cx| {
                select.set_options(options(&[0, 1, 2, 3, 4, 5]), cx);
                select.set_selected(Some("2"), cx);
            });
            press(cx, before);
            select.update(cx, |select, cx| select.set_options(options(now), cx));
            cx.run_until_parked();
            assert!(is_open(&select, cx), "{now:?}");
            let seen = after_each(&select, keys, cx);
            let last = seen.last().unwrap();
            let at = format!("{before}, {now:?}: {seen:?}");
            assert!(last.ends_with(&format!(": {chosen}")), "{at}");
        }
    }
}

#[gpui::test]
fn new_options_leave_the_highlight_of_the_mouse_in_its_row(cx: &mut TestAppContext) {
    for (key, chosen) in [("enter", "germany"), ("tab", "germany"), ("escape", "chad")] {
        let mut cx = cx.clone();
        let (select, _, cx) = host(&mut cx);
        press(cx, "tab f4 down");
        let trigger = cx.debug_bounds("select").expect("the select is drawn");
        let row = trigger.bottom_left() + point(px(20.), px(ROW * 2.5));
        cx.simulate_mouse_move(row, None, Modifiers::none());
        select.update(cx, |select, cx| {
            let names = ["Chad", "Åland", "Germany", "India"];
            let options = names.map(|name| SelectOption::new(name.to_lowercase(), name));
            select.set_options(options.into(), cx);
        });
        cx.run_until_parked();
        press(cx, key);
        assert_eq!(selected(&select, cx).as_deref(), Some(chosen), "{key}");
    }
}

/// Edge does so too, also if only the label of one option is another.
#[gpui::test]
fn new_options_scroll_the_list_back_to_the_highlight(cx: &mut TestAppContext) {
    let options = || (0..60).map(|n| SelectOption::new(n.to_string(), format!("Row {n}")));
    let clicked_after = |has_new: bool| {
        let mut cx = cx.clone();
        let (select, _, cx) = host(&mut cx);
        select.update(cx, |select, cx| select.set_options(options().collect(), cx));
        press(cx, "tab f4 down down");
        let trigger = cx.debug_bounds("select").expect("the select is drawn");
        let position = trigger.bottom_left() + point(px(20.), px(ROW * 2.5));
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-600.))),
            ..Default::default()
        });
        cx.run_until_parked();
        if has_new {
            select.update(cx, |select, cx| select.set_options(options().collect(), cx));
            cx.run_until_parked();
        }
        click_row(cx, 2);
        let chosen = selected(&select, cx).unwrap();
        chosen.parse::<usize>().unwrap()
    };
    assert!(clicked_after(false) > 15);
    assert!(clicked_after(true) < 5);
}

/// A select with a choice that the user can take back.
fn clearable(cx: &mut TestAppContext) -> (Entity<Select>, &mut VisualTestContext) {
    let (select, _, cx) = host(cx);
    select.update(cx, |select, cx| {
        select.set_placeholder("Any country", cx);
        select.set_clearable(true, cx);
        select.set_selected(Some("germany"), cx);
    });
    cx.run_until_parked();
    (select, cx)
}

#[gpui::test]
fn the_row_above_the_options_takes_the_choice_back(cx: &mut TestAppContext) {
    let (select, cx) = clearable(cx);
    let mut events = cx.events(&select);
    press(cx, "tab enter home enter");
    assert_eq!(selected(&select, cx), None);
    assert_eq!(events.try_recv().ok(), Some(SelectEvent::Changed));

    // With nothing chosen the list opens at that row, and it changes nothing.
    press(cx, "enter enter");
    assert!(!is_open(&select, cx));
    assert!(events.try_recv().is_err());

    press(cx, "enter down enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("åland"));
    press(cx, "enter up enter");
    assert_eq!(selected(&select, cx), None);
    press(cx, "enter end enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("nepal"));
}

#[gpui::test]
fn the_mouse_takes_the_choice_back(cx: &mut TestAppContext) {
    let (select, cx) = clearable(cx);
    click(cx, "select");
    click_row(cx, 0);
    assert_eq!(selected(&select, cx), None);
    assert!(!is_open(&select, cx));

    click(cx, "select");
    click_row(cx, 1);
    assert_eq!(selected(&select, cx).as_deref(), Some("åland"));
}

#[gpui::test]
fn typing_finds_the_row_above_the_options(cx: &mut TestAppContext) {
    let (select, cx) = clearable(cx);
    press(cx, "tab");
    cx.simulate_input("any");
    assert_eq!(selected(&select, cx), None);
}

/// The row counts as one of the entries, and it is the chosen one while no
/// option is.
#[gpui::test]
fn a_screen_reader_finds_the_row_that_takes_the_choice_back(cx: &mut TestAppContext) {
    let (select, cx) = clearable(cx);
    cx.simulate_accessibility_activation();
    press(cx, "tab enter");
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility is on");
    for fact in [r#""label": "Any country""#, r#""size_of_set": 7"#] {
        assert!(tree.contains(fact), "{fact} is missing from {tree}");
    }
    assert_eq!(tree.matches(r#""selected": true"#).count(), 1, "{tree}");

    press(cx, "home enter enter");
    assert_eq!(selected(&select, cx), None);
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility is on");
    assert_eq!(tree.matches(r#""selected": true"#).count(), 1, "{tree}");
}

/// A flag says little to a screen reader, and nobody can type it.
#[gpui::test]
fn an_option_is_spoken_and_found_by_its_name(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    cx.simulate_accessibility_activation();
    select.update(cx, |select, cx| {
        let option = |code: &str, sign: &str, name: &str| {
            SelectOption::new(code.to_owned(), sign.to_owned()).with_name(name.to_owned())
        };
        let options = vec![option("de", "🇩🇪", "DE +49"), option("in", "🇮🇳", "IN +91")];
        select.set_options(options, cx);
    });
    press(cx, "tab enter");
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree = tree.expect("accessibility is on");
    assert!(tree.contains(r#""label": "IN +91""#), "{tree}");
    cx.simulate_input("in");
    press(cx, "enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("in"));
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree = tree.expect("accessibility is on");
    assert!(tree.contains(r#""value": "IN +91""#), "{tree}");
}

/// As in a browser, whose control is as high without words as with them.
#[gpui::test]
fn a_select_keeps_its_height_without_words(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |window, cx| {
            let options = [
                SelectOption::new("none", ""),
                SelectOption::new("one", "One"),
            ];
            cx.new(|cx| Select::new(options.into(), window, cx))
        },
        |select, _, _| {
            let trigger = div().debug_selector(|| "select".into());
            trigger.w(px(200.)).child(select.clone()).into_any_element()
        },
    );
    let select = stage.read_with(cx, |stage, _| stage.state.clone());
    let heights = ["none", "one"].map(|value| {
        select.update_in(cx, |select, _, cx| select.set_selected(Some(value), cx));
        cx.run_until_parked();
        let bounds = cx.debug_bounds("select").expect("the select is drawn");
        bounds.size.height
    });
    assert_eq!(heights[0], heights[1]);
}

/// The top of the control in a window that is 300 px high, how many options it has, and where the
/// list is then.
#[gpui::test]
fn the_options_leave_the_control_in_sight(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |window, cx| (cx.new(|cx| Select::new(vec![], window, cx)), 0.),
        |(select, top), _, _| {
            div()
                .size_full()
                .pt(px(*top))
                .line_height(px(ROW - 8.))
                .child(select.clone())
                .into_any_element()
        },
    );
    cx.simulate_resize(size(px(400.), px(300.)));
    let cases = [
        (20., 3, (40., 126.)),
        (20., 30, (40., 300.)),
        (100., 30, (120., 300.)),
        (200., 3, (114., 200.)),
        (190., 3, (210., 296.)),
        (240., 3, (154., 240.)),
        (200., 30, (0., 200.)),
    ];
    for (top, count, (from, to)) in cases {
        let options = |ix| SelectOption::new(format!("{ix}"), format!("Option {ix}"));
        let select = stage.update(cx, |stage, cx| {
            stage.state.1 = top;
            cx.notify();
            stage.state.0.clone()
        });
        select.update(cx, |it, cx| {
            it.set_options((0..count).map(options).collect(), cx)
        });
        let focus = select.read_with(cx, |it, cx| it.focus_handle(cx));
        crate::focus(cx, &focus);
        press(cx, "enter");
        cx.run_until_parked();
        let border = SelectColors::default().options_border;
        let quads = cx.update(|window, _| (window.painted_quads(), window.scale_factor()));
        let list = quads.0.iter().find(|quad| quad.border_color == border);
        let list = list.expect("the options are drawn").bounds;
        let edges = [list.top(), list.bottom()].map(|it| it.as_f32() / quads.1);
        assert_eq!(edges, [from, to], "{count} options at {top}");
        press(cx, "escape");
    }
}

/// A select in a box 100 px wide, with a line under its words.
fn narrow<'a>(
    labels: &[&'static str],
    cx: &'a mut TestAppContext,
) -> (Entity<Select>, &'a mut VisualTestContext) {
    let options = labels.iter().map(|label| SelectOption::new(*label, *label));
    let options: Vec<_> = options.collect();
    let (stage, cx) = stage(
        cx,
        |window, cx| cx.new(|cx| Select::new(options, window, cx)),
        |select, _, _| {
            let trigger = div().debug_selector(|| "select".into());
            trigger
                .w(px(100.))
                .line_height(px(ROW - 8.))
                .underline()
                .child(select.clone())
                .into_any_element()
        },
    );
    cx.simulate_resize(size(px(400.), px(300.)));
    (stage.read_with(cx, |stage, _| stage.state.clone()), cx)
}

/// Where the lines under words are, as they are and as they show: left, top and width.
fn lines(cx: &mut VisualTestContext) -> Vec<([f32; 3], [f32; 3])> {
    cx.run_until_parked();
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let edges = |it: gpui::Bounds<gpui::ScaledPixels>| {
            [it.left(), it.top(), it.size.width].map(|it| it.as_f32() / scale)
        };
        let lines = window.painted_underlines().into_iter();
        let lines = lines.map(|it| {
            let shown = it.bounds.intersect(&it.content_mask.bounds);
            (edges(it.bounds), edges(shown))
        });
        lines.collect()
    })
}

/// Measured in Edge, which cuts the words off without dots, and writes a line break as a space.
#[gpui::test]
fn a_name_longer_than_the_control_is_cut_off(cx: &mut TestAppContext) {
    let (select, cx) = narrow(&["Longer than the control", "Longer\nthan the control"], cx);
    let mut shown = |value: &str| {
        select.update_in(cx, |it, _, cx| it.set_selected(Some(value), cx));
        lines(cx)
    };
    let first = shown("Longer than the control");
    let [(whole, seen)] = first[..] else {
        panic!("one line: {first:?}")
    };
    assert!(whole[2] > 150., "{first:?}");
    assert!(seen[2] <= 100., "{first:?}");
    assert_eq!(shown("Longer\nthan the control"), first);
}

/// As in a browser: the list is as wide as its longest name and at least as wide as the control.
#[gpui::test]
fn the_options_are_as_wide_as_their_longest_name(cx: &mut TestAppContext) {
    let (select, cx) = narrow(&["a"], cx);
    let press_open = |labels: &[&'static str], cx: &mut VisualTestContext| {
        let options = labels.iter().map(|label| SelectOption::new(*label, *label));
        select.update(cx, |it, cx| it.set_options(options.collect(), cx));
        let focus = select.read_with(cx, |it, cx| it.focus_handle(cx));
        crate::focus(cx, &focus);
        press(cx, "enter");
        let texts = lines(cx);
        let border = SelectColors::default().options_border;
        let quads = cx.update(|window, _| (window.painted_quads(), window.scale_factor()));
        let list = quads.0.iter().find(|quad| quad.border_color == border);
        let list = list.expect("the options are drawn").bounds;
        press(cx, "escape");
        let width = list.size.width.as_f32() / quads.1;
        (width, list.size.height.as_f32() / quads.1, texts)
    };
    let (width, ..) = press_open(&["a", "b"], cx);
    assert_eq!(width, 100.);

    let (width, height, texts) = press_open(&["a", "A name that is longer", "Two\nlines"], cx);
    let longest = texts.iter().map(|it| it.1[2]).fold(0., f32::max);
    assert!((width - longest - 18.).abs() < 1.1, "{width} for {longest}");
    assert_eq!(height, 3. * ROW + 2.);

    let long = "A name that is so long that no window of this size could ever show all of it";
    let (width, height, _) = press_open(&["a", long], cx);
    assert_eq!((width, height), (392., 2. * ROW + 2.));
}
