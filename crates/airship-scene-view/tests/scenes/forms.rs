//! Forms from the first key to the report, with inputs that the host checks.

use airship_layout::scene::{ChannelRegistration, InputToValidate, InputVerdict};
use airship_scene_view::SceneViewEvent;
use gpui::{TestAppContext, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full, layout};

fn address(extra: Value) -> Value {
    let input = json!({
        "required": true, "content_description": "Email",
        "email_registration": { "type": "double_opt_in" },
    });
    text_input("email", "email", merged(input, extra))
}

fn thanks() -> Value {
    let when = json!({
        "scope": ["$forms", "current", "status"], "key": "type",
        "value": { "equals": "submitted" },
    });
    merged(
        label("Thank you"),
        json!({ "visibility": { "default": false, "invert_when_state_matches": when } }),
    )
}

fn is_enabled(scene: &mut Scene<'_>, name: &str) -> bool {
    let node = scene.named(name);
    let actions = node["on_action"].as_array().cloned().unwrap_or_default();
    actions.contains(&json!("Click"))
}

#[gpui::test]
fn a_form_is_filled_in_and_handed_in_by_keyboard(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        full(form(vec![
            text_input("name", "text", json!({ "required": true })),
            text_input("city", "text", json!({})),
            submit(),
            thanks(),
        ])),
    );
    assert_eq!(
        scene.reports(),
        [
            json!(["in_app_form_display", {
                "form_identifier": "survey", "form_type": "form",
            }]),
            json!(["in_app_display", {}]),
        ]
    );
    scene.cx.simulate_input("Ada");
    scene.press("tab");
    scene.cx.simulate_input("London");
    scene.press("tab enter");
    scene.wait(2.);
    assert_eq!(
        scene.reports(),
        [
            json!(["in_app_form_result", { "forms": { "survey": {
                "type": "form", "response_type": "user_feedback",
                "children": {
                    "name": { "type": "text_input", "value": "Ada" },
                    "city": { "type": "text_input", "value": "London" },
                },
            } } }]),
            json!(["in_app_button_tap", { "button_identifier": "send" }]),
        ]
    );
    assert!(scene.has("Thank you"));
    scene.fill("name", "Bob");
    scene.hand_in();
    assert_eq!(scene.reports(), [] as [Value; 0], "it is handed in once");
}

#[gpui::test]
fn an_address_is_checked_by_the_host(cx: &mut TestAppContext) {
    let mut form = form(vec![address(json!({})), submit()]);
    form["validation_mode"] = json!({ "type": "immediate" });
    let mut scene = Scene::open(cx, full(form));
    assert!(!is_enabled(&mut scene, "send label"));
    scene.fill("email", "ada@example.com");
    assert!(
        scene.host.inputs.borrow().is_empty(),
        "the user may still type"
    );
    scene.wait(2.);
    let (input, answer) = scene.host.inputs.borrow_mut().pop().unwrap();
    assert_eq!(input, InputToValidate::Email("ada@example.com".into()));
    scene.take_events();
    scene.click("send");
    scene.wait(2.);
    let events = scene.take_events();
    assert!(events.is_empty(), "nobody knows the answer: {events:?}");

    answer
        .send(InputVerdict::Valid("ada@example.com".into()))
        .ok();
    scene.wait(1.);
    let events = scene.take_events();
    let registered = events.iter().find_map(|event| match event {
        SceneViewEvent::RegisterChannels(channels) => Some(channels.as_slice()),
        _ => None,
    });
    assert!(
        matches!(registered, Some([ChannelRegistration::Email { address, .. }]) if address == "ada@example.com"),
        "{events:?}"
    );
}

#[gpui::test]
fn a_rejected_address_shows_its_error(cx: &mut TestAppContext) {
    let set = |value: bool| json!({ "state_actions": [{ "type": "set", "key": "wrong", "value": value }] });
    let input = address(json!({ "on_error": set(true), "on_edit": set(false) }));
    let error = visible_when(label("No such address"), "wrong", json!(true));
    let view = with_state(form(vec![input, error, submit()]));
    let mut scene = Scene::open(cx, full(view));
    scene.fill("email", "ada@example.co");
    scene.wait(2.);
    let (_, answer) = scene.host.inputs.borrow_mut().pop().unwrap();
    answer.send(InputVerdict::Invalid).ok();
    scene.cx.run_until_parked();
    assert!(scene.has("No such address"));
    assert!(!is_enabled(&mut scene, "send label"));
    scene.press("m");
    assert!(!scene.has("No such address"));
}

