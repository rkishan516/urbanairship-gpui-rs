//! Scenes the user works through.

use airship::{
    CustomEvent,
    layout::scene::{InputVerdict, SceneEvent},
};
use serde_json::json;

use crate::support::{App, OpenScene, World, field, scene_on_screen};

#[tokio::test]
async fn a_survey_reports_its_pages_and_answers() {
    let app = App::registered().await;
    app.wait_for(app.airship.contact().identify("ada"))
        .await
        .unwrap();
    let completed = CustomEvent::new("trip_completed");
    app.wait_for(app.airship.analytics().track(completed))
        .await
        .unwrap();
    let mut scene = app.next_display().await.open_scene();
    scene.wait(20);
    scene.tap("start");
    let score = scene.view("crossing_score");
    scene.send(SceneEvent::ScoreSelected {
        input: score,
        score: 4.,
    });
    scene.tap("work");
    scene.wait(10);
    scene.tap("next");
    scene.type_text("comment", "More tea");
    scene.tap("wifi");
    let cabin = scene.view("cabin");
    scene.send(SceneEvent::OptionSelected {
        dropdown: cabin,
        index: 1,
    });
    scene.wait(20);
    scene.tap("submit");
    scene.wait(9);
    assert!(scene.is_open(), "the check of the answers takes a second");
    scene.wait(1);
    assert!(!scene.is_open());

    let views = app.until_events("in_app_page_view", 3).await;
    assert_eq!(
        field(&views, "/data/page_identifier"),
        ["welcome", "crossing", "details"]
    );
    let history = views[2]["data"]["page_history"].as_array().unwrap();
    assert_eq!(
        field(history, "/page_identifier"),
        ["welcome", "crossing"],
        "the pages before this one"
    );
    assert_eq!(field(history, "/display_time"), ["2.000", "1.000"]);
    app.until_events("in_app_pager_completed", 1).await;

    let results = app.until_events("in_app_form_result", 1).await;
    assert_eq!(results.len(), 1);
    let answers = &results[0]["data"]["forms"]["trip_survey"]["children"];
    assert_eq!(answers["crossing_score"]["value"], 4);
    assert_eq!(answers["reason"]["value"], "work");
    assert_eq!(answers["comment"]["value"], "More tea");
    assert_eq!(answers["used_on_board"]["value"], json!(["wifi"]));
    assert_eq!(answers["cabin"]["value"], "lounge");
    let context = "/data/context/form/submitted";
    assert_eq!(field(&results, context), [true]);

    let resolutions = app.until_events("in_app_resolution", 1).await;
    let resolution = &resolutions[0]["data"]["resolution"];
    assert_eq!(resolution["type"], "user_dismissed");
    assert_eq!(resolution["display_time"], "6.000");
    let summaries = app.until_events("in_app_pager_summary", 1).await;
    let pages = summaries[0]["data"]["viewed_pages"].as_array().unwrap();
    assert_eq!(pages.len(), 3);

    app.until_true("the answer on the contact", || {
        let contact = app.contact().unwrap();
        contact.attributes.get("travel_reason") == Some(&json!("work"))
    })
    .await;
    app.finish().await;
}

