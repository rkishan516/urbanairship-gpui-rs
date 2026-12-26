use std::time::{Duration, Instant};

use airship_ui::{FocusScope, InputColors, ScrollArea, ScrollState, TextInput, TextInputEvent};
use gpui::{
    AppContext, Axis, ClipboardItem, Entity, EntityInputHandler, Focusable, IntoElement, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, PlatformInput, Point,
    Styled, TestAppContext, VisualTestContext, div, point, px, size,
};

use crate::stage;

const LINE: f32 = 20.;
/// How far the caret is below the top of its row. A field shows the caret and not the row.
const ABOVE: f32 = 3.5;

struct Form {
    input: Entity<TextInput>,
    events: Vec<TextInputEvent>,
}

fn form(
    cx: &mut TestAppContext,
    multi_line: bool,
) -> (
    Entity<crate::Stage<Form>>,
    Entity<TextInput>,
    &mut VisualTestContext,
) {
    let (stage, cx) = stage(
        cx,
        |window, cx| {
            let input = cx.new(|cx| {
                if multi_line {
                    TextInput::multi_line(window, cx)
                } else {
                    TextInput::single_line(window, cx)
                }
            });
            cx.subscribe(&input, |stage: &mut crate::Stage<Form>, _, event, _| {
                stage.state.events.push(*event);
            })
            .detach();
            window.focus(&input.focus_handle(cx), cx);
            Form {
                input,
                events: Vec::new(),
            }
        },
        |form, _, _| {
            div()
                .focus_scope()
                .w(px(200.))
                .text_size(px(10.))
                .line_height(px(LINE))
                .child(form.input.clone())
                .into_any_element()
        },
    );
    let input = stage.read_with(cx, |stage, _| stage.state.input.clone());
    (stage, input, cx)
}

fn text(input: &Entity<TextInput>, cx: &VisualTestContext) -> String {
    input.read_with(cx, |input, _| input.text().to_owned())
}

fn selected(input: &Entity<TextInput>, cx: &VisualTestContext) -> String {
    input.read_with(cx, |input, _| input.selected_text().to_owned())
}

/// Where the glyph boundary at UTF-16 `offset` is drawn.
fn boundary(input: &Entity<TextInput>, offset: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input
                .bounds_for_range(offset..offset, Default::default(), window, cx)
                .expect("the input has been drawn")
                .origin
        })
    }) + point(px(1.), px(LINE / 2.))
}

#[gpui::test]
fn typing_edits_the_text_and_reports_each_change(cx: &mut TestAppContext) {
    let (stage, input, cx) = form(cx, false);
    cx.simulate_input("hi there");
    cx.simulate_keystrokes("backspace enter");
    assert_eq!(text(&input, cx), "hi ther");
    stage.read_with(cx, |stage, _| {
        let events = &stage.state.events;
        assert_eq!(events.len(), 10);
        assert_eq!(events.last(), Some(&TextInputEvent::Submitted));
    });
}

#[gpui::test]
fn keyboard_moves_selects_and_erases(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one two three");
    cx.simulate_keystrokes("left left shift-left shift-left");
    assert_eq!(selected(&input, cx), "hr");
    cx.simulate_input("X");
    assert_eq!(text(&input, cx), "one two tXee");
    cx.simulate_keystrokes("home delete shift-end");
    assert_eq!(selected(&input, cx), "ne two tXee");
    cx.simulate_keystrokes("right shift-home shift-right");
    assert_eq!(selected(&input, cx), "e two tXee");
    cx.simulate_keystrokes("secondary-a backspace");
    assert_eq!(text(&input, cx), "");
}

#[gpui::test]
fn control_moves_by_word(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one two three");
    cx.simulate_keystrokes("ctrl-left ctrl-backspace");
    assert_eq!(text(&input, cx), "one three");
    cx.simulate_keystrokes("ctrl-home ctrl-shift-right");
    // Only browsers on Windows go on to the next word.
    let expected = if cfg!(windows) { "one " } else { "one" };
    assert_eq!(selected(&input, cx), expected);
}

/// What is selected, from start to end in UTF-16 units.
fn selection(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> [usize; 2] {
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            let selection = input.selected_text_range(true, window, cx);
            let range = selection.expect("the field takes text").range;
            [range.start, range.end]
        })
    })
}

