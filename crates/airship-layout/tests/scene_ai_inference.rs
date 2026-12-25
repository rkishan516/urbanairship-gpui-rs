//! Text inputs that ask a model of the app what the text means.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use airship_layout::environment::Environment;
use airship_layout::model::{AiInference, AirshipLayout, ViewKind};
use airship_layout::scene::{InferenceRequestId, SceneEffect, SceneEvent, SceneState};
use serde_json::{Value, json};
use support::form::{form, form_result, sms, submit, text};
use support::stage::{Stage, button, column, label};

/// A label that shows while the scene knows that the model cannot be used.
fn no_model_hint() -> Value {
    let unavailable = json!({
        "scope": ["$ai", "current", "text_input_inference"],
        "value": { "equals": false },
    });
    label(
        "no model",
        json!({ "visibility": { "default": false, "invert_when_state_matches": unavailable } }),
    )
}

/// A text input that wants its text sorted into a topic.
fn feedback() -> Value {
    let mut input = text("feedback", "text_multiline", true);
    input["ai_inference"] = json!({
        "prompt": "Sort the feedback into one topic.",
        "output_schema": { "type": "string", "enum": ["praise", "shipping", "other"] },
        "additional_context": [
            { "content": "Late parcels are a shipping matter.", "priority": 2 },
            { "content": "Anything else is other." },
        ],
        "subject_hints": { "surface": "feedback_modal" },
    });
    input
}

/// A text input whose model is to answer in the shape of `schema`.
fn asking_for(schema: Value) -> Value {
    let mut input = text("feedback", "text", true);
    input["ai_inference"] = json!({ "prompt": "Sum the feedback up.", "output_schema": schema });
    input
}

fn survey() -> Value {
    form("on_demand", vec![no_model_hint(), feedback(), submit()])
}

/// A scene whose app said whether its model can be used.
fn with_model(view: Value, is_available: bool) -> Stage {
    let mut stage = Stage::new(view);
    stage.send(SceneEvent::TextInferenceChanged { is_available });
    stage
}

/// What the scene put to the model since the effects were last taken.
fn asked(stage: &Stage) -> Vec<(InferenceRequestId, String, AiInference)> {
    let question = |effect: &SceneEffect| match effect {
        SceneEffect::InferFromText {
            request,
            text,
            inference,
        } => Some((*request, text.clone(), inference.clone())),
        _ => None,
    };
    stage.effects.iter().filter_map(question).collect()
}

/// Answers the last question and returns the text that it was about. The
/// effects that remain are those of the answer.
fn infer(stage: &mut Stage, output: Option<Value>) -> String {
    let (request, text, _) = asked(stage).pop().expect("a question to the model");
    stage.effects.clear();
    stage.send(SceneEvent::TextInferred { request, output });
    text
}

/// What the state says about the input named `feedback`.
fn status(stage: &Stage) -> &Value {
    &stage.state("send")["$forms"]["current"]["data"]["children"]["feedback"]["status"]
}

fn form_status(stage: &Stage) -> &Value {
    &stage.state("send")["$forms"]["current"]["status"]["type"]
}

/// The input named `feedback` as the form result has it.
fn reported(stage: &mut Stage) -> Value {
    form_result(stage)["forms"]["survey"]["children"]["feedback"].clone()
}

/// Puts a text to a model that answers `output` to a question for `schema`.
/// Returns `status.ai` and what the form result says.
fn answer_in_shape(schema: &Value, output: &Value) -> (Value, Value) {
    let view = form("on_demand", vec![asking_for(schema.clone()), submit()]);
    let mut stage = with_model(view, true);
    stage.type_text("feedback", "the parcel came a week late");
    stage.tap_and_validate("send");
    infer(&mut stage, Some(output.clone()));
    let state = status(&stage)["ai"].clone();
    (state, reported(&mut stage)["ai_inference"].clone())
}

#[test]
fn a_scene_says_nothing_about_a_model_that_the_app_does_not_have() {
    let mut stage = Stage::new(survey());
    assert_eq!(stage.state("send").get("$ai"), None);
    assert!(!stage.is_visible("no model"));

    stage.type_text("feedback", "the parcel came late");
    stage.wait(5.0);
    assert_eq!(stage.take(), [], "nothing is asked of the app");
    stage.tap_and_validate("send");
    assert_eq!(
        status(&stage),
        &json!({
            "type": "valid",
            "result": { "type": "text_input", "value": "the parcel came late" },
        })
    );
    assert_eq!(
        reported(&mut stage),
        json!({ "type": "text_input", "value": "the parcel came late" })
    );
}

