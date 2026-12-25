use std::time::Duration;

use airship_ui::{DismissReason, FocusScope, Modal, Select, SelectEvent, SelectOption};
use gpui::{
    AppContext, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement, Pixels, Styled,
    TestAppContext, VisualTestContext, div, point, px,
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

#[gpui::test]
fn the_arrow_keys_choose(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    let mut events = cx.events(&select);
    press(cx, "tab enter down down enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("india"));
    assert_eq!(events.try_recv().ok(), Some(SelectEvent::Changed));
    press(cx, "down");
    assert!(is_open(&select, cx));
    press(cx, "up enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("germany"));
    press(cx, "space end down enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("nepal"));
    press(cx, "space home up enter");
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
    press(cx, "enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("indonesia"));
    // A space belongs to the search once it has begun.
    cx.simulate_input("new z");
    press(cx, "enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("new zealand"));
    // After a pause the search starts over, and a space chooses.
    cx.simulate_input("g");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.simulate_input("i");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.simulate_input(" ");
    assert_eq!(selected(&select, cx).as_deref(), Some("india"));
    assert!(!is_open(&select, cx));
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
    assert_eq!(selected(&select, cx), None);
    assert_eq!(dismissed(cx), 0);
    press(cx, "escape");
    assert_eq!(dismissed(cx), 1);
}

#[gpui::test]
fn the_options_close_when_focus_or_the_mouse_goes_elsewhere(cx: &mut TestAppContext) {
    let (select, _, cx) = host(cx);
    click(cx, "select");
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert!(!is_open(&select, cx));

    click(cx, "select");
    let trigger = cx.debug_bounds("select").expect("the select is drawn");
    let beside = trigger.top_right() + point(px(20.), px(5.));
    cx.simulate_click(beside, Modifiers::none());
    assert!(!is_open(&select, cx));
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
fn typing_looks_among_the_options_only(cx: &mut TestAppContext) {
    let (select, cx) = clearable(cx);
    press(cx, "tab");
    cx.simulate_input("indo");
    press(cx, "enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("indonesia"));
    // The row above the options is no option to find.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.simulate_input("any");
    press(cx, "enter");
    assert_eq!(selected(&select, cx).as_deref(), Some("indonesia"));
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