/// Presses each key and compares what is selected after it.
fn press_all(input: &Entity<TextInput>, table: &[(&str, [usize; 2])], cx: &mut VisualTestContext) {
    for (ix, (key, expected)) in table.iter().enumerate() {
        cx.simulate_keystrokes(key);
        assert_eq!(selection(input, cx), *expected, "{key}, key {ix}");
    }
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn up_and_down_go_to_the_ends_of_a_single_line(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one two three");
    let table = [
        ("up", [0, 0]),
        ("down", [13, 13]),
        ("pageup", [0, 0]),
        ("pagedown", [13, 13]),
        ("ctrl-up", [0, 0]),
        ("ctrl-down", [13, 13]),
        ("shift-pageup", [0, 13]),
        ("right", [13, 13]),
        ("shift-up", [0, 13]),
        ("left", [0, 0]),
        ("shift-down", [0, 13]),
    ];
    press_all(&input, &table, cx);
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn control_with_up_and_down_moves_by_paragraph(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, true);
    let long = "word ".repeat(12);
    cx.simulate_input(&format!("abc def\nghi {long}\n\nxy\nzz"));
    cx.run_until_parked();
    let last_row = boundary(&input, 72, cx).y;
    assert!(last_row > px(LINE * 2.), "the second paragraph wraps");
    let table = [
        ("ctrl-home", [0, 0]),
        ("right", [1, 1]),
        ("right", [2, 2]),
        ("ctrl-down", [10, 10]),
        ("ctrl-down", [73, 73]),
        ("ctrl-down", [76, 76]),
        ("ctrl-down", [79, 79]),
        ("ctrl-down", [79, 79]),
        ("left", [78, 78]),
        ("ctrl-up", [75, 75]),
        ("ctrl-up", [73, 73]),
    ];
    press_all(&input, &table, cx);
    cx.simulate_keystrokes("ctrl-up");
    let caret = selection(&input, cx)[0];
    assert_eq!(boundary(&input, caret, cx).y, last_row);
    cx.simulate_keystrokes("ctrl-up ctrl-up");
    assert_eq!(selection(&input, cx), [0, 0]);
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn page_keys_move_the_caret_by_what_the_field_shows(cx: &mut TestAppContext) {
    let (input, cx) = full(cx);
    // Two of the three rows that show, and the caret goes to the top.
    for (key, caret, gone) in [
        ("pagedown", 4, 45. + ABOVE),
        ("pagedown", 8, 85. + ABOVE),
        ("pageup", 4, 45. + ABOVE),
        ("pageup", 0, 5. + ABOVE),
    ] {
        cx.simulate_keystrokes(key);
        assert_eq!(selection(&input, cx), [caret, caret], "{key}");
        assert_eq!(scrolled(&input, cx), gone, "{key}");
    }
    cx.simulate_keystrokes("ctrl-end shift-pageup");
    assert_eq!(selection(&input, cx), [19, 23]);
}

struct Fields {
    one: Entity<TextInput>,
    many: Entity<TextInput>,
    page: ScrollState,
}

/// A field for one line above one for many, on a page that is longer than its view.
fn fields(
    cx: &mut TestAppContext,
) -> (
    Entity<TextInput>,
    Entity<TextInput>,
    ScrollState,
    &mut VisualTestContext,
) {
    let (stage, cx) = stage(
        cx,
        |window, cx| Fields {
            one: cx.new(|cx| TextInput::single_line(window, cx)),
            many: cx.new(|cx| TextInput::multi_line(window, cx)),
            page: ScrollState::new(cx),
        },
        |fields, window, cx| {
            let content = div()
                .flex_none()
                .h(px(1000.))
                .child(fields.one.clone())
                .child(fields.many.clone());
            let page = ScrollArea::new("page", Axis::Vertical, &fields.page, window, cx);
            div()
                .focus_scope()
                .flex()
                .flex_col()
                .size(px(200.))
                .text_size(px(10.))
                .line_height(px(LINE))
                .child(page.child(content))
                .into_any_element()
        },
    );
    let (one, many, page) = stage.read_with(cx, |stage, _| {
        let fields = &stage.state;
        (fields.one.clone(), fields.many.clone(), fields.page.clone())
    });
    (one, many, page, cx)
}

#[gpui::test]
fn tab_selects_the_text_of_a_single_line(cx: &mut TestAppContext) {
    let (one, many, _, cx) = fields(cx);
    one.update(cx, |input, cx| input.set_text("one two", cx));
    many.update(cx, |input, cx| input.set_text("ab\ncd", cx));
    let focused = |input: &Entity<TextInput>, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| input.focus_handle(cx).is_focused(window))
    };
    while !focused(&one, cx) {
        cx.simulate_keystrokes("tab");
    }
    assert_eq!(selected(&one, cx), "one two");
    cx.simulate_keystrokes("tab");
    assert!(focused(&many, cx));
    assert_eq!(
        selection(&many, cx),
        [5, 5],
        "a field for many lines keeps its caret"
    );

    cx.simulate_keystrokes("shift-tab right left");
    assert_eq!(selection(&one, cx), [6, 6]);
    cx.simulate_keystrokes("tab shift-tab");
    assert_eq!(selected(&one, cx), "one two", "also when it comes back");

    let inside = boundary(&one, 3, cx);
    cx.simulate_click(inside, Modifiers::none());
    assert_eq!(selection(&one, cx), [3, 3]);
    cx.simulate_keystrokes("tab");
    cx.simulate_click(inside, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selection(&one, cx), [3, 3], "a click puts the caret");
    cx.simulate_keystrokes("tab");
    crate::focus(cx, &one.read_with(cx, |input, cx| input.focus_handle(cx)));
    cx.run_until_parked();
    assert_eq!(
        selection(&one, cx),
        [3, 3],
        "the app gives the focus, not tab"
    );
}

#[gpui::test]
fn a_long_line_shows_its_start_while_nobody_edits_it(cx: &mut TestAppContext) {
    let (one, _, _, cx) = fields(cx);
    let place = |at, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        boundary(&one, at, cx).x
    };
    let focus = one.read_with(cx, |input, cx| input.focus_handle(cx));
    crate::focus(cx, &focus);
    cx.simulate_input(&"word ".repeat(20));
    let start = px(1.);
    assert!(place(0, cx) < px(-100.), "it shows the caret at the end");
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(place(0, cx), start);
    cx.simulate_keystrokes("tab");
    assert_eq!(selection(&one, cx), [0, 100]);
    assert_eq!(place(0, cx), start);
    cx.simulate_keystrokes("home secondary-a");
    assert_eq!(place(0, cx), start);
}

#[cfg(windows)]
#[test]
fn a_long_line_from_right_to_left_shows_its_start_while_nobody_edits_it() {
    let mut cx = crate::kerning::directwrite();
    let (one, _, _, cx) = fields(&mut cx);
    one.update(cx, |input, cx| {
        input.set_rtl(true, cx);
        input.set_style(|style| style.text_right(), cx);
        input.set_text(&"\u{5d0}\u{5d1}\u{5d2} ".repeat(30), cx);
    });
    let start = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        boundary(&one, 0, cx).x
    };
    // The bar of the page takes 15 px.
    let at_right = px(180.)..px(186.);
    let shown = start(cx);
    assert!(at_right.contains(&shown), "{shown}");
    let focus = one.read_with(cx, |input, cx| input.focus_handle(cx));
    crate::focus(cx, &focus);
    cx.simulate_keystrokes("end");
    let shown = start(cx);
    assert!(shown > px(250.), "it shows the caret at the end: {shown}");
    cx.simulate_keystrokes("shift-tab");
    let shown = start(cx);
    assert!(at_right.contains(&shown), "{shown}");
}

