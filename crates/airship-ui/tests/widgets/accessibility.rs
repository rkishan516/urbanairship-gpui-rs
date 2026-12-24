use airship_ui::{
    Button, Modal, RichText, Select, SelectOption, SpanStyle, TextInput, TextSpan, Toggle,
};
use gpui::{AppContext, Entity, IntoElement, ParentElement, TestAppContext, div, text};

use crate::{press, stage};

/// What a screen reader gets to know about the widgets.
#[gpui::test]
fn the_accessibility_tree_names_every_control(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |window, cx| {
            let input = cx.new(|cx| {
                let mut input = TextInput::single_line(window, cx);
                input.set_label("Email", cx);
                input.set_text("a@example.com", cx);
                input
            });
            let select = cx.new(|cx| {
                let options = vec![SelectOption::new("in", "India")];
                let mut select = Select::new(options, window, cx);
                select.set_label("Country", cx);
                select
            });
            window.focus(&gpui::Focusable::focus_handle(&select, cx), cx);
            (input, select)
        },
        |(input, select): &mut (Entity<TextInput>, Entity<Select>), _, _| {
            let link = SpanStyle {
                link: Some("https://example.com".into()),
                ..SpanStyle::default()
            };
            let spans = [
                TextSpan::new("Read ", SpanStyle::default()),
                TextSpan::new("the terms", link),
            ];
            div()
                .child(input.clone())
                .child(select.clone())
                .child(Toggle::checkbox("agree", true).child(text!("Agree")))
                .child(Button::new("send").child(text!("Send")))
                .child(RichText::new("prose", spans).on_link(|_, _, _| {}))
                .into_any_element()
        },
    );
    cx.simulate_accessibility_activation();
    press(cx, "enter");
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility is on");
    for fact in [
        r#""label": "Email""#,
        r#""value": "a@example.com""#,
        r#""label": "Country""#,
        r#""expanded": true"#,
        r#""label": "India""#,
        r#""value": "Agree""#,
        r#""value": "Send""#,
        r#""value": "Read the terms""#,
        r#""label": "the terms""#,
    ] {
        assert!(tree.contains(fact), "{fact} is missing from {tree}");
    }
}

/// A test cannot send a request, only see which ones a control says it takes.
#[gpui::test]
fn controls_offer_only_what_they_can_do(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |window, cx| {
            let mut input = |disabled, cx: &mut gpui::Context<_>| {
                cx.new(|cx| {
                    let mut input = TextInput::single_line(window, cx);
                    input.set_disabled(disabled, cx);
                    input
                })
            };
            let inputs = [input(false, cx), input(true, cx)];
            let mut select = |disabled, cx: &mut gpui::Context<_>| {
                cx.new(|cx| {
                    let options = vec![SelectOption::new("in", "India")];
                    let mut select = Select::new(options, window, cx);
                    select.set_disabled(disabled, cx);
                    select
                })
            };
            (inputs, [select(false, cx), select(true, cx)])
        },
        |(inputs, selects): &mut ([Entity<TextInput>; 2], [Entity<Select>; 2]), _, _| {
            let link = SpanStyle {
                link: Some("https://example.com".into()),
                ..SpanStyle::default()
            };
            let prose = [TextSpan::new("the terms", link)];
            div()
                .children(inputs.clone())
                .children(selects.clone())
                .child(RichText::new("prose", prose).on_link(|_, _, _| {}))
                .child(Modal::new("modal").on_dismiss(|_, _, _| {}))
                .into_any_element()
        },
    );
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility is on");
    // One node of the tree spreads over lines like `"role": "Link",` and `"Click",`.
    let known = ["Click", "Focus", "Expand", "Collapse", "SetValue"];
    let mut offers: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in tree.lines() {
        let line = line.trim().trim_end_matches(',');
        if let Some(role) = line.strip_prefix(r#""role": "#) {
            offers.push((role.trim_matches('"'), Vec::new()));
        } else if let Some(action) = known.iter().find(|it| line.trim_matches('"') == **it) {
            offers
                .last_mut()
                .expect("a role comes first")
                .1
                .push(action);
        }
    }
    for (_, actions) in &mut offers {
        actions.sort_unstable();
    }
    let expected = [
        ("TextInput", vec!["Focus", "SetValue"]),
        ("TextInput", vec![]),
        ("ComboBox", vec!["Collapse", "Expand", "Focus", "SetValue"]),
        ("ComboBox", vec![]),
        ("Link", vec!["Click", "Focus"]),
        ("Label", vec![]),
        ("Dialog", vec!["Focus"]),
        ("Window", vec![]),
    ];
    assert_eq!(offers, expected);
    assert_eq!(
        tree.matches(r#""expanded""#).count(),
        1,
        "the select that is off says it can open: {tree}"
    );
}
