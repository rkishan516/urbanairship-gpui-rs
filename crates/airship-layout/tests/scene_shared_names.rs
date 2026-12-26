//! What inputs and forms share that have the same identifier, or none. The
//! rules are those that the Web SDK 2.25.2 was seen to follow.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::NodeId;
use airship_layout::scene::{FormStatus, InputToValidate, InputVerdict, SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::form::{
    answers, check, checkbox, form, form_result, form_status, radio, ran, save, sms, text, toggle,
    with,
};
use support::stage::{Stage, button, column, key_equals, label, setter, with_state};

/// Gives a view a place where the test finds it, whatever its own name is.
fn spot(name: &str, view: Value) -> Value {
    with(column(vec![view]), json!({ "identifier": name }))
}

fn at(stage: &Stage, spot: &str) -> NodeId {
    let view = stage.scene.view(stage.id(spot)).unwrap();
    view.children()[0].id
}

fn type_at(stage: &mut Stage, spot: &str, text: &str) {
    let input = at(stage, spot);
    let text = text.into();
    stage.send(SceneEvent::TextChanged { input, text });
}

fn tap_at(stage: &mut Stage, spot: &str) {
    let node = at(stage, spot);
    stage.send(SceneEvent::Tapped(node));
}

/// Leaves a trace of the validation signals under `name`.
fn traced(name: &str, view: Value) -> Value {
    let trace = |signal: &str| {
        json!({ "outcomes": [{
        "type": "airship_action", "actions": { "ran": format!("{name} {signal}") },
    }] })
    };
    let signals = json!({
        "on_edit": trace("edit"), "on_valid": trace("valid"), "on_error": trace("error"),
    });
    with(view, signals)
}

fn unnamed(mut view: Value) -> Value {
    view.as_object_mut().unwrap().remove("identifier");
    view
}

fn own_form(identifier: &str, views: Vec<Value>) -> Value {
    with(
        form("on_demand", views),
        json!({ "identifier": identifier }),
    )
}

fn child_form(identifier: &str, views: Vec<Value>) -> Value {
    json!({ "type": "form_controller", "identifier": identifier, "view": column(views) })
}

fn checkboxes(more: Value, values: &[&str]) -> Value {
    let boxes = values.iter().map(|it| checkbox(it)).collect();
    let group = json!({
        "type": "checkbox_controller", "identifier": "one", "view": column(boxes),
    });
    with(group, more)
}

fn radios(more: Value, values: &[&str]) -> Value {
    let buttons = values.iter().map(|it| spot(it, radio(it))).collect();
    let group = json!({
        "type": "radio_input_controller", "identifier": "one", "view": column(buttons),
    });
    with(group, more)
}

fn attributes(stage: &mut Stage) -> Vec<Value> {
    let effects = stage.take().into_iter();
    effects
        .filter_map(|it| match it {
            SceneEffect::SetAttributes(all) => Some(all),
            _ => None,
        })
        .flatten()
        .map(|it| json!([it.name.channel, it.value]))
        .collect()
}

#[test]
fn texts_of_one_name_are_one_answer() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            spot("A", traced("A", text("one", "text", false))),
            spot("B", traced("B", text("one", "text", false))),
            save(),
        ],
    ));
    type_at(&mut stage, "A", "aa");
    assert_eq!(stage.scene.text(at(&stage, "B")), "aa");
    assert_eq!(ran(&mut stage), ["A edit"]);
    type_at(&mut stage, "B", "aabb");
    assert_eq!(stage.scene.text(at(&stage, "A")), "aabb");
    assert_eq!(ran(&mut stage), ["B edit"]);

    stage.tap("save");
    stage.wait(2.0);
    let effects = stage.effects.clone();
    assert_eq!(ran(&mut stage), ["A valid", "B valid"]);
    stage.effects = effects;
    let one = json!({ "one": { "type": "text_input", "value": "aabb" } });
    assert_eq!(form_result(&mut stage)["forms"]["survey"]["children"], one);
}