/// Edge selects the text of a field only when tab moves the focus there.
#[gpui::test]
fn a_tab_that_moves_no_focus_selects_nothing_later(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    let focus = input.read_with(cx, |input, cx| input.focus_handle(cx));
    cx.simulate_input("one two");
    for keys in ["tab", "shift-tab", "ctrl-tab"] {
        cx.simulate_keystrokes(keys);
        cx.simulate_keystrokes("end");
        cx.run_until_parked();
        cx.deactivate_window();
        cx.run_until_parked();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(
            selection(&input, cx),
            [7, 7],
            "{keys}, and the window is back"
        );

        cx.simulate_keystrokes(keys);
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        let inside = boundary(&input, 3, cx);
        cx.simulate_click(inside, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(selection(&input, cx), [3, 3], "{keys}, then a click");

        cx.simulate_keystrokes(keys);
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        crate::focus(cx, &focus);
        assert_eq!(selection(&input, cx), [3, 3], "{keys}, then the app");
    }
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!(selection(&input, cx), [0, 7], "this tab moves the focus");
}

/// The app can take the focus away before the field hears of it.
#[gpui::test]
fn a_press_counts_as_a_press_after_a_tab_that_the_app_undid(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one two");
    cx.run_until_parked();
    let inside = boundary(&input, 3, cx);
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.dispatch_keystroke(gpui::Keystroke::parse("tab").expect("a key"), cx);
        window.defer(cx, |window, cx| window.blur(cx));
    });
    cx.run_until_parked();
    cx.simulate_click(inside, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selection(&input, cx), [3, 3]);
}

#[gpui::test]
fn a_selection_shows_only_with_the_focus(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one two");
    cx.simulate_keystrokes("secondary-a");
    let highlights = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let color = InputColors::default().selection;
        let quads = cx.update(|window, _| window.painted_quads());
        quads
            .iter()
            .filter(|it| it.background == color.into())
            .count()
    };
    assert_eq!(highlights(cx), 1);
    cx.update(|window, cx| window.blur(cx));
    assert_eq!(highlights(cx), 0);
    assert_eq!(selected(&input, cx), "one two", "it is still selected");
    let focus = input.read_with(cx, |input, cx| input.focus_handle(cx));
    crate::focus(cx, &focus);
    assert_eq!(highlights(cx), 1);
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn a_page_key_scrolls_the_page_once_the_caret_is_at_the_end(cx: &mut TestAppContext) {
    let (one, many, page, cx) = fields(cx);
    // The key also puts the row of the caret at the top, but not for a single line. The field for
    // many starts at 20 px, and the letters 3.5 px below that.
    for (input, top) in [(one, 0.), (many, 23.5)] {
        input.update(cx, |input, cx| input.set_text("one two", cx));
        let focus = input.read_with(cx, |input, cx| input.focus_handle(cx));
        crate::focus(cx, &focus);
        let mut press = |key: &str| {
            cx.simulate_keystrokes(key);
            settle(cx);
            let caret = selection(&input, cx)[1];
            (caret, -f32::from(page.handle().offset().y))
        };
        assert_eq!(press("home"), (0, 0.));
        assert_eq!(press("pagedown"), (7, top));
        assert_eq!(press("down"), (7, top));
        assert_eq!(press("pagedown"), (7, top + 175.));
        assert_eq!(press("shift-pagedown"), (7, top + 175.));
        press("pageup");
        assert_eq!(press("pageup"), (0, 0.));
    }
}

/// As in Edge, where it selects up to the end or the start and leaves the page where it is, also
/// once there is nothing more to select.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn a_page_key_with_shift_does_not_scroll(cx: &mut TestAppContext) {
    let (one, _, page, cx) = fields(cx);
    one.update(cx, |input, cx| input.set_text("one two", cx));
    let focus = one.read_with(cx, |input, cx| input.focus_handle(cx));
    crate::focus(cx, &focus);
    for (start, key, selected) in [
        ("home", "shift-pagedown", [0, 7]),
        ("end", "shift-pageup", [0, 7]),
        ("end", "shift-pagedown", [7, 7]),
        ("home", "shift-pageup", [0, 0]),
    ] {
        cx.simulate_keystrokes(start);
        settle(cx);
        page.handle().set_offset(point(px(0.), px(-2.)));
        settle(cx);
        cx.simulate_keystrokes(key);
        settle(cx);
        assert_eq!(selection(&one, cx), selected, "{key} from {start}");
        assert_eq!(page.handle().offset().y, px(-2.), "{key} from {start}");
    }
}

#[gpui::test]
fn clipboard_and_undo(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("abc");
    cx.simulate_keystrokes("secondary-a secondary-x");
    assert_eq!(text(&input, cx), "");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("abc".into())
    );
    cx.write_to_clipboard(ClipboardItem::new_string("two\nlines".into()));
    cx.simulate_keystrokes("secondary-v");
    assert_eq!(text(&input, cx), "two lines");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(text(&input, cx), "");
    cx.simulate_keystrokes("secondary-z secondary-shift-z secondary-shift-z");
    assert_eq!(text(&input, cx), "two lines");
}

#[gpui::test]
fn an_input_method_composes_then_replaces(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("a😀");
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "ni", Some(1..1), window, cx);
            assert_eq!(input.marked_text_range(window, cx), Some(3..5));
            let selection = input.selected_text_range(true, window, cx);
            assert_eq!(selection.map(|s| s.range), Some(4..4));
            input.replace_text_in_range(None, "你", window, cx);
            assert_eq!(input.text(), "a😀你");
            assert_eq!(input.marked_text_range(window, cx), None);
            // Reconversion names the range that it replaces.
            input.replace_text_in_range(Some(1..3), "b", window, cx);
            assert_eq!(input.text(), "ab你");
        });
    });
}

