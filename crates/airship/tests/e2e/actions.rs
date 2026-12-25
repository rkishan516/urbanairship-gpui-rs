//! The action maps of messages, pushes and preference centers.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use airship::{
    Action, ActionContext, ActionOutcome, DisplayOutcome, Error, Permission, PermissionDelegate,
    PermissionStatus, Result, ScheduleState,
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::support::{App, FakeHost, FakePermission, World, field, packed_layout, scene_on_screen};

/// What an app may add. One of them has a bug.
enum Custom {
    Record(Arc<FakeHost>),
    Broken,
}

#[async_trait]
impl Action for Custom {
    async fn run(&self, value: &Value, _context: &ActionContext) -> Result<()> {
        match self {
            Self::Record(host) => {
                let text = value.as_str().unwrap_or_default();
                airship::AppHost::copy_text(&**host, text).await
            }
            Self::Broken => panic!("a bug in the app"),
        }
    }
}

impl App {
    async fn run(&self, actions: Value, context: ActionContext) -> BTreeMap<String, ActionOutcome> {
        let run = self
            .airship
            .actions()
            .run(actions.as_object().unwrap(), context);
        self.wait_for(run).await.into_iter().collect()
    }

    async fn until_schedule(&self, id: &str, is_waiting: bool) {
        for _ in 0..50 {
            let schedules = self.airship.in_app().schedules();
            let schedules = self.wait_for(schedules).await.unwrap();
            let mut waiting = schedules
                .iter()
                .filter(|it| it.state != ScheduleState::Finished);
            if waiting.any(|it| it.id == id) == is_waiting {
                return;
            }
            self.settle().await;
        }
        panic!("{id} should wait: {is_waiting}");
    }

    /// Runs actions that must all succeed.
    async fn click(&self, actions: Value) {
        for (name, outcome) in self.run(actions, ActionContext::user_interaction()).await {
            assert_eq!(outcome, ActionOutcome::Done, "{name}");
        }
    }
}

#[tokio::test]
async fn actions_change_the_audience_and_track_events() {
    let app = App::registered().await;
    app.click(json!({
        "add_tags_action": { "channel": { "trips": ["ferry", "train"] }, "device": ["traveller"] },
        "set_attributes_action": [
            { "type": "channel", "action": "set", "name": "seat", "value": "14A" },
        ],
        "subscription_list_action": [
            { "type": "contact", "action": "subscribe", "list": "fare_deals", "scope": "web" },
        ],
        "add_custom_event_action": { "event_name": "booked", "event_value": "12.5" },
    }))
    .await;
    app.click(json!({ "^-t": { "channel": { "trips": ["train"] } } }))
        .await;

    let tracked = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&tracked, "/data/event_name"), ["booked"]);
    app.until_true("the audience changes", || {
        let (channel, contact) = (app.channel(), app.contact().unwrap());
        let trips: Vec<_> = channel.tags.get("trips").into_iter().flatten().collect();
        trips == ["ferry"]
            && channel.tags.contains_key("device")
            && channel.attributes.get("seat") == Some(&json!("14A"))
            && contact.subscription_lists.contains_key("fare_deals")
    })
    .await;
    app.finish().await;
}

#[tokio::test]
async fn one_bad_action_does_not_stop_the_others() {
    let app = App::registered().await;
    let actions = app.airship.actions();
    actions.register("broken", Arc::new(Custom::Broken));
    let outcomes = app
        .run(
            json!({
                "broken": {},
                "rate_app_action": {},
                "add_tags_action": 5,
                "open_external_url_action": "file:///etc/passwd",
                "^c": "TIDE19",
            }),
            ActionContext::user_interaction(),
        )
        .await;
    assert!(matches!(outcomes["broken"], ActionOutcome::Failed(_)));
    assert_eq!(outcomes["rate_app_action"], ActionOutcome::Unknown);
    for refused in ["add_tags_action", "open_external_url_action"] {
        let outcome = &outcomes[refused];
        assert!(
            matches!(outcome, ActionOutcome::Failed(Error::InvalidValue(_))),
            "{refused}: {outcome:?}"
        );
    }
    assert_eq!(outcomes["^c"], ActionOutcome::Done);
    assert_eq!(app.host.did(), ["copied TIDE19"]);
    app.finish().await;
}

