//! Push from the opt-in to the click.

use std::{sync::Arc, time::Duration};

use airship::{
    ActionContext, Airship, Config, ConnectionState, Credential, CustomEvent, Error, EventStream,
    Feature, MemoryStorage, NotificationDefaults, Permission, PermissionStatus, PushEvent,
    PushMessage, Result, Site, Storage,
};
use airship_core::{Method, testing::TEST_EPOCH_MS};
use futures::FutureExt;
use serde_json::{Value, json};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::watch,
};
use url::Url;

use crate::support::{App, FakePermission, World, field, packed_layout};

impl App {
    async fn subscribed(self) -> (Self, EventStream<PushEvent>) {
        let events = self.airship.push().events();
        self.wait_for(self.airship.push().register()).await.unwrap();
        self.until_opted_in(true).await;
        (self, events)
    }

    async fn until_opted_in(&self, expected: bool) {
        self.until_true("change of the opt-in", || {
            self.channel().registration["opt_in"] == expected
        })
        .await;
    }

    async fn push(&self, payload: Value) {
        let id = self.airship.channel().id().unwrap();
        self.server.send_push(id.as_str(), payload).await.unwrap();
    }

    fn clicks(&self) -> Vec<Value> {
        let events = self.server.web_events().into_iter();
        events.filter(|it| it["event_type"] == "click").collect()
    }
}

async fn shown(app: &App, events: &mut EventStream<PushEvent>) -> Arc<PushMessage> {
    match app.wait_for(events.recv()).await {
        Some(PushEvent::Show(push)) => push,
        other => panic!("expected a notification, got {other:?}"),
    }
}

fn opt_out(app: &App) -> impl Future<Output = Result<()>> + Send + use<> {
    let push = app.airship.push().clone();
    async move { push.opt_out().await }
}

/// The line between an app and its push service. A test can cut it and mend it.
struct Line {
    server: Url,
    is_up: watch::Sender<bool>,
}