/// As in Edge 159 after `setSelectionRange`.
#[gpui::test]
fn up_and_down_start_from_where_an_input_method_put_the_caret(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, true);
    input.update(cx, |input, cx| {
        input.set_text("boats and many\nab\nboats and many\nboats and many", cx);
    });
    cx.run_until_parked();
    let put = |at: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.set_selected_text_range(at..at, window, cx);
            });
        });
    };
    put(12, cx);
    press_all(&input, &[("down", [17, 17]), ("down", [30, 30])], cx);
    put(20, cx);
    press_all(&input, &[("down", [35, 35])], cx);
}

#[gpui::test]
fn blur_ends_a_composition_within_the_length_limit(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    input.update(cx, |input, cx| input.set_max_length(Some(3), cx));
    cx.simulate_input("abcdef");
    assert_eq!(text(&input, cx), "abc");
    cx.simulate_keystrokes("backspace");
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "long", None, window, cx);
        });
        window.blur(cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&input, cx), "abl");
}

/// Edge puts the caret before the last of the letters "boats" for a click at x 41 of 40 to 48.
#[gpui::test]
fn a_click_on_the_left_half_of_the_last_letter_goes_before_it(cx: &mut TestAppContext) {
    for multi_line in [false, true] {
        let (_, input, cx) = form(cx, multi_line);
        let texts: &[&str] = if multi_line {
            &[
                "b",
                "boats",
                "boats\nboat",
                "boats and boats and boats and boats and boats and boats",
            ]
        } else {
            &["b", "boats"]
        };
        for text in texts {
            input.update(cx, |input, cx| input.set_text(text, cx));
            cx.run_until_parked();
            for end in text.match_indices('\n').map(|it| it.0).chain([text.len()]) {
                let (left, right) = (boundary(&input, end - 1, cx), boundary(&input, end, cx));
                let width = right.x - left.x;
                assert!(width > px(0.), "{text}");
                for (part, wanted) in [(0.1, end - 1), (0.4, end - 1), (0.6, end), (3., end)] {
                    let at = point(left.x - px(1.) + width * part, left.y);
                    cx.simulate_click(at, Modifiers::none());
                    cx.run_until_parked();
                    assert_eq!(selection(&input, cx), [wanted; 2], "{text} {part}");
                }
            }
        }
    }
}