#[gpui::test]
fn a_phone_number_has_a_country(cx: &mut TestAppContext) {
    let phone = text_input(
        "phone",
        "sms",
        json!({ "required": true, "locales": [
            { "country_code": "US", "prefix": "+1" }, { "country_code": "FR", "prefix": "+33" },
        ] }),
    );
    let mut scene = Scene::open(cx, full(form(vec![phone, submit()])));
    let country = scene.named("Country code");
    assert_eq!(country["value"], "US +1");
    scene.press("down");
    let country = scene.named("Country code");
    assert_eq!(country["value"], "FR +33");
    scene.press("tab");
    scene.cx.simulate_input("612345678");
    scene.wait(2.);
    let (input, _) = scene.host.inputs.borrow_mut().pop().unwrap();
    let InputToValidate::Sms { number, prefix, .. } = input else {
        panic!("{input:?}");
    };
    assert_eq!((number.as_str(), prefix.as_str()), ("612345678", "+33"));
}

#[gpui::test]
fn a_button_that_validates_leaves_the_field(cx: &mut TestAppContext) {
    let set = json!({ "state_actions": [{ "type": "set", "key": "wrong", "value": true }] });
    let name = text_input("name", "text", json!({ "required": true, "on_error": set }));
    let error = visible_when(label("Tell us your name"), "wrong", json!(true));
    let mut form = form(vec![name, error, submit()]);
    form["validation_mode"] = json!({ "type": "on_demand" });
    let mut scene = Scene::open(cx, full(with_state(form)));
    scene.click("name");
    scene.hand_in();
    assert!(scene.has("Tell us your name"));
    scene.reports();
    scene.press("tab");
    scene.cx.simulate_input("Ada");
    scene.hand_in();
    assert_eq!(scene.answers(), json!({ "name": "Ada" }));
}

#[gpui::test]
fn the_label_of_a_field_names_it(cx: &mut TestAppContext) {
    let label_of = |text, view: &str| {
        let labels = json!({ "labels": { "type": "labels", "view_id": view } });
        merged(label(text), labels)
    };
    let cabin = json!({
        "type": "dropdown_input", "identifier": "cabin", "place_holder": "Choose one",
        "text_appearance": {},
        "options": { "type": "default", "options": [{ "reporting_value": "a", "label": "A" }] },
    });
    let mut scene = Scene::open(
        cx,
        full(form(vec![
            label_of("Your name", "name"),
            text_input("name", "text", json!({})),
            label_of("Cabin", "cabin"),
            cabin,
        ])),
    );
    assert_eq!(scene.names_of("TextInput"), ["Your name"]);
    assert_eq!(scene.names_of("ComboBox"), ["Cabin"]);
}

/// Measured with the Web SDK: a browser names an `<input>` by its placeholder, but not a
/// `<select>`, where the placeholder is an option and so the value.
#[gpui::test]
fn a_placeholder_names_a_text_field_but_not_a_dropdown(cx: &mut TestAppContext) {
    let hint = json!({ "place_holder": "Pick one" });
    let dropdown = |identifier: &str| {
        json!({
            "type": "dropdown_input", "identifier": identifier, "place_holder": "Pick one",
            "text_appearance": {},
            "options": { "type": "default", "options": [{ "reporting_value": "a", "label": "A" }] },
        })
    };
    let more = json!({ "labels": { "type": "describes", "view_id": "cabin" } });
    let mut scene = Scene::open(
        cx,
        full(form(vec![
            text_input("name", "text", hint),
            dropdown("size"),
            dropdown("cabin"),
            merged(label("Only one"), more),
        ])),
    );
    assert_eq!(scene.names_of("TextInput"), ["Pick one"]);
    assert_eq!(scene.names_of("ComboBox"), ["", "Only one"]);
    let nodes = scene.spoken().into_iter();
    let mut dropdowns = nodes.filter(|node| node["role"] == "ComboBox");
    assert!(dropdowns.all(|node| node["value"] == "Pick one"));
}