#[test]
fn a_model_that_cannot_be_used_fails_every_text_at_once() {
    let mut stage = with_model(survey(), false);
    assert_eq!(
        stage.state("send")["$ai"],
        json!({ "current": { "text_input_inference": false } })
    );
    assert!(stage.is_visible("no model"));

    stage.type_text("feedback", "the parcel came late");
    assert_eq!(
        status(&stage),
        &json!({ "type": "pending", "ai": { "status": "failed" } })
    );
    stage.wait(5.0);
    assert_eq!(stage.take(), [], "nothing is asked of the app");

    stage.tap_and_validate("send");
    assert_eq!(
        status(&stage),
        &json!({
            "type": "valid",
            "result": { "type": "text_input", "value": "the parcel came late" },
            "ai": { "status": "failed" },
        })
    );
    assert_eq!(
        reported(&mut stage),
        json!({
            "type": "text_input",
            "value": "the parcel came late",
            "ai_inference": { "result": "failed" },
        })
    );
}

#[test]
fn the_model_is_asked_once_the_user_has_stopped_typing() {
    let mut stage = with_model(survey(), true);
    assert_eq!(
        stage.state("send")["$ai"],
        json!({ "current": { "text_input_inference": true } })
    );
    assert!(!stage.is_visible("no model"));

    stage.type_text("feedback", "the parcel");
    stage.wait(1.5);
    stage.type_text("feedback", "  the parcel came late \n");
    assert_eq!(stage.scene.next_deadline(), Some(Duration::from_secs(2)));
    stage.wait(1.5);
    assert_eq!(
        stage.scene.next_deadline(),
        Some(Duration::from_millis(500))
    );
    assert!(asked(&stage).is_empty(), "the user may still be typing");

    stage.wait(0.5);
    let questions = asked(&stage);
    let [(_, text, inference)] = questions.as_slice() else {
        panic!("one question, not {questions:?}");
    };
    assert_eq!(text, "the parcel came late");
    assert_eq!(inference.prompt, "Sort the feedback into one topic.");
    assert_eq!(
        inference.output_schema.as_json(),
        &json!({ "type": "string", "enum": ["praise", "shipping", "other"] })
    );
    let context: Vec<_> = inference
        .additional_context
        .iter()
        .map(|it| (it.content.as_str(), it.priority))
        .collect();
    assert_eq!(
        context,
        [
            ("Late parcels are a shipping matter.", 2.0),
            ("Anything else is other.", 0.0),
        ]
    );
    let hints: Vec<_> = inference.subject_hints.iter().collect();
    assert_eq!(
        hints,
        [(&"surface".to_owned(), &"feedback_modal".to_owned())]
    );

    assert_eq!(stage.scene.next_deadline(), None);
    stage.wait(10.0);
    assert_eq!(asked(&stage).len(), 1, "one question for one text");
}

#[test]
fn a_button_does_not_wait_for_the_pause_in_typing() {
    let mut stage = with_model(survey(), true);
    stage.type_text("feedback", "the parcel came late");
    stage.tap_and_validate("send");
    assert_eq!(asked(&stage).len(), 1);
    assert_eq!(form_status(&stage), "validating");
    assert!(!stage.is_enabled("send"));
    let is_handed_in = stage.effects.iter().any(
        |it| matches!(it, SceneEffect::Report { report, .. } if report.event_type() == "in_app_form_result"),
    );
    assert!(!is_handed_in, "the form waits for the model");

    infer(&mut stage, Some(json!("shipping")));
    assert_eq!(
        status(&stage),
        &json!({
            "type": "valid",
            "result": { "type": "text_input", "value": "the parcel came late" },
            "ai": { "status": "complete", "result": "shipping" },
        })
    );
    assert_eq!(
        reported(&mut stage),
        json!({
            "type": "text_input",
            "value": "the parcel came late",
            "ai_inference": { "result": "success" },
        })
    );
}