#[test]
fn choices_of_one_name_are_one_answer() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            checkboxes(json!({}), &["v1", "v2"]),
            checkboxes(json!({}), &["v3", "v4"]),
            save(),
        ],
    ));
    stage.tap("v3");
    stage.tap("v1");
    let one = &answers(&stage, "save")["one"];
    assert_eq!(one["value"], json!(["v3", "v1"]));
    stage.tap_and_validate("save");
    let children = &form_result(&mut stage)["forms"]["survey"]["children"];
    assert_eq!(children["one"]["value"], json!(["v3", "v1"]));

    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            radios(json!({}), &["v1", "v2"]),
            radios(json!({}), &["v3", "v4"]),
        ],
    ));
    tap_at(&mut stage, "v1");
    tap_at(&mut stage, "v4");
    let is_on = |spot| stage.scene.is_selected(at(&stage, spot));
    assert_eq!(
        ["v1", "v2", "v3", "v4"].map(is_on),
        [false, false, false, true]
    );

    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            spot("A", toggle("one", false)),
            spot("B", toggle("one", false)),
        ],
    ));
    tap_at(&mut stage, "A");
    assert!(stage.scene.is_selected(at(&stage, "B")));
    tap_at(&mut stage, "B");
    assert!(!stage.scene.is_selected(at(&stage, "A")));
}

/// The first input decides until one is used, from then on the one used last.
#[test]
fn the_rule_of_the_input_that_was_used_holds() {
    let verdict = |first: bool, second: bool, used: &str| {
        let mut stage = Stage::new(form(
            "on_demand",
            vec![
                checkboxes(json!({ "required": first }), &["v1"]),
                checkboxes(json!({ "required": second }), &["v2"]),
                check(),
            ],
        ));
        if !used.is_empty() {
            stage.tap(used);
            stage.tap(used);
        }
        stage.tap_and_validate("check");
        form_status(&stage, "check")
    };
    let (valid, invalid) = (FormStatus::Valid, FormStatus::Invalid);
    assert_eq!(verdict(false, true, ""), valid);
    assert_eq!(verdict(true, false, ""), invalid);
    assert_eq!(verdict(false, true, "v1"), valid);
    assert_eq!(verdict(false, true, "v2"), invalid);
    assert_eq!(verdict(true, false, "v1"), invalid);
    assert_eq!(verdict(true, false, "v2"), valid);
}

#[test]
fn an_unanswered_choice_runs_the_error_of_each_group_that_requires_one() {
    let run = |first: bool, second: bool| {
        let mut stage = Stage::new(form(
            "on_demand",
            vec![
                traced("A", radios(json!({ "required": first }), &["v1"])),
                traced("B", radios(json!({ "required": second }), &["v2"])),
                save(),
            ],
        ));
        stage.tap_and_validate("save");
        (form_status(&stage, "save"), ran(&mut stage))
    };
    let only = |it: &str| vec![format!("{it} error")];
    assert_eq!(run(true, false), (FormStatus::Invalid, only("A")));
    assert_eq!(run(false, true), (FormStatus::Submitted, only("B")));
}

#[test]
fn the_attribute_is_that_of_the_input_that_was_used() {
    let set_by = |used: &str| {
        let attribute =
            |name: &str| json!({ "attribute_name": { "channel": name }, "attribute_value": name });
        let mut stage = Stage::new(form(
            "on_demand",
            vec![
                spot("A", with(toggle("one", false), attribute("first"))),
                spot("B", with(toggle("one", false), attribute("second"))),
                save(),
            ],
        ));
        tap_at(&mut stage, used);
        stage.tap_and_validate("save");
        attributes(&mut stage)
    };
    assert_eq!(set_by("A"), [json!(["first", "first"])]);
    assert_eq!(set_by("B"), [json!(["second", "second"])]);
}