#[tokio::test]
async fn addresses_typed_into_a_scene_are_checked_and_registered() {
    let world = World::new().await;
    let messages = json!({ "in_app_messages": [scene_on_screen("profile", address_form())] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    app.create_channel().await;
    app.wait_for(app.airship.contact().identify("ada"))
        .await
        .unwrap();
    app.wait_for(app.airship.track_screen("profile"))
        .await
        .unwrap();
    let mut scene = app.next_display().await.open_scene();

    scene.type_text("email", "ada");
    assert_eq!(answer_check(&app, &mut scene).await, InputVerdict::Invalid);
    scene.type_text("email", "ada@ferry.example");
    let valid = InputVerdict::Valid("ada@ferry.example".into());
    assert_eq!(answer_check(&app, &mut scene).await, valid);
    scene.type_text("phone", "1 (415) 555-0100");
    let valid = InputVerdict::Valid("14155550100".into());
    assert_eq!(answer_check(&app, &mut scene).await, valid);
    scene.tap("send");
    assert!(!scene.is_open());

    app.until_true("both addresses on the contact", || {
        app.contact().unwrap().channels.len() == 3
    })
    .await;
    app.until_events("in_app_form_result", 1).await;
    app.finish().await;
}

/// Sharing needs a click, and a scene has more to click on than buttons.
#[tokio::test]
async fn a_scene_shares_only_what_the_user_clicked() {
    let world = World::new().await;
    let share = |text: &str| json!({ "share_action": text });
    let page = json!({
        "identifier": "offer",
        "display_actions": share("on its own"),
        "view": {
            "type": "text_input",
            "identifier": "words",
            "input_type": "text",
            "text_appearance": { "font_size": 14 },
            "event_handlers": [{ "type": "tap", "actions": share("after a tap") }],
        },
    });
    let view = json!({
        "type": "pager_controller",
        "identifier": "offers",
        "view": { "type": "pager", "items": [page] },
    });
    let messages = json!({ "in_app_messages": [scene_on_screen("offers", view)] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    app.create_channel().await;
    app.wait_for(app.airship.track_screen("offers"))
        .await
        .unwrap();
    let mut scene = app.next_display().await.open_scene();
    scene.tap("words");
    app.until_true("the text is shared", || !app.host.did().is_empty())
        .await;
    app.settle().await;
    assert_eq!(app.host.did(), ["shared after a tap"]);
    app.finish().await;
}

#[tokio::test]
async fn a_link_in_a_scene_goes_to_the_app_before_the_system() {
    let world = World::new().await;
    let words = json!({
        "type": "label", "text": "Read more", "text_appearance": { "font_size": 14 },
    });
    let messages = json!({ "in_app_messages": [scene_on_screen("news", words)] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    app.airship.set_navigation_handler(Some(app.host.clone()));
    app.create_channel().await;
    app.wait_for(app.airship.track_screen("news"))
        .await
        .unwrap();
    let mut scene = app.next_display().await.open_scene();
    for url in ["tidewater://deals", "https://tidewater.example/deals"] {
        let before = app.host.did().len();
        scene.send(SceneEvent::LinkTapped(url.into()));
        app.until_true("the link is open", || app.host.did().len() > before)
            .await;
    }
    let expected = [
        "went to tidewater://deals",
        "opened https://tidewater.example/deals",
    ];
    assert_eq!(app.host.did(), expected);
    app.finish().await;
}

/// Lets the user stop typing, and the SDK check what is there.
async fn answer_check(app: &App, scene: &mut OpenScene) -> InputVerdict {
    scene.wait(15);
    let (request, input) = scene.checks.pop().expect("something to check");
    let check = app.airship.scenes().validate_input(input);
    let verdict = app.wait_for(check).await;
    scene.send(SceneEvent::InputValidated {
        request,
        verdict: verdict.clone(),
    });
    verdict
}

fn address_form() -> serde_json::Value {
    let input = |identifier: &str| {
        json!({
            "type": "text_input",
            "identifier": identifier,
            "input_type": identifier,
            "required": true,
            "text_appearance": { "font_size": 14 },
        })
    };
    let mut email = input("email");
    email["email_registration"] = json!({ "type": "double_opt_in" });
    let mut phone = input("sms");
    phone["identifier"] = json!("phone");
    phone["locales"] = json!([{
        "country_code": "US", "prefix": "+1",
        "registration": { "type": "opt_in", "sender_id": "17372004196" },
    }]);
    let send = json!({
        "type": "label_button",
        "identifier": "send",
        "button_click": ["form_submit", "dismiss"],
        "enabled": ["form_validation"],
        "label": { "type": "label", "text": "Send", "text_appearance": { "font_size": 14 } },
    });
    let items = [email, phone, send]
        .map(|view| json!({ "size": { "width": "100%", "height": "auto" }, "view": view }));
    json!({
        "type": "form_controller",
        "identifier": "addresses",
        "submit": "submit_event",
        "response_type": "user_feedback",
        "validation_mode": { "type": "immediate" },
        "view": { "type": "linear_layout", "direction": "vertical", "items": items },
    })
}