#[gpui::test]
fn mouse_places_extends_and_multi_clicks(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one two three");
    let from = boundary(&input, 4, cx);
    let to = boundary(&input, 9, cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        to + point(px(0.), px(300.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    assert_eq!(selected(&input, cx), "two t");
    cx.simulate_mouse_move(from, None, Modifiers::none());
    assert_eq!(selected(&input, cx), "two t");

    let inside = boundary(&input, 7, cx);
    cx.simulate_click(inside, Modifiers::shift());
    assert_eq!(selected(&input, cx), "two");

    let click = |click_count| MouseDownEvent {
        position: from + point(px(8.), px(0.)),
        button: MouseButton::Left,
        click_count,
        ..Default::default()
    };
    cx.simulate_event(click(2));
    // Only browsers on Windows take the blanks after the word.
    let word = if cfg!(windows) { "two " } else { "two" };
    assert_eq!(selected(&input, cx), word);
    cx.simulate_event(click(3));
    assert_eq!(selected(&input, cx), "one two three");
}

/// As in Edge 159.
#[gpui::test]
fn a_drag_after_a_double_click_selects_by_words(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input("one  two, three. four");
    cx.run_until_parked();
    let inside =
        |at: usize, cx: &mut VisualTestContext| boundary(&input, at, cx) + point(px(1.), px(0.));
    let from = inside(6, cx);
    cx.simulate_event(MouseDownEvent {
        position: from,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    for (at, wanted) in [
        (1, [0, 8]),
        (4, [3, 8]),
        (6, [5, 8]),
        (8, [5, 9]),
        (12, [5, 15]),
        (19, [5, 21]),
    ] {
        let to = inside(at, cx);
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        assert_eq!(selection(&input, cx), wanted, "to {at}");
    }
}

/// As in Edge 159.
#[gpui::test]
fn a_triple_click_takes_the_line_and_its_break(cx: &mut TestAppContext) {
    const LINES: &str = "boats and\nmany here\n\nlast";
    const ENDS_EMPTY: &str = "one\ntwo\n";
    // The text, the rows of the click and of the end of the drag, what each of them selects.
    let table = [
        (LINES, 0, 1, [0, 10], [0, 20]),
        (LINES, 1, 0, [10, 20], [0, 20]),
        (LINES, 1, 2, [10, 20], [10, 21]),
        (LINES, 0, 3, [0, 10], [0, 25]),
        (LINES, 2, 0, [20, 21], [0, 21]),
        (ENDS_EMPTY, 2, 0, [4, 8], [0, 8]),
        (ENDS_EMPTY, 0, 2, [0, 4], [0, 8]),
        (ENDS_EMPTY, 2, 1, [4, 8], [4, 8]),
        (ENDS_EMPTY, 1, 2, [4, 8], [4, 8]),
    ];
    let (_, input, cx) = form(cx, true);
    for (text, row, to, clicked, dragged) in table {
        input.update(cx, |input, cx| input.set_text(text, cx));
        cx.run_until_parked();
        let top = boundary(&input, 0, cx);
        let in_row = |row: usize| top + point(px(3.), px(LINE * row as f32));
        cx.simulate_event(MouseDownEvent {
            position: in_row(row),
            button: MouseButton::Left,
            click_count: 3,
            ..Default::default()
        });
        assert_eq!(selection(&input, cx), clicked, "{text:?}, row {row}");
        cx.simulate_mouse_move(in_row(to), MouseButton::Left, Modifiers::none());
        assert_eq!(selection(&input, cx), dragged, "{text:?}, {row} to {to}");
        cx.simulate_mouse_up(in_row(to), MouseButton::Left, Modifiers::none());
    }
}

/// A drag goes on from the caret once the text has changed under it, as in Edge 159.
#[gpui::test]
fn a_drag_goes_on_after_the_text_got_shorter(cx: &mut TestAppContext) {
    type Change = fn(&Entity<TextInput>, &mut VisualTestContext);
    let changes: [(&str, Change, [usize; 2]); 6] = [
        (
            "backspace",
            |_, cx| cx.simulate_keystrokes("backspace"),
            [0, 4],
        ),
        ("cut", |_, cx| cx.simulate_keystrokes("ctrl-x"), [0, 4]),
        (
            "all gone",
            |_, cx| cx.simulate_keystrokes("ctrl-a backspace"),
            [0, 0],
        ),
        (
            "undo",
            |_, cx| cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z"),
            [0, 0],
        ),
        (
            "a shorter text",
            |input, cx| input.update(cx, |input, cx| input.set_text("ab", cx)),
            [0, 2],
        ),
        (
            "no text",
            |input, cx| input.update(cx, |input, cx| input.set_text("", cx)),
            [0, 0],
        ),
    ];
    let (_, input, cx) = form(cx, false);
    for (name, change, wanted) in changes {
        for click_count in 1..=3 {
            input.update(cx, |input, cx| input.set_text("", cx));
            cx.simulate_input("one two three");
            cx.run_until_parked();
            let (from, to) = (boundary(&input, 4, cx), boundary(&input, 7, cx));
            cx.simulate_event(MouseDownEvent {
                position: from,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
            change(&input, cx);
            let start = point(px(1.), from.y);
            cx.simulate_mouse_move(start, MouseButton::Left, Modifiers::none());
            // A triple click has selected the whole line, so that nothing is left.
            let wanted = if click_count == 3 && wanted == [0, 4] {
                [0, 0]
            } else {
                wanted
            };
            assert_eq!(selection(&input, cx), wanted, "{name}, click {click_count}");
            cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
        }
    }
}

/// No place that a field keeps outlives the text that it is a place in.
#[gpui::test]
fn random_edits_leave_no_place_outside_of_the_text(cx: &mut TestAppContext) {
    const WORDS: [&str; 10] = [
        "a",
        "quiet ",
        "\u{1f600}",
        "e\u{301}",
        "\u{5e9}\u{5dc}",
        "\n",
        "\t",
        "(",
        "",
        "12 ",
    ];
    const KEYS: [&str; 20] = [
        "backspace",
        "delete",
        "ctrl-backspace",
        "ctrl-z",
        "ctrl-z",
        "ctrl-y",
        "ctrl-a",
        "ctrl-x",
        "ctrl-v",
        "left",
        "shift-right",
        "up",
        "shift-down",
        "home",
        "shift-end",
        "ctrl-home",
        "ctrl-end",
        "pagedown",
        "ctrl-shift-left",
        "escape",
    ];
    let mut seed = 7_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for multi_line in [false, true] {
        let (_, input, cx) = form(cx, multi_line);
        input.update(cx, |input, cx| input.set_style(|it| it.h(px(60.)), cx));
        for step in 0..1500 {
            let at = point(px(next(220) as f32), px(next(80) as f32));
            let words: String = (0..next(5)).map(|_| WORDS[next(WORDS.len())]).collect();
            match next(12) {
                0 | 1 => cx.simulate_event(MouseDownEvent {
                    position: at,
                    button: MouseButton::Left,
                    click_count: 1 + next(3),
                    ..Default::default()
                }),
                2..=4 => cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none()),
                5 => cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none()),
                6 => input.update(cx, |input, cx| input.set_text(&words, cx)),
                7 => cx.simulate_input(&words),
                8 => {
                    let range = (next(3) == 0).then(|| next(9)..next(30));
                    let chosen = (next(2) == 0).then(|| next(4)..next(9));
                    cx.update(|window, cx| {
                        input.update(cx, |input, cx| {
                            input.replace_and_mark_text_in_range(range, &words, chosen, window, cx)
                        })
                    });
                }
                9 => input.update(cx, |input, cx| {
                    input.set_max_length((next(2) == 0).then(|| next(12)), cx)
                }),
                _ => cx.simulate_keystrokes(KEYS[next(KEYS.len())]),
            }
            let text = text(&input, cx);
            let length = text.encode_utf16().count();
            let [start, end] = selection(&input, cx);
            let marked =
                cx.update(|window, cx| input.update(cx, |it, cx| it.marked_text_range(window, cx)));
            let marked = marked.unwrap_or(0..0);
            assert!(
                start <= end && end <= length && marked.start <= marked.end && marked.end <= length,
                "step {step}: {start}..{end}, {marked:?} in {text:?}"
            );
        }
    }
}

/// The keys go the way that they point in a text from right to left, as in Edge 159. What they
/// delete does not change.
#[cfg(windows)]
#[gpui::test]
fn arrows_go_the_other_way_in_a_field_from_right_to_left(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    input.update(cx, |input, cx| input.set_rtl(true, cx));
    for text in [
        "one two three",
        "\u{5d0}\u{5d1}\u{5d2} \u{5d3}\u{5d4}\u{5d5} \u{5d6}\u{5d7}",
    ] {
        let is_hebrew = !text.is_ascii();
        let [low, high] = if is_hebrew { [6, 2] } else { [2, 6] };
        for (key, from, wanted) in [
            ("left", [5, 5], [6, 6]),
            ("right", [5, 5], [4, 4]),
            ("shift-left", [5, 5], [5, 6]),
            ("shift-right", [5, 5], [4, 5]),
            ("ctrl-left", [5, 5], [8, 8]),
            ("ctrl-right", [5, 5], [4, 4]),
            ("ctrl-shift-left", [5, 5], [5, 8]),
            ("left", [2, 6], [low, low]),
            ("right", [2, 6], [high, high]),
        ] {
            input.update(cx, |input, cx| input.set_text(text, cx));
            cx.update(|window, cx| {
                input.update(cx, |input, cx| {
                    input.set_selected_text_range(from[0]..from[1], window, cx);
                });
            });
            cx.run_until_parked();
            cx.simulate_keystrokes(key);
            assert_eq!(
                selection(&input, cx),
                wanted,
                "{key} from {from:?} in {text}"
            );
        }
    }
    for (key, wanted) in [
        ("ctrl-backspace", "one wo three"),
        ("ctrl-delete", "one tthree"),
    ] {
        input.update(cx, |input, cx| input.set_text("one two three", cx));
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.set_selected_text_range(5..5, window, cx);
            });
        });
        cx.simulate_keystrokes(key);
        assert_eq!(text(&input, cx), wanted, "{key}");
    }
}

#[gpui::test]
fn multi_line_moves_between_wrapped_and_hard_lines(cx: &mut TestAppContext) {
    let (stage, input, cx) = form(cx, true);
    cx.simulate_input("ab");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("cdef");
    cx.simulate_keystrokes("up");
    cx.simulate_input("X");
    assert_eq!(text(&input, cx), "abX\ncdef");
    // The column survives a shorter line.
    cx.simulate_keystrokes("down end up down");
    cx.simulate_input("Y");
    assert_eq!(text(&input, cx), "abX\ncdefY");
    cx.simulate_keystrokes("secondary-enter");
    stage.read_with(cx, |stage, _| {
        assert_eq!(stage.state.events.last(), Some(&TextInputEvent::Submitted));
    });

    input.update(cx, |input, cx| input.set_text(&"word ".repeat(20), cx));
    cx.run_until_parked();
    let end = boundary(&input, 100, cx);
    assert!(end.y > px(LINE * 2.), "the text wraps: {end:?}");
    cx.simulate_keystrokes("home shift-up");
    let first = selected(&input, cx);
    assert!(
        first.len() > 5 && first.len() < 50 && first.starts_with("word"),
        "{first:?}"
    );
}

#[gpui::test]
fn long_text_scrolls_to_the_caret(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    cx.simulate_input(&"x".repeat(100));
    let caret = boundary(&input, 100, cx);
    assert!(caret.x <= px(200.), "{caret:?}");
    cx.simulate_keystrokes("home");
    assert_eq!(boundary(&input, 0, cx).x, px(1.));
}

#[gpui::test]
fn a_fixed_height_scrolls_to_the_caret(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, true);
    input.update(cx, |input, cx| {
        input.set_style(|style| style.h(px(60.)), cx)
    });
    for _ in 0..9 {
        cx.simulate_keystrokes("enter");
    }
    assert_eq!(boundary(&input, 9, cx).y, px(50. + ABOVE));
}