#[test]
fn only_the_inputs_that_are_there_run_the_signals_of_a_validation() {
    let shown = key_equals("shown", true.into());
    let hidden = json!({ "visibility": {
        "default": false, "invert_when_state_matches": shown,
    } });
    let second = with(traced("B", text("one", "text", false)), hidden);
    let mut stage = Stage::new(with_state(column(vec![
        form(
            "on_demand",
            vec![
                spot("A", traced("A", text("one", "text", false))),
                spot("B", second),
                check(),
                save(),
            ],
        ),
        setter("show", "shown", true.into()),
        setter("hide", "shown", false.into()),
    ])));
    type_at(&mut stage, "A", "aa");
    stage.tap_and_validate("check");
    assert_eq!(ran(&mut stage), ["A edit", "A valid"]);
    stage.tap("show");
    assert_eq!(stage.scene.text(at(&stage, "B")), "aa");
    assert_eq!(ran(&mut stage), ["B valid"]);
    type_at(&mut stage, "B", "bb");
    stage.tap("hide");
    stage.tap_and_validate("save");
    let children = &form_result(&mut stage)["forms"]["survey"]["children"];
    assert_eq!(children["one"]["value"], "bb");
}

#[test]
fn inputs_without_a_name_share_the_name_undefined() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            spot("A", unnamed(traced("A", text("", "text", false)))),
            spot("B", unnamed(traced("B", text("", "text", false)))),
            unnamed(traced("C", radios(json!({}), &["v1"]))),
            check(),
            save(),
        ],
    ));
    type_at(&mut stage, "A", "aa");
    assert_eq!(stage.scene.text(at(&stage, "B")), "aa");
    assert_eq!(answers(&stage, "save")["undefined"]["value"], "aa");
    stage.tap_and_validate("check");
    // A text input needs a name for the signals of a validation.
    assert_eq!(ran(&mut stage), ["A edit"]);
    stage.tap("save");
    let children = &form_result(&mut stage)["forms"]["survey"]["children"];
    let undefined = json!({ "undefined": { "type": "text_input", "value": "aa" } });
    assert_eq!(*children, undefined);

    let mut stage = Stage::new(form(
        "on_demand",
        vec![unnamed(traced("C", radios(json!({}), &["v1"]))), check()],
    ));
    tap_at(&mut stage, "v1");
    stage.tap_and_validate("check");
    assert_eq!(ran(&mut stage), ["C edit", "C valid"]);
}

#[test]
fn an_address_is_checked_once_for_all_inputs_of_its_name() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            spot("A", text("mail", "email", true)),
            spot("B", text("mail", "email", true)),
            spot("C", sms(false)),
            save(),
        ],
    ));
    type_at(&mut stage, "B", "someone@example.com");
    stage.wait(1.0);
    let checks = |it: &&SceneEffect| matches!(it, SceneEffect::ValidateInput { .. });
    assert_eq!(stage.effects.iter().filter(checks).count(), 1);
    stage.answer_check(InputVerdict::Valid("someone@example.com".into()));
    let status = |spot| stage.scene.field_status(at(&stage, spot));
    assert_eq!(status("A"), status("B"));
}

/// Not even an input outside of all forms shares with another one.
#[test]
fn different_forms_share_no_answers() {
    let mut stage = Stage::new(column(vec![
        own_form(
            "first",
            vec![
                spot("A", text("one", "text", false)),
                child_form("kid", vec![spot("B", text("one", "text", false))]),
            ],
        ),
        own_form("second", vec![spot("C", text("one", "text", false))]),
        spot("D", text("one", "text", false)),
        spot("E", text("one", "text", false)),
    ]));
    type_at(&mut stage, "A", "aa");
    type_at(&mut stage, "D", "dd");
    let texts = ["A", "B", "C", "D", "E"].map(|it| stage.scene.text(at(&stage, it)).to_owned());
    assert_eq!(texts, ["aa", "", "", "dd", ""]);
}

fn named_send(name: &str) -> Value {
    button(name, json!({ "button_click": ["form_submit"] }))
}

