//! What a scene reports of pagers, pages, forms and inputs by their identifier, also an odd one or
//! none. The rules are those that the Web SDK 2.25.2 was seen to follow.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::report::Report;
use airship_layout::scene::{SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::form::{form, form_result, ran, text, traced};
use support::stage::{Stage, button, column, label, reported};

/// `view` with the identifier, or without one.
fn named(mut view: Value, identifier: Option<&Value>) -> Value {
    let entries = view.as_object_mut().unwrap();
    entries.remove("identifier");
    entries.extend(identifier.map(|it| ("identifier".to_owned(), it.clone())));
    view
}

/// A pager with a page for each identifier. Page 1 runs the automated action `act 1`.
fn tour(identifier: Option<&Value>, pages: &[Option<Value>]) -> Value {
    let page = |(index, identifier): (usize, &Option<Value>)| {
        let action = json!({ "identifier": format!("act {}", index + 1), "delay": 0 });
        let page = json!({ "view": label("page", json!({})), "automated_actions": [action] });
        named(page, identifier.as_ref())
    };
    let turn = |name: &str, command: &str| button(name, json!({ "button_click": [command] }));
    let views = vec![
        json!({ "type": "pager", "items": pages.iter().enumerate().map(page).collect::<Vec<_>>() }),
        turn("next", "pager_next"),
        turn("back", "pager_previous"),
    ];
    let controller = json!({ "type": "pager_controller", "view": column(views) });
    named(controller, identifier)
}

fn opened(view: Value) -> Stage {
    let mut stage = Stage::waiting(view);
    stage.send(SceneEvent::Displayed);
    stage
}

/// What was told of the pager, and for each tap the page that its context names.
fn told(stage: &mut Stage) -> Vec<String> {
    let name = |it: &Value| it.as_str().unwrap().to_owned();
    let effects = stage.take().into_iter();
    let line = |effect| {
        let SceneEffect::Report { report, context } = effect else {
            return None;
        };
        let body = reported(&report)[1].clone();
        let page = |it: &Value| format!("{:?} {}", name(&it["page_identifier"]), it["page_index"]);
        let pages = |key: &str| {
            let pages = body[key].as_array().unwrap().iter();
            pages.map(page).collect::<Vec<_>>().join(", ")
        };
        match report {
            Report::PageViewed(_) => Some(format!(
                "view {} after [{}]",
                page(&body),
                pages("page_history")
            )),
            Report::PagerCompleted(_) => Some(format!("done {}", page(&body))),
            Report::PagerSummary { .. } => Some(format!("seen {}", pages("viewed_pages"))),
            Report::PageActionRun(_) => Some(name(&body["action_identifier"])),
            Report::ButtonTapped(_) => {
                let page = context.pager.map(|it| format!("{:?}", it.page_identifier));
                Some(format!("tap on {}", page.unwrap_or("nothing".into())))
            }
            _ => None,
        }
    };
    effects.filter_map(line).collect()
}

fn walked(view: Value, taps: &[&str]) -> Vec<String> {
    let mut stage = opened(view);
    for tap in taps {
        stage.tap(tap);
    }
    stage.send(SceneEvent::Gone);
    told(&mut stage)
}

#[test]
fn a_page_without_an_identifier_is_not_told_of() {
    let (a, b, c) = (Some(json!("a")), Some(json!("b")), Some(json!("c")));
    let tour = |pages: &[Option<Value>]| tour(Some(&json!("p")), pages);
    let between = walked(
        tour(&[a.clone(), None, c.clone()]),
        &["next", "next", "back"],
    );
    assert_eq!(
        between,
        [
            r#"view "a" 0 after []"#,
            "act 1",
            r#"tap on "a""#,
            r#"tap on "a""#,
            r#"done "c" 2"#,
            "act 3",
            r#"view "c" 2 after ["a" 0]"#,
            r#"tap on "c""#,
            r#"seen "a" 0, "c" 2"#,
        ]
    );
    // The first page runs its actions all the same. Whoever comes back to the page that was
    // viewed last does not view it again.
    let first = walked(tour(&[None, b.clone(), c]), &["next", "back", "next"]);
    assert_eq!(
        first,
        [
            "act 1",
            "tap on nothing",
            r#"view "b" 1 after []"#,
            "act 2",
            r#"tap on "b""#,
            "act 1",
            r#"tap on "b""#,
            r#"seen "b" 1"#,
        ]
    );
    // The end is told with the next page that has an identifier.
    let last = walked(tour(&[a.clone(), b, None]), &["next", "next", "back"]);
    assert_eq!(
        last[5..],
        [
            r#"tap on "b""#,
            r#"tap on "b""#,
            r#"done "b" 1"#,
            r#"seen "a" 0, "b" 1"#,
        ]
    );
    let two = walked(tour(&[a, None]), &["next", "back"]);
    assert_eq!(
        two[2..],
        [
            r#"tap on "a""#,
            r#"tap on "a""#,
            r#"done "a" 0"#,
            "act 1",
            r#"seen "a" 0"#,
        ]
    );
    assert_eq!(walked(tour(&[None]), &[]), ["act 1"]);
}

#[test]
fn a_pager_with_branching_is_completed_at_a_page_with_an_identifier() {
    let taps = ["next", "back", "end", "next"];
    let branching = |first: Option<Value>| {
        let mut tour = tour(Some(&json!("p")), &[first, Some(json!("b"))]);
        let is_over = json!({ "scope": ["is_over"], "value": { "equals": true } });
        tour["branching"] = json!({ "pager_completions": [{ "when_state_matches": is_over }] });
        let views = tour["view"]["items"].as_array_mut().unwrap();
        let next = json!({ "next_page": { "selectors": [{ "page_id": "b" }] } });
        views[0]["view"]["items"][0]["branching"] = next;
        let set = json!({ "type": "set", "key": "is_over", "value": true });
        let handler = json!({ "type": "tap", "state_actions": [set] });
        let end = button("end", json!({ "event_handlers": [handler] }));
        views.push(json!({ "size": { "width": "100%", "height": 20 }, "view": end }));
        walked(json!({ "type": "state_controller", "view": tour }), &taps)
    };
    let completions = |lines: Vec<String>| {
        let is_told = |it: &String| it.starts_with("done") || it.starts_with("view");
        lines.into_iter().filter(is_told).collect::<Vec<_>>()
    };
    assert_eq!(
        completions(branching(Some(json!("")))),
        [
            r#"view "" 0 after []"#,
            r#"view "b" 1 after ["" 0]"#,
            r#"view "" 0 after ["" 0, "b" 1]"#,
            r#"done "" 0"#,
            r#"view "b" 1 after ["" 0, "b" 1, "" 0]"#,
        ]
    );
    assert_eq!(
        completions(branching(None)),
        [r#"view "b" 1 after []"#, r#"done "b" 1"#]
    );
}

#[test]
fn the_time_on_a_page_without_an_identifier_counts_to_the_one_before() {
    let pages = [Some(json!("a")), None, Some(json!("c"))];
    let mut stage = opened(tour(Some(&json!("p")), &pages));
    for _ in 0..2 {
        stage.wait(1.0);
        stage.tap("next");
    }
    stage.wait(1.0);
    stage.take();
    stage.send(SceneEvent::Gone);
    let summary = stage.take_reports().pop().unwrap();
    let times = summary[1]["viewed_pages"].as_array().unwrap().iter();
    let times: Vec<_> = times.map(|it| it["display_time"].clone()).collect();
    assert_eq!(times, ["2.000", "1.000"]);
}

#[test]
fn an_odd_identifier_of_a_page_is_told_like_any_other() {
    for (identifier, name) in [(json!(""), ""), (json!(null), "null"), (json!(5), "5")] {
        let pages = [Some(json!("a")), Some(identifier)];
        let lines = walked(tour(Some(&json!("p")), &pages), &["next", "back"]);
        let expected = [
            format!("done {name:?} 1"),
            "act 2".into(),
            format!("view {name:?} 1 after [\"a\" 0]"),
            format!("tap on {name:?}"),
        ];
        assert_eq!(lines[3..7], expected);
    }
}

#[test]
fn a_pager_is_told_of_unless_it_has_no_identifier() {
    let pages = [Some(json!("a")), Some(json!("b"))];
    for (identifier, expected, page) in [
        (Some(json!("p")), Some("p"), r#""a""#),
        (Some(json!("")), Some(""), "nothing"),
        (Some(json!(null)), Some("null"), "nothing"),
        (Some(json!(5)), Some("5"), r#""a""#),
        (None, None, "nothing"),
    ] {
        let mut stage = opened(tour(identifier.as_ref(), &pages));
        stage.tap("next");
        stage.send(SceneEvent::Gone);
        let effects = stage.take();
        stage.effects = effects.clone();
        let lines = told(&mut stage);
        assert!(lines.contains(&format!("tap on {page}")), "{lines:?}");
        assert_eq!(lines.contains(&"act 2".into()), expected.is_some());
        let names = effects.iter().filter_map(|it| match it {
            SceneEffect::Report { report, .. } => {
                reported(report)[1].get("pager_identifier").cloned()
            }
            _ => None,
        });
        let names: Vec<_> = names.collect();
        assert_eq!(names, vec![json!(expected); names.len()]);
        // Two views, the completion and the summary.
        assert_eq!(names.len(), if expected.is_some() { 4 } else { 0 });
    }
}

#[test]
fn a_form_is_told_of_by_any_identifier() {
    for (identifier, shown, result, is_in_context) in [
        (Some(json!("f")), Some("f"), "f", true),
        (Some(json!("")), Some(""), "", false),
        (Some(json!(null)), Some("null"), "null", false),
        (Some(json!(5)), Some("5"), "5", true),
        (None, None, "undefined", false),
    ] {
        let send = button("send", json!({ "button_click": ["form_submit"] }));
        let view = form("on_demand", vec![text("name", "text", false), send]);
        let mut stage = opened(named(view, identifier.as_ref()));
        let contexts = |stage: &Stage| {
            let reports = stage.effects.iter().filter_map(|it| match it {
                SceneEffect::Report { context, .. } => Some(context.form.is_some()),
                _ => None,
            });
            reports.collect::<Vec<_>>()
        };
        assert!(contexts(&stage).contains(&is_in_context));
        let reports = stage.take_reports();
        let display = reports.iter().find(|it| it[0] == "in_app_form_display");
        let told = display.unwrap()[1].get("form_identifier").cloned();
        assert_eq!(told, shown.map(Value::from), "{identifier:?}");
        stage.type_text("name", "ann");
        stage.tap_and_validate("send");
        assert!(contexts(&stage).iter().all(|it| *it == is_in_context));
        let forms = &form_result(&mut stage)["forms"];
        assert_eq!(forms[result]["children"]["name"]["value"], "ann", "{forms}");
    }
}

#[test]
fn an_input_answers_under_any_identifier() {
    for (identifier, key, is_valid_told) in [
        (Some(json!("a")), "a", true),
        (Some(json!("")), "", true),
        (Some(json!(null)), "null", true),
        (Some(json!(true)), "true", true),
        (None, "undefined", false),
    ] {
        let send = button("send", json!({ "button_click": ["form_submit"] }));
        let input = named(traced(text("A", "text", false)), identifier.as_ref());
        let spot = named(column(vec![input]), Some(&json!("spot")));
        let mut stage = opened(form("on_demand", vec![spot, send]));
        let spot = stage.scene.view(stage.id("spot")).unwrap();
        let input = spot.children()[0].id;
        let text = "ann".into();
        stage.send(SceneEvent::TextChanged { input, text });
        stage.tap_and_validate("send");
        let effects = stage.take();
        stage.effects = effects.clone();
        assert_eq!(
            ran(&mut stage).contains(&"A valid".into()),
            is_valid_told,
            "{key}"
        );
        stage.effects = effects;
        let children = &form_result(&mut stage)["forms"]["survey"]["children"];
        assert_eq!(children[key]["value"], "ann", "{children}");
    }
}