#[test]
fn what_the_model_made_of_a_text_shows_before_the_form_is_checked() {
    let mut stage = with_model(survey(), true);
    stage.type_text("feedback", "the parcel came late");
    stage.wait(2.0);
    assert_eq!(status(&stage), &json!({ "type": "pending" }));
    infer(&mut stage, Some(json!("shipping")));
    assert_eq!(
        status(&stage),
        &json!({ "type": "pending", "ai": { "status": "complete", "result": "shipping" } })
    );
    assert_eq!(form_status(&stage), "pending_validation");

    stage.tap_and_validate("send");
    assert!(asked(&stage).is_empty(), "the answer is there already");
    assert_eq!(
        reported(&mut stage)["ai_inference"],
        json!({ "result": "success" })
    );
}

#[test]
fn a_form_that_checks_as_the_user_types_waits_for_the_model() {
    let mut stage = with_model(form("immediate", vec![feedback(), submit()]), true);
    stage.type_text("feedback", "the parcel came late");
    stage.wait(2.0);
    assert_eq!(form_status(&stage), "validating");
    assert!(stage.is_enabled("feedback"), "the user may go on typing");

    infer(&mut stage, Some(json!("shipping")));
    assert_eq!(form_status(&stage), "valid");
    assert!(stage.is_enabled("send"));
    assert_eq!(
        status(&stage)["ai"],
        json!({ "status": "complete", "result": "shipping" })
    );

    stage.type_text("feedback", "something else");
    stage.wait(2.0);
    infer(&mut stage, None);
    assert_eq!(
        status(&stage),
        &json!({
            "type": "valid",
            "result": { "type": "text_input", "value": "something else" },
            "ai": { "status": "failed" },
        }),
        "the model does not decide whether a text is valid"
    );
    assert_eq!(form_status(&stage), "valid");
}

#[test]
fn an_answer_counts_only_in_the_shape_that_the_layout_asks_for() {
    let topic = json!({ "type": "string", "enum": ["praise", "other"] });
    let order = json!({
        "type": "object",
        "properties": { "number": { "type": "integer" }, "note": { "type": "string" } },
        "required": ["number"],
    });
    let numbers = json!({ "type": "array", "items": { "type": "integer" } });
    let cases = [
        (json!({ "type": "string" }), json!("anything"), true),
        (json!({ "type": "string" }), json!(7), false),
        (json!({ "type": "string" }), json!(null), false),
        (topic.clone(), json!("praise"), true),
        (topic, json!("shipping"), false),
        (json!({ "type": "boolean" }), json!(false), true),
        (json!({ "type": "boolean" }), json!("false"), false),
        (json!({ "type": "integer" }), json!(3), true),
        (json!({ "type": "integer" }), json!(3.0), true),
        (json!({ "type": "integer" }), json!(3.5), false),
        (json!({ "type": "number" }), json!(3.5), true),
        (json!({ "type": "number" }), json!("3.5"), false),
        (order.clone(), json!({ "number": 7 }), true),
        (
            order.clone(),
            json!({ "number": 7, "note": null, "more": [1] }),
            true,
        ),
        (order.clone(), json!({ "note": "late" }), false),
        (order.clone(), json!({ "number": null }), false),
        (order.clone(), json!({ "number": 7, "note": 3 }), false),
        (order, json!([7]), false),
        (json!({ "type": "object" }), json!({ "any": "thing" }), true),
        (numbers.clone(), json!([1, 2]), true),
        (numbers.clone(), json!([]), true),
        (numbers.clone(), json!([1, "2"]), false),
        (numbers, json!(1), false),
    ];
    for (schema, output, fits) in cases {
        let expected = if fits {
            json!({ "status": "complete", "result": output })
        } else {
            json!({ "status": "failed" })
        };
        let (state, _) = answer_in_shape(&schema, &output);
        assert_eq!(state, expected, "{output} for {schema}");
    }
}