#[gpui::test]
fn a_disabled_input_ignores_everything(cx: &mut TestAppContext) {
    let (stage, input, cx) = form(cx, false);
    input.update(cx, |input, cx| {
        input.set_text("fixed", cx);
        input.set_disabled(true, cx);
    });
    cx.run_until_parked();
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::none());
    cx.simulate_input("nope");
    cx.simulate_keystrokes("tab backspace");
    assert_eq!(text(&input, cx), "fixed");
    assert_eq!(selected(&input, cx), "");
    stage.read_with(cx, |stage, _| assert_eq!(stage.state.events, []));
}

fn press_at(x: f32, modifiers: Modifiers) -> MouseDownEvent {
    MouseDownEvent {
        position: point(px(x), px(5.)),
        modifiers,
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    }
}

/// The click ends the composition, which cuts the text before the place of the click.
#[gpui::test]
fn a_click_ends_a_composition_that_is_too_long(cx: &mut TestAppContext) {
    let (stage, input, cx) = form(cx, false);
    input.update(cx, |input, cx| {
        input.set_max_length(Some(4), cx);
        input.set_text("abcd", cx);
    });
    cx.run_until_parked();
    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "long", None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&input, cx), "abcdlong");
    stage.update(cx, |stage, _| stage.state.events.clear());

    cx.simulate_event(press_at(190., Modifiers::none()));
    assert_eq!(text(&input, cx), "abcd");
    let events = stage.read_with(cx, |stage, _| stage.state.events.clone());
    assert_eq!(events, [TextInputEvent::Changed]);
    cx.simulate_event(press_at(0., Modifiers::shift()));
    let selected = input.read_with(cx, |input, _| input.selected_text().to_owned());
    assert_eq!(selected, "abcd", "the caret was at the end");
}

/// A busy window gets the whole drag before it draws again.
#[gpui::test]
fn a_quick_drag_selects_text(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, false);
    input.update(cx, |input, cx| input.set_text("abcd", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        let moved = MouseMoveEvent {
            position: point(px(190.), px(5.)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::none(),
        };
        window.dispatch_event(
            PlatformInput::MouseDown(press_at(0., Modifiers::none())),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseMove(moved), cx);
    });
    let selected = input.read_with(cx, |input, _| input.selected_text().to_owned());
    assert_eq!(selected, "abcd");
}

/// Twelve lines in a field that shows three, with the caret at the start.
fn full(cx: &mut TestAppContext) -> (Entity<TextInput>, &mut VisualTestContext) {
    let (_, input, cx) = form(cx, true);
    input.update(cx, |input, cx| {
        input.set_style(|style| style.h(px(60.)).p(px(5.)), cx)
    });
    cx.simulate_input("0\n1\n2\n3\n4\n5\n6\n7\n8\n9\na\nb");
    cx.simulate_keystrokes("ctrl-home");
    cx.run_until_parked();
    (input, cx)
}