impl Line {
    async fn to(world: &World) -> Self {
        let mut server: Url = world.server.push_url().parse().unwrap();
        let far_end = format!("{}:{}", server.host_str().unwrap(), server.port().unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        server.set_port(Some(port)).unwrap();
        let is_up = watch::Sender::new(true);
        tokio::spawn(carry(listener, far_end, is_up.subscribe()));
        Self { server, is_up }
    }

    fn cut(&self) {
        self.is_up.send_replace(false);
    }

    fn mend(&self) {
        self.is_up.send_replace(true);
    }

    /// An app that reaches its push service over this line.
    fn launch(&self, world: &World) -> App {
        let server = self.server.clone();
        let app = world.app(|config| config, |builder| builder.push_server(server));
        app.airship.start();
        app.airship.foreground();
        app
    }
}

async fn carry(listener: TcpListener, far_end: String, is_up: watch::Receiver<bool>) {
    while let Ok((mut near, _)) = listener.accept().await {
        let (far_end, mut is_up) = (far_end.clone(), is_up.clone());
        tokio::spawn(async move {
            if !*is_up.borrow_and_update() {
                return;
            }
            let Ok(mut far) = TcpStream::connect(far_end).await else {
                return;
            };
            tokio::select! {
                _ = copy_bidirectional(&mut near, &mut far) => {}
                _ = is_up.wait_for(|is_up| !is_up) => {}
            }
        });
    }
}

#[tokio::test]
async fn an_encrypted_push_becomes_a_notification_with_the_apps_defaults() {
    let world = World::new().await;
    let app = world.launch_with(|config| {
        config.notification_defaults(NotificationDefaults {
            title: Some("Tidewater".into()),
            icon: Some("https://tidewater.example/icon.png".into()),
            action_url: Some("https://tidewater.example/".into()),
        })
    });
    app.create_channel().await;
    let (app, mut events) = app.subscribed().await;
    let subscription = &app.channel().registration["web"]["subscription"];
    assert!(subscription["p256dh"].is_string() && subscription["auth"].is_string());

    app.push(json!({ "send_id": "silent" })).await;
    let past = TEST_EPOCH_MS / 1000 - 60;
    app.push(json!({ "send_id": "late", "body": "Too late", "expiry": past }))
        .await;
    app.push(json!({ "send_id": "a", "body": "The 9:40 is boarding" }))
        .await;
    let push = shown(&app, &mut events).await;
    assert_eq!(push.push_id, "a", "the others are not for the user");
    assert_eq!(push.alert.as_deref(), Some("The 9:40 is boarding"));
    assert_eq!(push.title.as_deref(), Some("Tidewater"));
    app.finish().await;
}

#[tokio::test]
async fn a_notification_is_taken_down_when_it_expires() {
    let app = App::registered().await;
    let (app, mut events) = app.subscribed().await;
    let soon = app.clock_ms() / 1000 + 30;
    app.push(json!({ "send_id": "b", "body": "Last call", "expiry": soon }))
        .await;
    shown(&app, &mut events).await;
    app.clock.advance(Duration::from_secs(31));
    let push_id = "b".to_owned();
    let event = app.wait_for(events.recv()).await;
    assert_eq!(event, Some(PushEvent::Close { push_id }));
    app.finish().await;
}

#[tokio::test]
async fn notifications_are_taken_down_when_push_is_switched_off() {
    let (app, mut events) = App::registered().await.subscribed().await;
    app.push(json!({ "send_id": "c", "body": "The 9:40 is boarding" }))
        .await;
    shown(&app, &mut events).await;
    app.airship.privacy().disable([Feature::Push]).unwrap();
    let push_id = "c".to_owned();
    let event = app.wait_for(events.recv()).await;
    assert_eq!(event, Some(PushEvent::Close { push_id }));
    app.finish().await;
}

#[tokio::test]
async fn a_click_changes_the_audience_is_reported_and_leads_somewhere() {
    let (app, mut events) = App::registered().await.subscribed().await;
    let scene = json!({ "type": "empty_view" });
    app.push(json!({
        "send_id": "send-1",
        "body": "Fares from $19",
        "action": {
            "^u": "https://tidewater.example/deals",
            "^+t": ["clicked"],
            "^t": [{ "type": "contact", "action": "add", "group": "loyalty", "tags": ["gold"] }],
            "^sl": [{ "type": "channel", "action": "subscribe", "list": "sailing_delays" }],
            "^+e": { "name": "deal_opened", "value": 19 },
            "^sc": { "dsl": packed_layout(scene), "reporting_context": { "campaign": "deals" } },
        },
    }))
    .await;
    let push = shown(&app, &mut events).await;
    app.wait_for(app.airship.push().notification_clicked(&push))
        .await;
    let push_id = "send-1".to_owned();
    let event = app.wait_for(events.recv()).await;
    assert_eq!(event, Some(PushEvent::Close { push_id }));
    assert_eq!(app.host.did(), ["opened https://tidewater.example/deals"]);

    let display = app.next_display().await;
    assert_eq!(display.message.details.id, "send-1");
    display.open_scene();
    let displays = app.until_events("in_app_display", 1).await;
    let campaign = "/data/context/reporting_context/campaign";
    assert_eq!(field(&displays, campaign), ["deals"]);

    let click = app.until("the click", || app.clicks().pop()).await;
    assert_eq!(click["send_id"], "send-1");
    assert_eq!(app.clicks().len(), 1);
    let tracked = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&tracked, "/data/event_name"), ["deal_opened"]);
    app.until_true("the audience changes", || {
        let (channel, contact) = (app.channel(), app.contact().unwrap());
        let has = |tags: Option<&std::collections::BTreeSet<String>>, tag: &str| {
            tags.is_some_and(|tags| tags.contains(tag))
        };
        has(channel.tags.get("device"), "clicked")
            && has(contact.tags.get("loyalty"), "gold")
            && channel.subscription_lists.contains("sailing_delays")
    })
    .await;
    app.finish().await;
}

#[tokio::test]
async fn a_click_while_analytics_are_off_is_never_reported() {
    let (app, mut events) = App::registered().await.subscribed().await;
    app.push(json!({
        "send_id": "send-1",
        "body": "Fares from $19",
        "action": { "^+e": { "name": "deal_opened" } },
    }))
    .await;
    let push = shown(&app, &mut events).await;
    let analytics = app.airship.analytics();
    analytics.set_enabled(false).unwrap();
    let steps = app.airship.push().notification_clicked(&push);
    // The steps after the click must not see this.
    analytics.set_enabled(true).unwrap();
    app.wait_for(steps).await;
    let later = CustomEvent::new("later");
    app.wait_for(analytics.track(later)).await.unwrap();

    let tracked = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&tracked, "/data/event_name"), ["later"]);
    assert!(app.clicks().is_empty());
    app.finish().await;
}