#[test]
fn a_form_result_carries_only_the_parts_of_an_answer_that_the_layout_marks() {
    let marked = |mut schema: Value| {
        schema["x-ua-report-property"] = json!(true);
        schema
    };
    let text = json!({ "type": "string" });
    let list_of = |items: &Value| json!({ "type": "array", "items": items });
    let whole = marked(json!({
        "type": "object",
        "properties": {
            "topic": marked(text.clone()),
            "summary": text,
            "tags": marked(list_of(&marked(text.clone()))),
            "names": marked(list_of(&text)),
            "order": {
                "type": "object",
                "properties": { "number": marked(json!({ "type": "integer" })) },
            },
            "score": marked(json!({ "type": "integer" })),
            "stars": marked(json!({ "type": "integer" })),
        },
    }));
    let output = json!({
        "topic": "shipping",
        "summary": "The parcel came a week late.",
        "tags": ["late", "parcel"],
        "names": ["Ada"],
        "order": { "number": 7 },
        "stars": null,
        "unasked": true,
    });
    let (state, report) = answer_in_shape(&whole, &output);
    assert_eq!(
        state,
        json!({ "status": "complete", "result": output }),
        "the scene itself sees all of it"
    );
    assert_eq!(
        report,
        json!({
            "result": "success",
            "output": { "topic": "shipping", "tags": ["late", "parcel"] },
        })
    );

    let mut unmarked = whole.clone();
    unmarked["x-ua-report-property"] = json!(false);
    let (_, report) = answer_in_shape(&unmarked, &output);
    assert_eq!(
        report,
        json!({ "result": "success" }),
        "a mark inside an unmarked part does not count"
    );

    let (_, report) = answer_in_shape(&marked(json!({ "type": "boolean" })), &json!(false));
    assert_eq!(report, json!({ "result": "success", "output": false }));
}

#[test]
fn a_text_that_is_kept_back_still_reports_what_the_model_made_of_it() {
    let mut input = asking_for(json!({ "type": "string", "x-ua-report-property": true }));
    input["redact_input"] = json!(true);
    let mut stage = with_model(form("on_demand", vec![input, submit()]), true);
    stage.type_text("feedback", "my door code is 1234");
    stage.tap_and_validate("send");
    infer(&mut stage, Some(json!("delivery")));
    assert_eq!(
        reported(&mut stage),
        json!({
            "type": "text_input",
            "value": "REDACTED",
            "is_redacted": true,
            "ai_inference": { "result": "success", "output": "delivery" },
        })
    );
}

#[test]
fn an_answer_about_text_that_has_changed_since_is_dropped() {
    let mut stage = with_model(survey(), true);
    stage.type_text("feedback", "the parcel came late");
    stage.wait(2.0);
    let (stale, ..) = asked(&stage).pop().unwrap();
    stage.type_text("feedback", "the parcel came late but whole");
    let answer = |request, topic: &str| SceneEvent::TextInferred {
        request,
        output: Some(json!(topic)),
    };
    stage.send(answer(stale, "shipping"));
    assert_eq!(status(&stage), &json!({ "type": "pending" }));

    stage.take();
    stage.wait(2.0);
    let (request, text, _) = asked(&stage).pop().unwrap();
    assert_eq!(text, "the parcel came late but whole");
    stage.send(answer(request, "praise"));
    stage.send(answer(request, "other"));
    stage.send(answer(stale, "shipping"));
    assert_eq!(
        status(&stage)["ai"],
        json!({ "status": "complete", "result": "praise" }),
        "the first answer to a question counts"
    );
}

#[test]
fn a_text_that_the_model_answered_is_not_put_to_it_again() {
    let mut stage = with_model(survey(), true);
    stage.type_text("feedback", "the parcel came late");
    stage.wait(2.0);
    infer(&mut stage, Some(json!("shipping")));

    stage.type_text("feedback", "the parcel came late!");
    assert_eq!(status(&stage), &json!({ "type": "pending" }));
    stage.type_text("feedback", " the parcel came late ");
    let shipping = json!({ "status": "complete", "result": "shipping" });
    assert_eq!(status(&stage)["ai"], shipping);
    stage.wait(5.0);
    assert!(asked(&stage).is_empty());

    // The answer holds when the model has gone since.
    stage.send(SceneEvent::TextInferenceChanged {
        is_available: false,
    });
    stage.type_text("feedback", "the parcel came late?");
    assert_eq!(status(&stage)["ai"], json!({ "status": "failed" }));
    stage.type_text("feedback", "the parcel came late");
    assert_eq!(status(&stage)["ai"], shipping);
}

#[test]
fn a_text_that_the_model_failed_on_is_put_to_it_again() {
    let mut stage = with_model(survey(), true);
    stage.type_text("feedback", "the parcel came late");
    stage.wait(2.0);
    infer(&mut stage, None);
    assert_eq!(status(&stage)["ai"], json!({ "status": "failed" }));

    stage.type_text("feedback", "the parcel came late!");
    stage.type_text("feedback", "the parcel came late");
    assert_eq!(status(&stage), &json!({ "type": "pending" }));
    stage.wait(2.0);
    assert_eq!(
        infer(&mut stage, Some(json!("shipping"))),
        "the parcel came late"
    );
    assert_eq!(
        status(&stage)["ai"],
        json!({ "status": "complete", "result": "shipping" })
    );
}