/// How far the text of the field is scrolled.
fn scrolled(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> f32 {
    settle(cx);
    f32::from(px(LINE / 2.) - boundary(input, 0, cx).y)
}

/// Lets a motion end.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_full_field_has_a_bar_and_its_text_wraps_beside_it(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, true);
    input.update(cx, |input, cx| {
        input.set_style(|style| style.h(px(60.)).p(px(5.)), cx)
    });
    let widest = |text: &str, cx: &mut VisualTestContext| {
        let ends = (0..text.len()).map(|at| boundary(&input, at, cx).x);
        ends.fold(px(0.), Pixels::max)
    };
    let short = "x".repeat(50);
    cx.simulate_input(&short);
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("scrollbar"), None);
    assert!(widest(&short, cx) > px(180.), "{:?}", widest(&short, cx));

    let long = "x".repeat(300);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(&long);
    cx.run_until_parked();
    let bar = cx.debug_bounds("scrollbar").expect("the text is too long");
    assert_eq!(bar.origin, point(px(185.), px(0.)));
    assert_eq!(bar.size, size(px(15.), px(60.)));
    let widest = widest(&long, cx);
    assert!(widest > px(160.) && widest <= px(176.), "{widest:?}");
}

/// The quickest of many frames, as other programs slow some of them down, and how many highlights each paints.
fn frame(cx: &mut VisualTestContext) -> (Duration, usize) {
    let draw = |_| {
        cx.update(|window, cx| {
            window.refresh();
            let start = Instant::now();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    let quickest = (0..25).map(draw).min().expect("25 frames");
    let quads = cx.update(|window, _| window.painted_quads());
    let color = InputColors::default().selection.into();
    let highlights = quads.iter().filter(|it| it.background == color).count();
    (quickest, highlights)
}

/// Every frame used to paint the whole text three times for each selected row. At 100 kB
/// that took 20 GB.
#[gpui::test]
fn a_frame_costs_the_same_with_all_of_a_long_text_selected(cx: &mut TestAppContext) {
    for (name, words) in [
        ("lines", "quiet boats\n"),
        ("wrapped rows", "quiet boats and lanterns "),
        ("right to left", "שלום עולם ספר ים בית "),
    ] {
        let mut cx = cx.clone();
        let (_, input, cx) = form(&mut cx, true);
        input.update(cx, |input, cx| {
            input.set_style(|style| style.h(px(60.)).p(px(5.)), cx);
            input.set_selected_text(Some(gpui::white()), cx);
            input.set_text(&words.repeat(6000 / words.len()), cx);
        });
        for scroll_to in ["ctrl-home", "ctrl-end"] {
            cx.simulate_keystrokes(scroll_to);
            cx.run_until_parked();
            let (plain, highlights) = frame(cx);
            assert_eq!(highlights, 0, "{name}");
            cx.simulate_keystrokes("ctrl-a");
            cx.run_until_parked();
            let (selected, highlights) = frame(cx);
            assert!((2..=5).contains(&highlights), "{name}: {highlights}");
            let limit = plain * 4;
            assert!(selected < limit, "{name}: {plain:?}, then {selected:?}");
        }
    }
}

/// Each row used to look for its letters in all of the line.
#[gpui::test]
fn a_letter_typed_into_a_wrapped_line_costs_as_much_as_the_line_is_long(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, true);
    input.update(cx, |input, cx| {
        input.set_style(|style| style.h(px(60.)).text_center(), cx);
    });
    let mut letter = |len: usize| {
        let words = "quiet boats and lanterns ";
        input.update(cx, |input, cx| {
            input.set_text(&words.repeat(len / words.len()), cx);
        });
        let typed = (0..8).map(|_| {
            let start = Instant::now();
            cx.simulate_input("x");
            cx.update(|window, cx| window.draw(cx).clear(cx));
            start.elapsed()
        });
        typed.min().expect("8 letters")
    };
    let (short, long) = (letter(5_000), letter(40_000));
    assert!(long < short * 16, "{short:?}, then {long:?}");
}

#[gpui::test]
fn the_line_under_a_text_stays_under_its_letters(cx: &mut TestAppContext) {
    let (_, input, cx) = form(cx, true);
    let text = "quiet boats and lanterns quiet boats and lanterns";
    // How wide the test platform draws one.
    const BLANK: f32 = 6.;
    input.update(cx, |input, cx| {
        input.set_style(|style| style.h(px(60.)).underline().text_center(), cx);
        input.set_selected_text(Some(gpui::white()), cx);
        input.set_text(text, cx);
    });
    for keys in ["ctrl-home", "shift-right shift-right shift-right", "ctrl-a"] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        let places: Vec<_> = (0..text.len()).map(|at| boundary(&input, at, cx)).collect();
        let lines = cx.update(|window, _| window.painted_underlines());
        for row in 0..2 {
            let is_in_row = |y: f32| (y / LINE) as usize == row;
            let letters = places.iter().filter(|at| is_in_row(at.y.as_f32()));
            let left = letters
                .map(|at| at.x.as_f32() - 1.)
                .fold(f32::MAX, f32::min);
            let lines = lines.iter().filter(|it| is_in_row(it.bounds.top().0 / 2.));
            let shown = lines.map(|it| {
                let mask = it.content_mask.bounds;
                let left = it.bounds.left().0.max(mask.left().0) / 2.;
                (left, it.bounds.right().0.min(mask.right().0) / 2.)
            });
            let (from, to) = shown.fold((f32::MAX, 0_f32), |(from, to), (a, b)| {
                (from.min(a), to.max(b))
            });
            assert!((from - left).abs() < 1., "{keys} {row}: {from}, not {left}");
            // The words are in the middle, and the line goes on under the blank after them, as in
            // Edge.
            let blank = if row == 0 { BLANK } else { 0. };
            assert!(
                (to - blank - (200. - left)).abs() < 1.,
                "{keys} {row}: from {left} to {to}"
            );
        }
    }
}

/// A click in such a text used to panic, and its first row showed its last words.
#[cfg(windows)]
#[test]
fn wrapped_text_from_right_to_left_keeps_its_order_and_takes_clicks() {
    let words = "שלום עולם ספר ים בית ".repeat(4);
    for (spacing, before) in [(0., ""), (1.5, ""), (0., "one two ")] {
        let mut cx = crate::kerning::directwrite();
        let (_, input, cx) = form(&mut cx, true);
        let text = format!("{before}{}", words.trim_end());
        input.update(cx, |input, cx| {
            input.set_style(|style| style.h(px(100.)).p(px(5.)).font_family("Arial"), cx);
            input.set_letter_spacing(px(spacing), cx);
            input.set_text(&text, cx);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.run_until_parked();
        let color = InputColors::default().selection.into();
        let quads = cx.update(|window, _| window.painted_quads());
        let rows = quads.iter().filter(|it| it.background == color);
        let rows: Vec<_> = rows.map(|it| it.bounds.size.width.0 / 2.).collect();
        assert!(rows.len() > 1, "{rows:?}");
        let (last, full) = rows.split_last().expect("rows");
        assert!(full.iter().all(|width| *width > 140.), "{rows:?}");
        assert!(*last > 10. && *last < 190., "{rows:?}");

        let mut starts = Vec::new();
        for row in 0..rows.len() {
            for x in [6., 60., 120., 180.] {
                let y = 5. + LINE * (row as f32 + 0.5);
                cx.simulate_click(point(px(x), px(y)), Modifiers::none());
                cx.run_until_parked();
                starts.push((row, selection(&input, cx)[0]));
            }
        }
        let sorted = starts.is_sorted_by(|a, b| a.0 == b.0 || a.1 < b.1);
        assert!(sorted, "a row below holds later text: {starts:?}");
    }
}

/// The short form of the Hijri year ends in a joiner, which keeps its letter in the joined form.
#[cfg(windows)]
#[test]
fn a_joiner_at_the_end_of_a_row_joins_its_letter_in_either_direction() {
    let widths = [false, true].map(|is_rtl| {
        let mut cx = crate::kerning::directwrite();
        let (_, input, cx) = form(&mut cx, false);
        input.update(cx, |input, cx| {
            input.set_style(|style| style.font_family("Arial").text_size(px(40.)), cx);
            input.set_rtl(is_rtl, cx);
            input.set_text("سنة 1400 ه\u{200d}", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.set_selected_text_range(9..11, window, cx);
            });
        });
        cx.run_until_parked();
        let color = InputColors::default().selection.into();
        let quads = cx.update(|window, _| window.painted_quads());
        let marked = quads.iter().find(|it| it.background == color);
        marked.expect("the letter is selected").bounds.size.width
    });
    assert_eq!(widths[0], widths[1]);
}

/// The ink of the sign is wider than four letters at 20 px.
#[cfg(windows)]
#[test]
fn a_wide_letter_shows_until_its_end_has_left_the_field() {
    let sign = "\u{1242b}";
    let mut cx = crate::kerning::directwrite();
    let (_, input, cx) = form(&mut cx, false);
    input.update(cx, |input, cx| {
        input.set_style(|style| style.font_family("Segoe UI").text_size(px(20.)), cx);
        input.set_text(&format!("{sign}{}", "a".repeat(40)), cx);
    });
    cx.simulate_keystrokes("home");
    let ink = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let scene = window.rendered_scene();
            let letters = scene.monochrome_sprites.iter().map(|it| it.bounds);
            let mut letters = letters.chain(scene.subpixel_sprites.iter().map(|it| it.bounds));
            let scale = window.scale_factor();
            let sign = letters.find(|it| it.size.width.0 > 60. * scale)?;
            Some([sign.left().0 / scale, sign.right().0 / scale])
        })
    };
    let start = boundary(&input, 0, cx).x.as_f32();
    let [left, right] = ink(cx).expect("the sign shows at first");
    assert!(right - left > 85., "{left} to {right}");
    let mut furthest = 0f32;
    for _ in 0..40 {
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        let gone = start - boundary(&input, 0, cx).x.as_f32();
        if right - gone > 1. {
            furthest = furthest.max(gone);
            assert!(
                ink(cx).is_some(),
                "{gone} px on, its end is {}",
                right - gone
            );
        }
    }
    assert!(furthest > 80., "{furthest}");
}