#[gpui::test]
fn an_nps_survey_is_handed_in_with_the_name_of_its_score(cx: &mut TestAppContext) {
    let score = json!({
        "type": "score", "identifier": "rating", "required": true,
        "style": {
            "type": "number_range", "start": 0, "end": 10, "spacing": 2, "bindings": {
                "selected": { "shapes": [], "text_appearance": label("")["text_appearance"] },
                "unselected": { "shapes": [], "text_appearance": label("")["text_appearance"] },
            },
        },
    });
    let view = json!({
        "type": "nps_form_controller", "identifier": "survey", "nps_identifier": "rating",
        "response_type": "nps",
        "submit": "submit_event",
        "view": list("vertical", vec![
            sized(json!("100%"), json!(40), score), sized(json!(100), json!(40), submit()),
        ]),
    });
    let mut scene = Scene::open(cx, full(view));
    scene.click("score-9");
    scene.reports();
    scene.hand_in();
    assert_eq!(
        scene.reports()[0][1]["forms"]["survey"],
        json!({
            "type": "nps",
            "response_type": "nps",
            "score_id": "rating",
            "children": { "rating": { "type": "score", "value": 9 } },
        })
    );
}

#[gpui::test]
fn a_field_for_many_lines_is_filled_from_the_top(cx: &mut TestAppContext) {
    let field = text_input(
        "story",
        "text_multiline",
        json!({ "content_description": "Story" }),
    );
    let single = text_input("name", "text", json!({}));
    let items = vec![
        sized(json!("100%"), json!(200), field),
        sized(json!("100%"), json!(200), single),
    ];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", items)])));
    scene.wait(0.5);
    let caret = |scene: &mut Scene<'_>, field: &'static str| {
        let top = scene.at(field).top();
        scene.click(field);
        scene.cx.simulate_input("a");
        scene.cx.run_until_parked();
        let carets = scene.cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let is_caret = |quad: &gpui::Quad| quad.bounds.size.width.as_f32() == 2. * scale;
            quads
                .filter(is_caret)
                .map(|quad| px(quad.bounds.origin.y.as_f32() / scale))
                .collect::<Vec<_>>()
        });
        assert_eq!(carets.len(), 1, "{carets:?}");
        carets[0] - top
    };
    assert_eq!(caret(&mut scene, "story"), px(5.));
    assert!(
        caret(&mut scene, "name") > px(80.),
        "one line sits in the middle"
    );
}

#[gpui::test]
fn a_banner_checks_and_hands_in_its_form_under_the_pointer(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({ "required": true }));
    let form = form(vec![name, submit()]);
    let banner = banner("top", json!({}), form);
    let mut scene = Scene::open(cx, layout(&banner));
    scene.wait(0.5);
    scene.fill("name", "Ada");
    let send = scene.at("send").center();
    scene.hover(send);
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "name": "Ada" }));
}

/// A screen reader announces it, as an alert is a live region.
#[gpui::test]
fn a_field_that_is_wrong_says_so_until_it_is_right(cx: &mut TestAppContext) {
    let mut form = form(vec![
        text_input("name", "text", json!({ "required": true })),
        submit(),
    ]);
    form["validation_mode"] = json!({ "type": "on_demand" });
    let mut scene = Scene::open(cx, full(form));
    assert_eq!(scene.names_of("Alert"), [] as [&str; 0]);
    scene.hand_in();
    assert_eq!(scene.names_of("Alert"), ["Invalid input"]);
    scene.fill("name", "Ada");
    assert_eq!(scene.names_of("Alert"), [] as [&str; 0]);
}

#[gpui::test]
fn an_empty_form_that_is_checked_at_once_opens_without_a_complaint(cx: &mut TestAppContext) {
    let mut form = form(vec![
        text_input("name", "text", json!({ "required": true })),
        submit(),
    ]);
    form["validation_mode"] = json!({ "type": "immediate" });
    let mut scene = Scene::open(cx, full(form));
    scene.wait(2.);
    assert_eq!(scene.names_of("Alert"), [] as [&str; 0]);
}

#[gpui::test]
fn an_empty_description_does_not_take_the_name_from_a_field(cx: &mut TestAppContext) {
    let field = json!({ "content_description": "", "place_holder": "Your words" });
    let mut scene = Scene::open(cx, full(form(vec![text_input("name", "text", field)])));
    assert_eq!(scene.names_of("TextInput"), ["Your words"]);
}
