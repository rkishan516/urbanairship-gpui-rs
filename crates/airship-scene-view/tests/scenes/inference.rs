//! Text inputs that an app with a model of its own puts to it.

use airship_layout::model::AirshipLayout;
use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full, layout};

const NO_MODEL: &str = "Feedback is not sorted on this device";
const LATE_PARCEL: &str = "About a late parcel";
const NOT_SORTED: &str = "Could not sort this";
const PROMPT: &str = "Sort the feedback into one topic.";

fn shown_when(text: &str, scope: Value, key: &str, value: Value) -> Value {
    let when = json!({ "scope": scope, "key": key, "value": { "equals": value } });
    merged(
        label(text),
        json!({ "visibility": { "default": false, "invert_when_state_matches": when } }),
    )
}

/// An input whose text a model is to sort, and what the scene says about the
/// model and its answer.
fn feedback() -> Value {
    let input = text_input(
        "feedback",
        "text_multiline",
        json!({
            "required": true,
            "ai_inference": {
                "prompt": PROMPT,
                "output_schema": {
                    "type": "string", "enum": ["praise", "shipping"],
                    "x-ua-report-property": true,
                },
            },
        }),
    );
    let answer = json!([
        "$forms", "current", "data", "children", "feedback", "status", "ai"
    ]);
    form(vec![
        shown_when(
            NO_MODEL,
            json!(["$ai", "current"]),
            "text_input_inference",
            json!(false),
        ),
        input,
        shown_when(LATE_PARCEL, answer.clone(), "result", json!("shipping")),
        shown_when(NOT_SORTED, answer, "status", json!("failed")),
        submit(),
    ])
}

fn with_model(cx: &mut TestAppContext, is_available: bool) -> Scene<'_> {
    let host = Host {
        text_model: Some(is_available),
        ..Host::default()
    };
    Scene::with(cx, full(feedback()), host, |_| {})
}

/// The input named `feedback` as the form was handed in with it.
fn handed_in(scene: &mut Scene<'_>) -> Value {
    scene.click("send");
    let reports = scene.reports();
    let result = reports.iter().find(|it| it[0] == "in_app_form_result");
    result.expect("a form result")[1]["forms"]["survey"]["children"]["feedback"].clone()
}

/// The scene that Airship's SDKs carry as their sample for this.
fn sample() -> AirshipLayout {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../airship-layout/tests/fixtures/scenes/ai-inference-feedback-branching.json"
    );
    let text = std::fs::read_to_string(path).unwrap();
    layout(&serde_json::from_str(&text).unwrap())
}

/// Whether the label stands in the pager, once nothing moves.
fn is_on_page(scene: &mut Scene<'_>, text: &'static str) -> bool {
    scene.wait(0.4);
    let pages = scene.at("pages");
    scene.has(text) && pages.contains(&scene.at(text).center())
}

#[gpui::test]
fn an_app_without_a_model_gets_a_plain_text_input(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(feedback()));
    assert!(!scene.has(NO_MODEL));
    scene.fill("feedback", "the parcel came late");
    scene.wait(5.);
    assert!(scene.host.texts.borrow().is_empty());
    assert!(!scene.has(NOT_SORTED));
    assert_eq!(
        handed_in(&mut scene),
        json!({ "type": "text_input", "value": "the parcel came late" })
    );
}

#[gpui::test]
fn text_goes_to_the_model_of_the_app_once_the_user_stops_typing(cx: &mut TestAppContext) {
    let mut scene = with_model(cx, true);
    assert!(!scene.has(NO_MODEL));
    scene.fill("feedback", "the parcel came late");
    scene.wait(1.);
    assert!(
        scene.host.texts.borrow().is_empty(),
        "the user may still type"
    );
    scene.wait(1.);
    let asked = scene.host.texts.borrow_mut().pop().expect("a question");
    assert_eq!(asked.text, "the parcel came late");
    assert_eq!(asked.inference.prompt, PROMPT);
    assert!(!scene.has(LATE_PARCEL));

    asked.answer.send(Some(json!("shipping"))).ok();
    scene.cx.run_until_parked();
    assert!(scene.has(LATE_PARCEL));
    assert_eq!(
        handed_in(&mut scene),
        json!({
            "type": "text_input",
            "value": "the parcel came late",
            "ai_inference": { "result": "success", "output": "shipping" },
        })
    );
    assert!(scene.host.texts.borrow().is_empty(), "it is asked once");
}