#[gpui::test]
fn the_bar_scrolls_the_text_and_leaves_the_caret(cx: &mut TestAppContext) {
    let (input, cx) = full(cx);
    assert_eq!(
        scrolled(&input, cx),
        5. + ABOVE,
        "the caret needs no more room"
    );
    cx.update(|window, cx| window.blur(cx));
    let press = |x: f32, y: f32, cx: &mut VisualTestContext| {
        cx.simulate_click(point(px(x), px(y)), Modifiers::none());
    };
    press(192., 55., cx);
    assert_eq!(scrolled(&input, cx), 45. + ABOVE);
    cx.update(|window, cx| {
        let has_focus = input.focus_handle(cx).is_focused(window);
        assert!(has_focus, "a press on the bar is a press in the field");
    });
    press(192., 5., cx);
    assert_eq!(scrolled(&input, cx), 5. + ABOVE);

    let at = |y: f32| point(px(192.), px(y));
    cx.simulate_mouse_down(at(25.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(90.), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(90.), MouseButton::Left, Modifiers::none());
    assert_eq!(scrolled(&input, cx), 12. * LINE + 10. - 60.);
    cx.simulate_input("x");
    assert!(text(&input, cx).starts_with("x0\n"));
    assert_eq!(
        scrolled(&input, cx),
        5. + ABOVE,
        "typing brings the caret back"
    );

    input.update(cx, |input, cx| input.set_disabled(true, cx));
    settle(cx);
    press(192., 55., cx);
    assert_eq!(
        scrolled(&input, cx),
        45. + ABOVE,
        "a disabled field scrolls too"
    );
}