#[tokio::test]
async fn a_button_has_its_own_actions_and_click() {
    let (app, mut events) = App::registered().await.subscribed().await;
    app.push(json!({
        "send_id": "send-2",
        "body": "Your ferry is late",
        "action": { "^u": "https://tidewater.example/", "^+t": ["body"] },
        "buttons": [{
            "id": "rebook",
            "label": "Rebook",
            "actions": {
                "open": { "type": "url", "content": "https://tidewater.example/rebook" },
                "add_tag": "rebooked",
            },
        }],
    }))
    .await;
    let push = shown(&app, &mut events).await;
    let clicked = app
        .airship
        .push()
        .notification_button_clicked(&push, "rebook");
    app.wait_for(clicked).await;
    assert_eq!(app.host.did(), ["opened https://tidewater.example/rebook"]);
    app.until_true("the button's tag", || {
        let tags = app.channel().tags;
        let device = tags.get("device");
        device.is_some_and(|it| it.contains("rebooked") && !it.contains("body"))
    })
    .await;
    let clicks = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&clicks, "/data/event_name"), ["button--rebook"]);
    assert_eq!(field(&clicks, "/data/conversion_metadata"), ["send-2"]);
    assert!(app.clicks().is_empty(), "the body was not clicked");
    app.finish().await;
}

#[tokio::test]
async fn the_opt_in_follows_the_permission_and_the_feature() {
    let app = App::registered().await;
    let user = Arc::new(FakePermission::answered_with(PermissionStatus::Denied));
    let permissions = app.airship.permissions();
    permissions.set_delegate(Permission::DisplayNotifications, user.clone());
    let refused = app.wait_for(app.airship.push().register()).await;
    assert_eq!(refused, Err(Error::UserDeniedPermission));
    assert!(!app.airship.push().is_opted_in());

    user.change_to(PermissionStatus::Granted);
    let (app, _events) = app.subscribed().await;
    let address = app.channel().registration["push_address"].clone();

    user.change_to(PermissionStatus::Denied);
    app.airship.foreground();
    app.until_opted_in(false).await;
    user.change_to(PermissionStatus::Granted);
    app.airship.foreground();
    app.until_opted_in(true).await;

    let privacy = app.airship.privacy();
    privacy.disable([Feature::Push]).unwrap();
    app.until_opted_in(false).await;
    let off = app.wait_for(app.airship.push().register()).await;
    assert_eq!(off, Err(Error::FeatureDisabled(Feature::Push)));
    privacy.enable([Feature::Push]).unwrap();
    app.until_opted_in(true).await;
    assert_eq!(app.channel().registration["push_address"], address);

    app.wait_for(app.airship.push().opt_out()).await.unwrap();
    app.until_opted_in(false).await;
    app.finish().await;
}

#[tokio::test]
async fn the_notification_permission_is_told_the_way_a_browser_tells_it() {
    use airship::NotificationPermission::{Denied, Granted, Prompt};
    let app = App::registered().await;
    let push = app.airship.push();
    assert!(push.is_supported(), "the SDK was given a push service");
    let permission = app.wait_for(push.notification_permission()).await;
    assert_eq!(permission, None, "nothing on this host grants or denies");

    let user = Arc::new(FakePermission::answered_with(PermissionStatus::Granted));
    let permissions = app.airship.permissions();
    permissions.set_delegate(Permission::DisplayNotifications, user.clone());
    let told = [
        (PermissionStatus::NotDetermined, Some(Prompt)),
        (PermissionStatus::Denied, Some(Denied)),
        (PermissionStatus::Granted, Some(Granted)),
        (PermissionStatus::NotSupported, None),
    ];
    for (status, expected) in told {
        user.change_to(status);
        let permission = app.wait_for(push.notification_permission()).await;
        assert_eq!(permission, expected, "while the host says {status:?}");
    }
    assert_eq!(
        serde_json::json!([Granted, Denied, Prompt]).to_string(),
        r#"["granted","denied","prompt"]"#
    );
    app.finish().await;
}