#[test]
fn forms_of_one_name_are_one_form() {
    let mut stage = Stage::waiting(column(vec![
        with(
            own_form(
                "one",
                vec![
                    traced("A", text("first", "text", true)),
                    named_send("sendA"),
                ],
            ),
            json!({ "response_type": "ra" }),
        ),
        with(
            own_form(
                "one",
                vec![
                    traced("B", text("second", "text", true)),
                    named_send("sendB"),
                ],
            ),
            json!({ "response_type": "rb" }),
        ),
    ]));
    stage.send(SceneEvent::Displayed);
    let displays: Vec<_> = stage.take_reports();
    let displays = displays.iter().filter(|it| it[0] == "in_app_form_display");
    let displays: Vec<_> = displays
        .map(|it| it[1]["form_response_type"].clone())
        .collect();
    assert_eq!(displays, ["ra", "rb"]);

    // Each asks for the answers of both.
    stage.type_text("first", "aa");
    stage.tap_and_validate("sendB");
    assert_eq!(form_status(&stage, "sendA"), FormStatus::Invalid);
    assert_eq!(ran(&mut stage), ["A edit", "A valid", "B error"]);
    stage.type_text("second", "bb");
    stage.tap_and_validate("sendB");
    assert_eq!(form_status(&stage, "sendA"), FormStatus::Submitted);
    assert!(!stage.is_enabled("first"));
    let result = form_result(&mut stage);
    let children = json!({
        "first": { "type": "text_input", "value": "aa" },
        "second": { "type": "text_input", "value": "bb" },
    });
    assert_eq!(result["forms"]["one"]["children"], children);
    stage.tap_and_validate("sendA");
    assert!(stage.take_reports().is_empty());
}

#[test]
fn an_input_is_validated_in_the_way_of_the_form_view_around_it() {
    let mut stage = Stage::new(column(vec![
        with(
            form("immediate", vec![text("first", "text", false)]),
            json!({ "identifier": "one" }),
        ),
        own_form("one", vec![text("second", "text", false)]),
    ]));
    stage.type_text("first", "aa");
    assert_eq!(form_status(&stage, "second"), FormStatus::Validating);
    stage.type_text("second", "bb");
    assert_eq!(form_status(&stage, "first"), FormStatus::PendingValidation);
}

/// The views that `form_validation` switches off before and after the checks. The
/// button of an immediate controller goes by the answers, that of an `on_demand`
/// one by the verdict, whichever of the two was used last.
#[test]
fn form_validation_goes_by_the_way_of_the_form_view_around_it() {
    let go = |name: &str| button(name, json!({ "enabled": ["form_validation"] }));
    let part = |mode: &str, name: &str| {
        let check = button(
            &format!("check {name}"),
            json!({ "button_click": ["form_validate"] }),
        );
        form(
            mode,
            vec![text(name, "text", true), go(&format!("go {name}")), check],
        )
    };
    for (modes, at_open, invalid) in [
        (["on_demand", "immediate"], [true, false], [false, false]),
        (["immediate", "on_demand"], [false, true], [false, false]),
        (["on_demand", "on_demand"], [true, true], [false, false]),
        (["immediate", "immediate"], [false, false], [false, false]),
    ] {
        for used in ["check a", "check b"] {
            let views = vec![part(modes[0], "a"), part(modes[1], "b")];
            let mut stage = Stage::new(column(views));
            let enabled = |stage: &Stage| ["go a", "go b"].map(|it| stage.is_enabled(it));
            assert_eq!(enabled(&stage), at_open, "{modes:?} at open");
            stage.tap(used);
            stage.wait(1.);
            assert_eq!(enabled(&stage), invalid, "{modes:?} after {used}");
            stage.type_text("a", "Ada");
            stage.type_text("b", "Ben");
            stage.wait(1.);
            assert_eq!(enabled(&stage), [true, true], "{modes:?} answered");
        }
    }
}

#[test]
fn child_forms_of_one_name_see_the_same_answers() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![
            child_form("kid", vec![text("first", "text", false), save()]),
            child_form("kid", vec![text("second", "text", false), check()]),
            named_send("send"),
        ],
    ));
    stage.type_text("first", "aa");
    let seen: Vec<_> = answers(&stage, "check").keys().cloned().collect();
    assert_eq!(seen, ["first", "second"]);
    stage.tap_and_validate("save");
    stage.tap_and_validate("send");
    let children = &form_result(&mut stage)["forms"]["survey"]["children"];
    assert_eq!(children.as_object().unwrap().len(), 1);
    assert_eq!(children["kid"]["children"]["first"]["value"], "aa");
}

