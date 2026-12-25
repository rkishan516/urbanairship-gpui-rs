use airship_gpui::{Notifications, handle_notification_response};
use gpui::{Pixels, SystemNotificationResponse, TestAppContext};
use serde_json::{Value, json};

use crate::support::{App, World};

const CARD: &str = "airship-notification-open";

fn boarding() -> Value {
    json!({
        "send_id": "boarding",
        "title": "Tidewater",
        "body": "The 9:40 is boarding",
        "tag": "sailing",
        "buttons": [{
            "id": "seat",
            "label": "Pick a seat",
            "actions": { "open": { "type": "url", "content": "https://tidewater.example/seats" } },
        }],
    })
}

impl App {
    fn until_clicks(&mut self, count: usize) -> Vec<Value> {
        self.until("click at the server", |app| {
            let mut events = app.server.web_events();
            events.retain(|it| it["event_type"] == "click");
            (events.len() >= count).then_some(events)
        })
    }

    fn until_opened(&mut self, url: &str) {
        self.until(url, |app| {
            (app.window.opened_url().as_deref() == Some(url)).then_some(())
        });
    }

    fn card_height(&mut self) -> Pixels {
        self.until_seen(CARD).size.height
    }
}

#[gpui::test]
fn a_push_shows_in_the_window_and_its_click_is_reported(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.push(json!({
        "send_id": "deal",
        "body": "Half price on Tuesdays",
        "action": { "^u": "https://tidewater.example/deals" },
    }));
    app.click(CARD);
    app.until_gone(CARD);
    app.until_opened("https://tidewater.example/deals");
    app.until_clicks(1);

    app.push(boarding());
    app.click("airship-notification-seat");
    app.until_gone(CARD);
    app.until_opened("https://tidewater.example/seats");
    app.assert_no_violations();
}

#[gpui::test]
fn a_push_with_the_same_tag_replaces_the_first(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.push(boarding());
    app.until_seen("airship-notification-seat");
    app.push(json!({ "send_id": "gone", "body": "The 9:40 has left", "tag": "sailing" }));
    app.until_gone("airship-notification-seat");
    assert!(app.sees(CARD));
    app.click("airship-notification-dismiss");
    app.until_gone(CARD);
}

#[gpui::test]
fn a_card_leaves_by_itself(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.push(boarding());
    app.until_seen(CARD);
    let mut lasting = boarding();
    lasting["send_id"] = "lasting".into();
    lasting["tag"] = "other".into();
    lasting["require_interaction"] = true.into();
    app.window
        .executor()
        .advance_clock(std::time::Duration::from_secs(9));
    app.until_gone(CARD);
    app.push(lasting);
    app.until_seen(CARD);
    app.window
        .executor()
        .advance_clock(std::time::Duration::from_secs(60));
    app.settle();
    assert!(app.sees(CARD), "the sender wants an answer");
}

#[gpui::test]
fn a_card_has_room_for_the_pictures_that_load_and_for_no_others(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    // One line of text is not as high as an icon.
    let line = json!({ "body": "Boarding", "tag": "sailing", "require_interaction": true });
    app.push(line.clone());
    let plain = app.card_height();

    for (part, picture) in [
        ("icon", "/images/icon.png"),
        ("image", "/images/harbor.png"),
    ] {
        let mut push = line.clone();
        push["send_id"] = part.into();
        push[part] = format!("{}{picture}", app.server.url()).into();
        app.push(push.clone());
        app.until(picture, |app| {
            (!app.server.requests_to(picture).is_empty()).then_some(())
        });
        app.settle();
        assert!(app.card_height() > plain, "{picture}");

        push["send_id"] = format!("lost {part}").into();
        push[part] = format!("{}/images/lost.png", app.server.url()).into();
        app.push(push);
        app.until("card without a gap", |app| {
            (app.card_height() == plain).then_some(())
        });
    }
}

#[gpui::test]
fn the_system_shows_pushes_and_tells_about_clicks(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world
        .options()
        .system_notifications("example.tidewater", "Tidewater");
    let mut app = world.launch_with(options, cx);
    assert_eq!(cx.app_identity().unwrap().0, "example.tidewater");
    app.opt_in();
    app.push(boarding());
    let shown = app.until("notification", |app| {
        app.window.shown_system_notifications().pop()
    });
    assert_eq!(shown.title, "Tidewater");
    assert_eq!(shown.body, "The 9:40 is boarding");
    assert_eq!(shown.actions[0].label, "Pick a seat");

    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: shown.tag,
        action_id: Some("seat".into()),
    });
    app.until_opened("https://tidewater.example/seats");
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn a_notification_that_expires_is_taken_down(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world
        .options()
        .notifications(Notifications::SystemSharedWithApp);
    let mut app = world.launch_with(options, cx);
    assert!(cx.app_identity().is_none(), "that is up to the app");
    cx.update(|cx| cx.set_app_identity("example.tidewater", "Tidewater"));
    app.opt_in();
    let soon = airship_core::Clock::now_ms(&app.clock) / 1000 + 3600;
    app.push(json!({ "send_id": "call", "body": "Last call", "expiry": soon }));
    let shown = app.until("notification", |app| {
        app.window.shown_system_notifications().pop()
    });
    assert!(app.window.dismissed_system_notifications().is_empty());
    app.clock.advance(std::time::Duration::from_secs(3600));
    app.until("removal", |app| {
        let removed = app.window.dismissed_system_notifications();
        (removed == [shown.tag.clone()]).then_some(())
    });

    let own = SystemNotificationResponse {
        tag: "the app's own".into(),
        action_id: None,
    };
    assert!(!cx.update(|cx| handle_notification_response(&own, cx)));
}