#[test]
fn a_model_that_goes_away_before_it_is_asked_fails_the_text() {
    let mut stage = with_model(survey(), true);
    stage.type_text("feedback", "the parcel came late");
    stage.send(SceneEvent::TextInferenceChanged {
        is_available: false,
    });
    assert!(stage.is_visible("no model"));
    stage.wait(2.0);
    assert!(asked(&stage).is_empty());
    assert_eq!(
        status(&stage),
        &json!({ "type": "pending", "ai": { "status": "failed" } })
    );

    // A model that comes back is asked about the next text.
    stage.send(SceneEvent::TextInferenceChanged { is_available: true });
    stage.wait(5.0);
    assert!(asked(&stage).is_empty());
    assert_eq!(status(&stage)["ai"], json!({ "status": "failed" }));
    stage.type_text("feedback", "the parcel came late.");
    stage.wait(2.0);
    assert_eq!(asked(&stage).len(), 1);
}

#[test]
fn text_and_numbers_are_put_to_the_model_and_addresses_are_not() {
    let ai_inference = feedback()["ai_inference"].clone();
    let asking = |mut input: Value| {
        input["ai_inference"] = ai_inference.clone();
        input
    };
    let view = form(
        "on_demand",
        vec![
            feedback(),
            asking(text("amount", "number", false)),
            asking(text("email", "email", false)),
            asking(sms(false)),
            submit(),
        ],
    );
    let mut stage = with_model(view, true);
    stage.type_text("feedback", " \n ");
    stage.type_text("amount", "42");
    stage.type_text("email", "ada@example.com");
    stage.type_text("phone", "5035550123");
    stage.wait(5.0);
    let texts: Vec<_> = asked(&stage).into_iter().map(|(_, text, _)| text).collect();
    assert_eq!(texts, ["42"]);

    infer(&mut stage, Some(json!("other")));
    let children = &stage.state("send")["$forms"]["current"]["data"]["children"];
    assert_eq!(
        children["amount"]["status"]["ai"],
        json!({ "status": "complete", "result": "other" })
    );
    for input in ["feedback", "email", "phone"] {
        assert_eq!(children[input]["status"].get("ai"), None, "{input}");
    }
}

#[test]
fn an_input_that_asks_for_something_malformed_stays_a_plain_input() {
    let prompt = "Sort the feedback into one topic.";
    let malformed = [
        json!({ "prompt": prompt, "output_schema": { "type": "tuple" } }),
        json!({ "prompt": prompt, "output_schema": { "type": "array" } }),
        json!({ "prompt": prompt, "output_schema": { "type": "string", "enum": [1, 2] } }),
        json!({
            "prompt": prompt,
            "output_schema": { "type": "object", "properties": { "topic": { "type": "text" } } },
        }),
        json!({ "prompt": prompt }),
        json!({ "output_schema": { "type": "string" } }),
        json!("sort it"),
    ];
    for ai_inference in malformed {
        let mut input = text("feedback", "text", true);
        input["ai_inference"] = ai_inference.clone();
        // `Stage` takes no layout with a view that the SDK cannot show.
        let mut stage = with_model(form("on_demand", vec![input, submit()]), true);
        stage.type_text("feedback", "the parcel came late");
        stage.wait(5.0);
        assert!(asked(&stage).is_empty(), "{ai_inference}");
        stage.tap_and_validate("send");
        assert_eq!(
            reported(&mut stage),
            json!({ "type": "text_input", "value": "the parcel came late" }),
            "{ai_inference}"
        );
    }
}

const NO_MODEL: &str = "On-device AI is unavailable on this device \u{2014} feedback still works, \
                        we just won't auto-route it.";
const NOT_SORTED: &str =
    "Couldn't classify (model unavailable) \u{2014} Next will use the fallback path.";