#[test]
fn a_child_form_with_the_name_of_its_parent_is_its_parent() {
    let mut stage = Stage::waiting(own_form(
        "one",
        vec![
            text("first", "text", false),
            child_form("one", vec![text("second", "text", false), check()]),
            named_send("send"),
        ],
    ));
    stage.send(SceneEvent::Displayed);
    let types = stage.take_report_types();
    let displays = types.iter().filter(|it| *it == "in_app_form_display");
    assert_eq!(displays.count(), 1);
    stage.type_text("second", "bb");
    let seen: Vec<_> = answers(&stage, "send").keys().cloned().collect();
    assert_eq!(seen, ["first", "second"]);
    stage.tap_and_validate("send");
    let children = &form_result(&mut stage)["forms"]["one"]["children"];
    assert_eq!(children["second"]["value"], "bb");
}

/// Forms can name each other in a circle, which must not go on forever.
#[test]
fn forms_that_hold_each_other_come_to_rest() {
    let inner = child_form("a", vec![text("deep", "text", false)]);
    let mut stage = Stage::new(own_form(
        "a",
        vec![child_form("b", vec![inner, save()]), named_send("send")],
    ));
    stage.type_text("deep", "x");
    stage.tap_and_validate("save");
    stage.tap_and_validate("send");
    let children = &form_result(&mut stage)["forms"]["a"]["children"];
    assert_eq!(children["deep"]["value"], "x");
}

#[test]
fn forms_without_a_name_are_one_form_that_reports_do_not_name() {
    let status = json!({
        "scope": ["$forms", "current", "status", "type"], "value": { "equals": "submitted" },
    });
    let says = json!({ "visibility": {
        "default": false, "invert_when_state_matches": status,
    } });
    let mut stage = Stage::waiting(column(vec![
        unnamed(form(
            "on_demand",
            vec![text("first", "text", false), label("sent", says)],
        )),
        unnamed(form(
            "on_demand",
            vec![text("second", "text", false), named_send("send")],
        )),
    ]));
    stage.send(SceneEvent::Displayed);
    let mut reports = stage.take_reports();
    reports.retain(|it| it[0] == "in_app_form_display");
    assert_eq!(reports.len(), 2);
    assert!(
        reports
            .iter()
            .all(|it| it[1].get("form_identifier").is_none())
    );

    stage.type_text("first", "aa");
    stage.type_text("second", "bb");
    stage.tap_and_validate("send");
    let is_unnamed = stage.effects.iter().all(|it| match it {
        SceneEffect::Report { context, .. } => context.form.is_none(),
        _ => true,
    });
    assert!(is_unnamed);
    let result = form_result(&mut stage);
    let children = json!({
        "first": { "type": "text_input", "value": "aa" },
        "second": { "type": "text_input", "value": "bb" },
    });
    assert_eq!(result["forms"]["undefined"]["children"], children);
    // It is over all the same, only no predicate learns of it.
    assert!(!stage.is_enabled("first"));
    assert!(!stage.is_visible("sent"));
    assert!(answers(&stage, "send").is_empty());
}

/// The answers that `$forms.current` holds for the view `name`.
fn heard(stage: &Stage, name: &str) -> String {
    let answers = answers(stage, name);
    answers.keys().cloned().collect::<Vec<_>>().join(" ")
}

/// A form with a text of the name `field`, and a label `in <field>`.
fn told_form(identifier: Option<&str>, field: &str, mut more: Vec<Value>) -> Value {
    let hears = label(&format!("in {field}"), json!({}));
    more.extend([text(field, "text", false), hears]);
    let view = own_form(identifier.unwrap_or_default(), more);
    if identifier.is_none() {
        unnamed(view)
    } else {
        view
    }
}