#[tokio::test]
async fn a_restart_keeps_the_subscription() {
    let world = World::new().await;
    let first = world.launch();
    assert!(first.airship.can_register().await);
    let id = first.wait_for(first.airship.register()).await.unwrap();
    first.until_opted_in(true).await;
    first.finish().await;

    let second = world.launch();
    let mut events = second.airship.push().events();
    assert!(second.airship.push().is_opted_in());
    assert_eq!(second.airship.channel().id(), Some(id));
    let mut connection = second.airship.push().connection().unwrap();
    let connected = connection.wait_for(|it| *it == airship::ConnectionState::Connected);
    second.wait_for(connected).await.unwrap();
    second.push(json!({ "body": "Good morning" })).await;
    let push = shown(&second, &mut events).await;
    assert_eq!(push.alert.as_deref(), Some("Good morning"));
    second.finish().await;
}

#[tokio::test]
async fn without_a_push_service_there_is_no_push() {
    let world = World::new().await;
    let airship = Airship::builder_with(world.core(|config| config))
        .build()
        .unwrap();
    airship.start();
    assert!(!airship.push().is_supported());
    let refused = airship.push().register().await;
    assert!(
        matches!(refused, Err(Error::InvalidConfiguration(_))),
        "{refused:?}"
    );
    crate::support::assert_no_violations(&world.server);
}

#[tokio::test]
async fn without_a_vapid_key_there_is_no_push() {
    let world = World::new().await;
    let app = world.launch_with(|_| {
        let credential = Credential::Token(world.server.token().into());
        let site = Site::Custom(world.server.url().parse().unwrap());
        Config::builder(world.server.app_key(), credential).site(site)
    });
    assert!(!app.airship.push().is_supported());
    let refused = app.wait_for(app.airship.push().register()).await;
    assert!(
        matches!(refused, Err(Error::InvalidConfiguration(_))),
        "{refused:?}"
    );
    app.finish().await;
}

#[tokio::test]
async fn an_opt_out_shows_at_once() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, _events) = app.subscribed().await;
    let told = app.airship.push().opt_out();
    assert!(!app.airship.push().is_opted_in());
    app.wait_for(told).await.unwrap();
    app.finish().await;
}

/// The web resolves true or false. Here an error says why the server does not know yet.
#[tokio::test]
async fn an_opt_out_tells_whether_the_server_knows_and_only_register_ends_it() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, _events) = app.subscribed().await;
    app.settle().await;

    world.network.disconnect();
    let unheard = app.wait_for(app.airship.push().opt_out()).await;
    assert!(unheard.is_err(), "{unheard:?}");
    assert!(!app.airship.push().is_opted_in(), "the choice stands");
    world.network.connect();
    app.until_opted_in(false).await;
    assert_eq!(app.wait_for(app.airship.push().opt_out()).await, Ok(()));

    app.airship.foreground();
    app.settle().await;
    assert!(!app.airship.push().is_opted_in());
    assert_eq!(app.channel().registration["opt_in"], false);
    app.wait_for(app.airship.register()).await.unwrap();
    app.until_opted_in(true).await;
    app.finish().await;
}

#[tokio::test]
async fn an_opt_out_stands_when_the_app_comes_forward_meanwhile() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, _events) = app.subscribed().await;
    app.settle().await;
    world.network.hold(Method::Put, "/web-channels/");
    let opt_out = tokio::spawn(opt_out(&app));
    app.until_true("a held request", || world.network.is_holding())
        .await;
    app.airship.foreground();
    app.settle().await;
    world.network.release();
    app.wait_for(opt_out).await.unwrap().unwrap();
    app.settle().await;
    assert!(!app.airship.push().is_opted_in());
    assert_eq!(app.channel().registration["opt_in"], false);
    app.finish().await;
}

#[tokio::test]
async fn an_opt_out_outlives_an_app_that_quits_before_the_server_answers() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, _events) = app.subscribed().await;
    app.settle().await;
    world.network.hold(Method::Put, "/web-channels/");
    let opt_out = tokio::spawn(opt_out(&app));
    app.until_true("a held request", || world.network.is_holding())
        .await;
    // The request never arrives, as if the process had ended here.
    drop(opt_out);
    let storage = MemoryStorage::default();
    for (key, value) in world.storage.documents() {
        storage.set(&key, value).unwrap();
    }
    let next = World {
        server: world.server.clone(),
        clock: world.clock.clone(),
        storage,
        network: Arc::default(),
    }
    .launch();
    next.until_opted_in(false).await;
    assert!(!next.airship.push().is_opted_in());
}