/// Airship's sample scene that sorts feedback, on screen. `model` is what the
/// app says about its model, if it has one.
fn sample(model: Option<bool>) -> Stage {
    let layout = support::fixture("scenes/ai-inference-feedback-branching.json");
    let layout = AirshipLayout::from_value(layout).unwrap();
    let mut stage = Stage {
        scene: SceneState::new(Arc::new(layout), Environment::default(), "seed"),
        effects: Vec::new(),
        lingers: false,
    };
    stage.send(SceneEvent::Displayed);
    if let Some(is_available) = model {
        stage.send(SceneEvent::TextInferenceChanged { is_available });
    }
    stage.effects.clear();
    stage
}

/// Whether the label with this text is on screen.
fn shows(stage: &Stage, text: &str) -> bool {
    stage.scene.is_shown(stage.id(text))
}

/// What the button of the first page reads.
fn next_button(stage: &Stage) -> String {
    let id = stage.id("Next");
    let ViewKind::Label(label) = &stage.scene.view(id).unwrap().kind else {
        panic!("not a label");
    };
    stage.scene.label(id, label).text.to_owned()
}

#[test]
fn the_sample_scene_goes_to_the_page_of_the_topic_that_the_model_names() {
    let pages = [
        (Some(json!("shipping")), "Shipping issue"),
        (Some(json!("quality")), "Product quality"),
        (Some(json!("praise")), "Thanks for the kind words!"),
        (Some(json!("other")), "Thanks for the feedback"),
        (Some(json!("refund")), "Feedback received"),
        (None, "Feedback received"),
    ];
    for (answer, heading) in pages {
        let mut stage = sample(Some(true));
        assert!(!shows(&stage, NO_MODEL));
        stage.type_text("feedback_text", "the parcel came a week late");
        stage.tap("next_button");
        assert_eq!(next_button(&stage), "Classifying\u{2026}");
        assert!(shows(&stage, "How was your experience?"));
        assert!(!shows(&stage, NOT_SORTED));

        stage.wait(2.0);
        infer(&mut stage, answer.clone());
        assert!(shows(&stage, heading), "{answer:?}");
        assert!(!shows(&stage, "How was your experience?"));
    }
}

#[test]
fn the_sample_scene_takes_its_fallback_page_when_the_model_cannot_be_used() {
    let mut stage = sample(Some(false));
    assert!(shows(&stage, NO_MODEL));
    assert!(!shows(&stage, NOT_SORTED));
    stage.type_text("feedback_text", "the parcel came a week late");
    assert!(shows(&stage, NOT_SORTED));

    stage.tap_and_validate("next_button");
    assert!(asked(&stage).is_empty());
    assert!(shows(&stage, "Feedback received"));
}

/// The Web SDK does not read `ai_inference`, so none of the branches of the
/// first page ever matches there.
#[test]
fn the_sample_scene_stays_on_its_first_page_in_an_app_without_a_model() {
    let mut stage = sample(None);
    stage.type_text("feedback_text", "the parcel came a week late");
    stage.wait(5.0);
    assert!(!shows(&stage, NO_MODEL));
    assert!(!shows(&stage, NOT_SORTED));

    stage.tap_and_validate("next_button");
    assert!(asked(&stage).is_empty());
    assert_eq!(next_button(&stage), "Next");
    assert!(shows(&stage, "How was your experience?"));
    let pager = stage.scene.pager(stage.id("pager")).unwrap();
    assert!(!pager.can_go_next);
}

/// As on Android, where `ai_inference` is a key of the event alone.
#[test]
fn a_parent_form_shows_a_child_form_in_its_state_without_what_the_model_made() {
    let schema = json!({ "type": "string", "x-ua-report-property": true });
    let child = json!({
        "type": "form_controller",
        "identifier": "child",
        "view": column(vec![
            asking_for(schema),
            button("save", json!({ "button_click": ["form_submit"] })),
        ]),
    });
    let mut stage = with_model(form("immediate", vec![child, submit()]), true);
    stage.type_text("feedback", "the parcel came a week late");
    stage.tap_and_validate("save");
    infer(&mut stage, Some(json!("late parcel")));
    let answer = json!({ "type": "text_input", "value": "the parcel came a week late" });
    let shown = &stage.state("send")["$forms"]["current"]["data"]["children"]["child"];
    assert_eq!(shown["children"], json!({ "feedback": answer }));

    stage.tap_and_validate("send");
    let reported = form_result(&mut stage)["forms"]["survey"]["children"]["child"].clone();
    assert_eq!(
        reported["children"]["feedback"]["ai_inference"],
        json!({ "result": "success", "output": "late parcel" })
    );
}