#[tokio::test]
async fn an_app_can_add_and_replace_actions() {
    let app = App::registered().await;
    let actions = app.airship.actions();
    actions.register("greet", Arc::new(Custom::Record(app.host.clone())));
    actions.register("^s", Arc::new(Custom::Record(app.host.clone())));
    app.click(json!({ "greet": "Ahoy" })).await;
    app.click(json!({ "share_action": "own" })).await;
    actions.unregister("share_action");
    app.click(json!({ "share_action": { "text": "built in" } }))
        .await;
    let did = app.host.did();
    assert_eq!(did, ["copied Ahoy", "copied own", "shared built in"]);
    app.finish().await;
}

#[tokio::test]
async fn sharing_and_copying_need_a_click() {
    let app = App::registered().await;
    let actions = json!({ "share_action": "a", "clipboard_action": "b" });
    for (name, outcome) in app.run(actions, ActionContext::passive()).await {
        assert!(
            matches!(outcome, ActionOutcome::Failed(Error::UnsupportedContext(_))),
            "{name}: {outcome:?}"
        );
    }
    assert!(app.host.did().is_empty());
    app.click(json!({ "open_preference_center_action": "travel" }))
        .await;
    assert_eq!(app.host.did(), ["showed preference center travel"]);
    app.finish().await;
}