/// Views outside all forms, and those in one without a name, hear of the form
/// that was built first, an inner one before the one around it. The last of the
/// controllers with one identifier counts.
#[test]
fn a_view_without_a_named_form_hears_of_the_form_that_was_built_first() {
    let own = |identifier, field| told_form(identifier, field, vec![]);
    let (g, f) = (Some("g"), Some("f"));
    let child = with(own(f, "b"), json!({ "submit": null }));
    for (forms, outside, in_a, in_b) in [
        (vec![own(g, "a"), own(f, "b")], "a", "a", "b"),
        (vec![own(g, "a"), own(None, "b")], "a", "a", "a"),
        (vec![own(None, "a"), own(f, "b")], "", "", "b"),
        (vec![own(None, "a")], "", "", ""),
        (vec![own(g, "a"), own(f, "b"), own(g, "c")], "b", "a c", "b"),
        (
            vec![own(g, "a"), own(None, "b"), own(g, "c")],
            "",
            "a c",
            "",
        ),
        (
            vec![own(None, "a"), own(f, "b"), own(None, "c")],
            "b",
            "b",
            "b",
        ),
        (vec![told_form(g, "a", vec![child])], "b", "a", "b"),
    ] {
        let mut views = vec![label("outside", json!({}))];
        views.extend(forms);
        let names = json!(views);
        let stage = Stage::new(column(views));
        assert_eq!(heard(&stage, "outside"), outside, "{names}");
        assert_eq!(heard(&stage, "in a"), in_a, "{names}");
        if names.to_string().contains("in b") {
            assert_eq!(heard(&stage, "in b"), in_b, "{names}");
        }
    }
}

/// A form keeps its place while it is off, and is the last when it comes back.
#[test]
fn a_form_that_comes_back_is_no_longer_the_first() {
    let is_off =
        json!({ "default": true, "invert_when_state_matches": key_equals("off", json!(true)) });
    let first = with(
        told_form(Some("g"), "a", vec![]),
        json!({ "visibility": is_off }),
    );
    let mut stage = Stage::new(with_state(column(vec![
        label("outside", json!({})),
        first,
        told_form(Some("f"), "b", vec![]),
        setter("off", "off", json!(true)),
        setter("on", "off", json!(false)),
    ])));
    assert_eq!(heard(&stage, "outside"), "a");
    stage.tap("off");
    assert_eq!(heard(&stage, "outside"), "a");
    stage.tap("on");
    assert_eq!(heard(&stage, "outside"), "b");
}

/// Whether a form reports, or leaves its answers to the form around it, goes by
/// the controller around the button.
#[test]
fn a_form_is_handed_in_the_way_of_the_controller_around_the_button() {
    let child = || {
        let child = child_form(
            "one",
            vec![text("second", "text", false), named_send("send child")],
        );
        with(child, json!({ "response_type": "inner" }))
    };
    let first = || {
        own_form(
            "one",
            vec![text("first", "text", false), named_send("send one")],
        )
    };
    let around = |views| {
        let own = vec![text("own", "text", false), named_send("send around")];
        own_form("around", [views, own].concat())
    };
    let results = |stage: &mut Stage| -> Vec<Value> {
        let mut reports = stage.take_reports();
        reports.retain(|it| it[0] == "in_app_form_result");
        reports.iter().map(|it| it[1]["forms"].clone()).collect()
    };

    // The child is the form that it is in, which so never reports.
    let views = vec![text("first", "text", false), child(), named_send("send")];
    let mut stage = Stage::new(own_form("one", views));
    stage.tap_and_validate("send child");
    assert_eq!(form_status(&stage, "send"), FormStatus::Submitted);
    let is_submitted = |it: &SceneEffect| match it {
        SceneEffect::Report { context, .. } => context.form.as_ref().map(|it| it.is_submitted),
        _ => None,
    };
    assert!(stage.effects.iter().filter_map(is_submitted).all(|it| !it));
    stage.tap_and_validate("send");
    assert!(results(&mut stage).is_empty());

    let mut stage = Stage::new(column(vec![first(), around(vec![child()])]));
    stage.type_text("first", "aa");
    stage.type_text("second", "bb");
    stage.tap_and_validate("send child");
    assert!(results(&mut stage).is_empty());
    stage.tap_and_validate("send around");
    let one = results(&mut stage)[0]["around"]["children"]["one"].take();
    assert_eq!(one["response_type"], "inner");
    let children = &one["children"];
    assert_eq!(children["first"]["value"], "aa");
    assert_eq!(children["second"]["value"], "bb");
    stage.tap_and_validate("send one");
    assert!(results(&mut stage).is_empty());

    let mut stage = Stage::new(column(vec![around(vec![child()]), first()]));
    stage.type_text("first", "aa");
    stage.type_text("second", "bb");
    stage.tap_and_validate("send one");
    let children = &results(&mut stage)[0]["one"]["children"];
    assert_eq!(children["first"]["value"], "aa");
    assert_eq!(children["second"]["value"], "bb");
    stage.tap_and_validate("send around");
    let children = &results(&mut stage)[0]["around"]["children"];
    assert_eq!(
        *children,
        json!({ "own": { "type": "text_input", "value": "" } })
    );
}