#[tokio::test]
async fn a_push_sent_after_the_shutdown_waits_for_the_next_run() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, _events) = app.subscribed().await;
    let quitting = app.airship.clone().shutdown(Duration::from_secs(1));
    app.wait_for(quitting).await.unwrap();
    app.push(json!({ "send_id": "a", "body": "The 9:40 is boarding" }))
        .await;
    app.settle().await;

    let next = world.launch();
    let mut events = next.airship.push().events();
    assert_eq!(shown(&next, &mut events).await.push_id, "a");
    next.finish().await;
}

#[tokio::test]
async fn a_push_that_outwaited_its_time_is_not_shown_at_the_next_start() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, _events) = app.subscribed().await;
    let quitting = app.airship.clone().shutdown(Duration::from_secs(1));
    app.wait_for(quitting).await.unwrap();
    let soon = app.clock_ms() / 1000 + 30;
    app.push(json!({ "send_id": "late", "body": "Last call", "expiry": soon }))
        .await;
    app.push(json!({ "send_id": "a", "body": "The 9:40 is boarding" }))
        .await;
    world.clock.advance(Duration::from_secs(60));

    let next = world.launch();
    let mut events = next.airship.push().events();
    let first = shown(&next, &mut events).await;
    assert_eq!(first.push_id, "a", "the other one waited too long");
    next.finish().await;
}

#[tokio::test]
async fn a_push_that_was_shown_is_not_shown_again_at_the_next_start() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let (app, mut events) = app.subscribed().await;
    app.push(json!({ "send_id": "a", "body": "The 9:40 is boarding" }))
        .await;
    assert_eq!(shown(&app, &mut events).await.push_id, "a");
    app.finish().await;

    let next = world.launch();
    let mut events = next.airship.push().events();
    next.push(json!({ "send_id": "b", "body": "The 10:15 is boarding" }))
        .await;
    assert_eq!(shown(&next, &mut events).await.push_id, "b");
    next.finish().await;
}

#[tokio::test]
async fn a_push_sent_while_the_line_is_down_arrives_once_when_it_is_back() {
    let world = World::new().await;
    let line = Line::to(&world).await;
    let app = line.launch(&world);
    app.create_channel().await;
    let (app, mut events) = app.subscribed().await;
    let mut connection = app.airship.push().connection().unwrap();

    line.cut();
    let lost = connection.wait_for(|it| *it != ConnectionState::Connected);
    app.wait_for(lost).await.unwrap();
    app.push(json!({ "send_id": "a", "body": "The 9:40 is boarding" }))
        .await;
    app.settle().await;
    let none = events.recv().now_or_never();
    assert!(none.is_none(), "{none:?} came through a line that is down");

    line.mend();
    assert_eq!(shown(&app, &mut events).await.push_id, "a");
    app.settle().await;
    let none = events.recv().now_or_never();
    assert!(none.is_none(), "{none:?} came after the push");
    app.finish().await;
}

/// The permission was granted long ago, so only `enable_airship_usage` can bring push back.
#[tokio::test]
async fn a_prompt_can_end_an_opt_out() {
    let app = App::registered().await;
    let user = Arc::new(FakePermission::answered_with(PermissionStatus::Granted));
    user.change_to(PermissionStatus::Granted);
    let permissions = app.airship.permissions();
    permissions.set_delegate(Permission::DisplayNotifications, user);
    let (app, _events) = app.subscribed().await;
    app.wait_for(app.airship.push().opt_out()).await.unwrap();
    app.until_opted_in(false).await;
    let prompt = json!({ "prompt_permission_action": {
        "permission": "display_notifications",
        "enable_airship_usage": true,
    } });
    let context = ActionContext::user_interaction();
    let run = app
        .airship
        .actions()
        .run(prompt.as_object().unwrap(), context);
    app.wait_for(run).await;
    app.until_opted_in(true).await;
    app.finish().await;
}