#[tokio::test]
async fn a_scene_asks_for_push_and_reports_the_answer() {
    let world = World::new().await;
    let button = json!({
        "type": "label_button",
        "identifier": "allow",
        "button_click": ["dismiss"],
        "label": { "type": "label", "text": "Allow", "text_appearance": { "font_size": 14 } },
        "actions": { "prompt_permission_action": {
            "permission": "display_notifications", "enable_airship_usage": true,
        } },
    });
    let messages = json!({ "in_app_messages": [scene_on_screen("alerts", button)] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    let user = Arc::new(FakePermission::answered_with(PermissionStatus::Granted));
    let permissions = app.airship.permissions();
    permissions.set_delegate(Permission::DisplayNotifications, user);
    app.create_channel().await;
    app.wait_for(app.airship.track_screen("alerts"))
        .await
        .unwrap();
    app.next_display().await.open_scene().tap("allow");

    let results = app.until_events("in_app_permission_result", 1).await;
    assert_eq!(
        field(&results, "/data/permission"),
        ["display_notifications"]
    );
    let statuses = ["starting", "ending"].map(|when| {
        let status = &results[0]["data"][format!("{when}_permission_status")];
        status.as_str().unwrap()
    });
    assert_eq!(statuses, ["not_determined", "granted"]);
    app.until_true("an address to push to", || {
        app.channel().registration["push_address"].is_string()
    })
    .await;
    app.finish().await;
}

/// Notes for each request whether a user gesture started it.
#[derive(Default)]
struct NotesGestures(Mutex<Vec<bool>>);

#[async_trait]
impl PermissionDelegate for NotesGestures {
    async fn check(&self) -> PermissionStatus {
        PermissionStatus::NotDetermined
    }

    async fn request(&self) -> PermissionStatus {
        PermissionStatus::NotDetermined
    }

    async fn request_permission(&self, is_user_interaction: bool) -> PermissionStatus {
        self.0.lock().push(is_user_interaction);
        self.request().await
    }
}

#[tokio::test]
async fn a_delegate_learns_whether_a_user_gesture_ran_the_action() {
    let app = App::registered().await;
    let delegate = Arc::new(NotesGestures::default());
    let permissions = app.airship.permissions();
    permissions.set_delegate(Permission::Location, delegate.clone());
    let ask = json!({ "prompt_permission_action": { "permission": "location" } });
    app.run(ask.clone(), ActionContext::user_interaction())
        .await;
    app.run(ask, ActionContext::passive()).await;
    assert_eq!(*delegate.0.lock(), [true, false]);
    app.finish().await;
}

/// As on the web, where a scene does not tell its own requests from those of the user.
#[tokio::test]
async fn a_request_of_a_scene_counts_as_one_of_the_user() {
    let world = World::new().await;
    let page = json!({
        "identifier": "welcome",
        "display_actions": { "prompt_permission_action": { "permission": "location" } },
        "view": { "type": "empty_view" },
    });
    let view = json!({
        "type": "pager_controller",
        "identifier": "pages",
        "view": { "type": "pager", "items": [page] },
    });
    let messages = json!({ "in_app_messages": [scene_on_screen("harbour", view)] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    let delegate = Arc::new(NotesGestures::default());
    let permissions = app.airship.permissions();
    permissions.set_delegate(Permission::Location, delegate.clone());
    app.create_channel().await;
    app.wait_for(app.airship.track_screen("harbour"))
        .await
        .unwrap();
    let _scene = app.next_display().await.open_scene();
    app.until_events("in_app_permission_result", 1).await;
    assert_eq!(*delegate.0.lock(), [true]);
    app.finish().await;
}

#[tokio::test]
async fn schedules_can_be_added_and_cancelled() {
    let app = App::registered().await;
    let on_event = |id: &str, event: &str| {
        json!({ "schedule_actions": {
            "id": id,
            "group": "reminders",
            "triggers": [{
                "type": "custom_event_count", "goal": 1,
                "predicate": { "key": "event_name", "value": { "equals": event } },
            }],
            "actions": { "add_tags_action": { "channel": { "reminded": [id] } } },
        } })
    };
    app.click(on_event("first", "one")).await;
    app.click(on_event("second", "two")).await;
    app.until_schedule("second", true).await;
    app.click(json!({ "cancel_scheduled_actions": { "ids": "second" } }))
        .await;
    app.until_schedule("second", false).await;

    app.click(json!({ "^+e": { "name": "two" } })).await;
    app.click(json!({ "^+e": { "name": "one" } })).await;
    app.until_true("the reminder", || {
        app.channel().tags.contains_key("reminded")
    })
    .await;
    app.settle().await;
    let reminded = &app.channel().tags["reminded"];
    assert!(reminded.contains("first") && !reminded.contains("second"));
    app.finish().await;
}

/// A push can cancel a message before the app has heard of it.
#[tokio::test]
async fn a_message_cancelled_before_it_is_known_stays_cancelled() {
    let world = World::new().await;
    let app = world.launch();
    let centers = app.airship.preference_centers();
    app.create_channel().await;
    // Loads remote data if it is not there or too old.
    let listing = async || app.wait_for(centers.list()).await.unwrap();
    listing().await;
    app.click(json!({ "cancel_scheduled_actions": { "ids": "scene-on-pier" } }))
        .await;
    let scenes =
        ["pier", "dock"].map(|screen| scene_on_screen(screen, json!({ "type": "empty_view" })));
    let messages = json!({ "in_app_messages": scenes });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    app.clock.advance(Duration::from_secs(6 * 60));
    listing().await;
    for screen in ["pier", "dock"] {
        app.wait_for(app.airship.track_screen(screen))
            .await
            .unwrap();
    }
    let display = app.next_display().await;
    assert_eq!(display.message.details.id, "scene-on-dock");
    display.close(DisplayOutcome::Finished);
    assert!(!app.has_display().await);
    app.finish().await;
}

#[tokio::test]
async fn a_scene_can_be_a_landing_page() {
    let app = App::registered().await;
    let packed = packed_layout(json!({ "type": "empty_view" }));
    app.click(json!({ "scene_action": { "dsl": packed } }))
        .await;
    let display = app.next_display().await;
    let id = display.message.details.id.clone();
    display.message.reporter.displayed();
    display.close(DisplayOutcome::Finished);
    let usage = app
        .until("metered usage", || app.server.metered_usage().pop())
        .await;
    assert_eq!(usage["entity_id"], json!(id));
    assert_eq!(usage["product"], "scene_page");
    app.finish().await;
}

#[tokio::test]
async fn a_landing_page_does_not_need_remote_data() {
    let world = World::new().await;
    world.server.fail_next("/api/remote-data", 1000, 503);
    let app = world.launch();
    app.create_channel().await;
    let packed = packed_layout(json!({ "type": "empty_view" }));
    app.click(json!({ "scene_action": { "dsl": packed } }))
        .await;
    app.next_display().await.close(DisplayOutcome::Finished);
}

/// The router of an app that lives below `https://tidewater.example/app`.
fn router(went: Arc<parking_lot::Mutex<Vec<String>>>) -> Arc<dyn airship::NavigationHandler> {
    let base = "https://tidewater.example/app".parse().unwrap();
    Arc::new(airship::RouterNavigation::new(base, move |path: String| {
        let went = went.clone();
        async move {
            // A router that asks its guards before it answers.
            tokio::time::sleep(Duration::from_millis(5)).await;
            if path.starts_with("/gone") {
                return Err("no such page");
            }
            went.lock().push(path);
            Ok(())
        }
    }))
}

#[tokio::test]
async fn a_router_gets_the_paths_below_its_base_and_the_sdk_waits_for_it() {
    let app = App::registered().await;
    let went = Arc::default();
    app.airship
        .set_navigation_handler(Some(router(Arc::clone(&went))));
    app.click(
        json!({ "open_external_url_action": "https://tidewater.example/app/deals?id=1#top" }),
    )
    .await;
    assert_eq!(*went.lock(), ["/deals?id=1#top"]);
    app.click(json!({ "deep_link_action": "https://tidewater.example/elsewhere" }))
        .await;
    assert_eq!(went.lock().len(), 1);
    assert_eq!(
        app.host.did(),
        ["opened https://tidewater.example/elsewhere"]
    );
    app.finish().await;
}

#[tokio::test]
async fn a_path_the_router_refuses_is_opened_by_the_sdk() {
    let app = App::registered().await;
    let went = Arc::default();
    app.airship
        .set_navigation_handler(Some(router(Arc::clone(&went))));
    app.click(json!({ "open_external_url_action": "https://tidewater.example/app/gone?id=1" }))
        .await;
    assert!(went.lock().is_empty());
    assert_eq!(
        app.host.did(),
        ["opened https://tidewater.example/app/gone?id=1"]
    );
    app.finish().await;
}

#[tokio::test]
async fn a_relative_url_starts_from_the_address_of_the_app() {
    let app = App::registered().await;
    let page = "https://tidewater.example/app/home".parse().unwrap();
    app.airship.set_url(&page);
    app.click(json!({ "open_external_url_action": "deals?id=1" }))
        .await;
    assert_eq!(
        app.host.did(),
        ["opened https://tidewater.example/app/deals?id=1"]
    );
    app.finish().await;
}

#[tokio::test]
async fn a_relative_url_that_the_router_leaves_is_opened_from_its_base() {
    let app = App::registered().await;
    let went = Arc::default();
    app.airship
        .set_navigation_handler(Some(router(Arc::clone(&went))));
    for refused_or_outside in ["/app/gone?id=1", "/elsewhere"] {
        app.click(json!({ "open_external_url_action": refused_or_outside }))
            .await;
    }
    assert!(went.lock().is_empty());
    assert_eq!(
        app.host.did(),
        [
            "opened https://tidewater.example/app/gone?id=1",
            "opened https://tidewater.example/elsewhere"
        ]
    );
    app.finish().await;
}