#[gpui::test]
fn a_scene_follows_a_model_that_becomes_usable_while_it_shows(cx: &mut TestAppContext) {
    let mut scene = with_model(cx, false);
    assert!(scene.has(NO_MODEL));
    scene.fill("feedback", "thanks");
    assert!(scene.has(NOT_SORTED));
    assert!(scene.host.texts.borrow().is_empty());

    scene.view.update_in(scene.cx, |view, window, cx| {
        view.set_text_model(true, window, cx);
    });
    scene.cx.run_until_parked();
    assert!(!scene.has(NO_MODEL));
    scene.press("!");
    assert!(!scene.has(NOT_SORTED));
    scene.wait(2.);
    let asked = scene.host.texts.borrow_mut().pop().expect("a question");
    assert_eq!(asked.text, "thanks!");
}

#[gpui::test]
fn a_model_that_does_not_answer_is_given_up_after_two_minutes(cx: &mut TestAppContext) {
    let mut scene = with_model(cx, true);
    scene.fill("feedback", "the parcel came late");
    scene.wait(2.);
    let asked = scene.host.texts.borrow_mut().pop().expect("a question");
    scene.wait(119.);
    assert!(!scene.has(NOT_SORTED));
    scene.wait(2.);
    assert!(scene.has(NOT_SORTED));
    assert_eq!(
        handed_in(&mut scene)["ai_inference"],
        json!({ "result": "failed" })
    );
    drop(asked);
}

#[gpui::test]
fn the_sample_scene_waits_for_the_model_and_shows_the_page_that_it_names(cx: &mut TestAppContext) {
    let host = Host {
        text_model: Some(true),
        ..Host::default()
    };
    let mut scene = Scene::with(cx, sample(), host, |_| {});
    assert!(is_on_page(&mut scene, "How was your experience?"));
    scene.fill("feedback_text", "the parcel came a week late");
    assert!(scene.names_of("Button").contains(&"Next".to_owned()));

    scene.click("next_button");
    let asked = scene.host.texts.borrow_mut().pop().expect("a question");
    assert_eq!(asked.text, "the parcel came a week late");
    assert!(
        scene
            .names_of("Button")
            .contains(&"Classifying…".to_owned()),
        "{:?}",
        scene.names_of("Button")
    );
    assert!(is_on_page(&mut scene, "How was your experience?"));

    asked.answer.send(Some(json!("shipping"))).ok();
    scene.wait(2.);
    assert!(is_on_page(&mut scene, "Shipping issue"));
    assert!(!is_on_page(&mut scene, "How was your experience?"));
}

#[gpui::test]
fn the_sample_scene_stays_on_its_first_page_in_an_app_without_a_model(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, sample());
    scene.fill("feedback_text", "the parcel came a week late");
    scene.click("next_button");
    scene.wait(3.);
    assert!(scene.host.texts.borrow().is_empty());
    assert!(is_on_page(&mut scene, "How was your experience?"));
    assert!(scene.names_of("Button").contains(&"Next".to_owned()));
}

#[gpui::test]
async fn an_answer_that_comes_between_two_windows_counts(cx: &mut TestAppContext) {
    let mut scene = with_model(cx, true);
    scene.fill("feedback", "the parcel came late");
    scene.wait(2.);
    let sort = |scene: &mut Scene<'_>| {
        let asked = scene.host.texts.borrow_mut().pop().expect("a question");
        asked.answer.send(Some(json!("shipping"))).ok();
    };
    scene.change_window(sort).await;
    assert!(scene.has(LATE_PARCEL));
}