/// The registrations are those of the Web SDK 2.25.2 for the same steps.
#[test]
fn inputs_of_one_phone_number_each_show_their_own_country() {
    enum Step {
        Pick(&'static str, usize),
        Type(&'static str, &'static str),
    }
    use Step::{Pick, Type};

    let phone = |name: &str, countries: &[&str]| {
        let locales = countries.iter().map(|country| {
            let registration = json!({ "type": "opt_in", "sender_id": format!("s{country}") });
            json!({ "country_code": country, "prefix": "+1", "registration": registration })
        });
        let locales: Vec<_> = locales.collect();
        spot(name, with(sms(false), json!({ "locales": locales })))
    };
    for (case, steps, sender, shown) in [
        ("no pick, in a", vec![Type("a", "2025550123")], "US", [0, 0]),
        ("no pick, in b", vec![Type("b", "2025550123")], "DE", [0, 0]),
        (
            "no pick, in b, then a",
            vec![Type("b", "20255"), Type("a", "2025550123")],
            "DE",
            [0, 0],
        ),
        (
            "b is picked last",
            vec![Pick("a", 1), Pick("b", 1), Type("a", "2025550123")],
            "GB",
            [1, 1],
        ),
        (
            "a is picked last",
            vec![Pick("b", 1), Pick("a", 2), Type("b", "2025550123")],
            "CA",
            [2, 1],
        ),
        (
            "a is picked, b is typed in",
            vec![Pick("a", 1), Type("b", "2025550123")],
            "FR",
            [1, 0],
        ),
        (
            "a is picked after the number",
            vec![Type("b", "2025550123"), Pick("a", 1)],
            "FR",
            [1, 0],
        ),
        (
            "a country that b lacks",
            vec![Type("b", "2025550123"), Pick("b", 2)],
            "DE",
            [0, 0],
        ),
    ] {
        let phones = [phone("a", &["US", "FR", "CA"]), phone("b", &["DE", "GB"])];
        let views = [&phones[..], &[button("send", json!({}))]].concat();
        let mut stage = Stage::new(form("immediate", views));
        for step in steps {
            match step {
                Pick(spot, index) => {
                    let input = at(&stage, spot);
                    stage.send(SceneEvent::SmsLocaleSelected { input, index });
                }
                Type(spot, text) => type_at(&mut stage, spot, text),
            }
        }
        let countries = ["a", "b"].map(|it| stage.scene.sms_locale(at(&stage, it)));
        assert_eq!(countries, shown, "{case}");
        stage.wait(1.);
        let asked = stage.answer_check(InputVerdict::Valid("12025550123".into()));
        let InputToValidate::Sms {
            country_code,
            sender_id,
            ..
        } = asked
        else {
            panic!("{case}: {asked:?}");
        };
        assert_eq!(country_code, sender, "{case}");
        assert_eq!(sender_id, Some(format!("s{sender}")), "{case}");
    }
}
