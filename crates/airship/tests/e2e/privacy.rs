//! What stops when the user or Airship turns a feature off, and comes back afterwards.

use std::{sync::Arc, time::Duration};

use airship::{ActionContext, Airship, CustomEvent, Error, Feature, MemoryStorage, Storage};
use serde_json::{Value, json};

use crate::support::{App, World, packed_layout};

#[tokio::test]
async fn an_app_that_starts_with_everything_off_stays_silent_until_it_is_allowed() {
    let world = World::new().await;
    let app = world.app(|config| config, |builder| builder);
    app.airship.privacy().disable(Feature::ALL).unwrap();
    app.airship.start();
    app.airship.foreground();
    app.settle().await;
    assert_eq!(app.server.requests(), []);

    app.airship.privacy().enable(Feature::ALL).unwrap();
    app.create_channel().await;
    let track = app.airship.analytics().track(CustomEvent::new("back"));
    app.wait_for(track).await.unwrap();
    app.until_events("enhanced_custom_event", 1).await;
    app.finish().await;
}

#[tokio::test]
async fn an_event_made_while_contacts_were_off_is_not_tied_to_a_later_user() {
    let world = World::new().await;
    let app = world.launch_with(|config| config.custom_events_wait_for_channel(true));
    let privacy = app.airship.privacy();
    privacy.disable([Feature::Contacts]).unwrap();
    app.wait_for(app.airship.analytics().track(CustomEvent::new("private")))
        .await
        .unwrap();
    app.settle().await;
    privacy.enable([Feature::Contacts]).unwrap();
    app.airship.contact().identify("ada").await.unwrap();
    app.create_channel().await;
    app.until_events("enhanced_custom_event", 1).await;
    let ada = app.airship.contact().id().unwrap();
    let requests = app.server.requests_to("/warp9/");
    let mut private = requests
        .iter()
        .filter(|request| request.body.to_string().contains("private"))
        .peekable();
    assert!(private.peek().is_some());
    assert!(private.all(|request| request.header("x-ua-contact-id") != Some(ada.as_str())));
}

#[tokio::test]
async fn switching_off_drops_what_was_not_sent() {
    let app = App::registered().await;
    app.wait_for(app.airship.push().register()).await.unwrap();
    app.until_true("an opt-in", || app.channel().registration["opt_in"] == true)
        .await;
    app.settle().await;
    app.airship
        .channel()
        .edit_tags()
        .add("device", ["islander"])
        .apply()
        .unwrap();
    let track = |name| app.airship.analytics().track(CustomEvent::new(name));
    track("unsent").await.unwrap();
    app.airship.privacy().disable(Feature::ALL).unwrap();

    app.until_true("an opt-out", || {
        app.channel().registration["opt_in"] == false
    })
    .await;
    let error = track("refused").await;
    assert!(
        matches!(error, Err(Error::DataCollectionDisabled)),
        "{error:?}"
    );
    let flag = app.airship.feature_flags().get("quick_rebook");
    let error = app.wait_for(flag).await;
    assert!(
        matches!(error, Err(Error::DataCollectionDisabled)),
        "{error:?}"
    );
    app.settle().await;
    let before = app.server.requests().len();
    app.clock.advance(Duration::from_secs(3600));
    app.settle().await;
    assert_eq!(app.server.requests().len(), before, "still busy");

    app.airship.privacy().enable(Feature::ALL).unwrap();
    app.until_true("an opt-in", || app.channel().registration["opt_in"] == true)
        .await;
    app.wait_for(track("back")).await.unwrap();
    let events = app.until_events("enhanced_custom_event", 1).await;
    assert!(
        app.channel().tags.is_empty(),
        "a tag from before came through"
    );
    assert_eq!(events.len(), 1, "an event from before came through");
    assert_eq!(events[0]["data"]["event_name"], "back");
    app.finish().await;
}

#[tokio::test]
async fn airship_can_turn_features_off_from_afar() {
    let app = App::registered().await;
    let flags = app.airship.feature_flags();
    app.wait_for(flags.get("quick_rebook")).await.unwrap();
    app.switch_off_remotely(&[Feature::Analytics]).await;
    let error = app.airship.analytics().track(CustomEvent::new("no")).await;
    assert!(error.is_err());
    assert!(!app.airship.privacy().is_enabled(Feature::Analytics));

    app.switch_off_remotely(&[]).await;
    let track = app.airship.analytics().track(CustomEvent::new("yes"));
    app.wait_for(track).await.unwrap();
    app.until_events("enhanced_custom_event", 1).await;
    app.finish().await;
}

#[tokio::test]
async fn without_data_collection_there_is_no_channel() {
    let world = World::new().await;
    let app = world.app(|config| config, |builder| builder);
    app.airship.set_data_collection_enabled(false).unwrap();
    app.airship.start();
    app.airship.foreground();
    assert!(!app.airship.can_register().await);
    let error = app.wait_for(app.airship.create()).await;
    assert!(
        matches!(error, Err(Error::DataCollectionDisabled)),
        "{error:?}"
    );
    assert_eq!(world.server.channels().len(), 0);

    app.airship.set_data_collection_enabled(true).unwrap();
    assert!(app.airship.can_register().await);
    app.create_channel().await;
    app.finish().await;
}

#[tokio::test]
async fn before_the_user_consents_only_the_off_state_is_stored() {
    let world = World::new().await;
    let app = world.launch_with(|config| config.data_collection_opt_in(true).app_version("1.2.3"));
    app.airship.locale().set("fr-FR".parse().unwrap()).unwrap();
    app.airship.in_app().pause();
    app.settle().await;
    assert_eq!(world.server.requests(), []);
    let off = ("privacy".to_owned(), json!({ "features": [] }));
    assert_eq!(world.storage.documents(), [off].into());

    app.airship.set_data_collection_enabled(true).unwrap();
    let id = app.create_channel().await;
    app.finish().await;
    let next = world.launch_with(|config| config.data_collection_opt_in(true));
    assert_eq!(next.create_channel().await, id);
    next.finish().await;
}

#[tokio::test]
async fn a_user_who_never_consented_stays_off_when_the_app_leaves_opt_in_mode() {
    let world = World::new().await;
    let asking = world.launch_with(|config| config.data_collection_opt_in(true));
    asking.settle().await;
    asking.finish().await;

    let next = world.launch();
    next.settle().await;
    assert!(!next.airship.is_data_collection_enabled());
    assert_eq!(world.server.requests(), []);
    next.finish().await;
}

/// Actions to run the next time the user opens this screen.
fn on_screen(screen: &str) -> Value {
    json!({ "schedule_actions": {
        "id": screen,
        "triggers": [{ "type": "screen", "goal": 1, "predicate": { "value": { "equals": screen } } }],
        "actions": { "add_tags_action": { "channel": { "seen": [screen] } } },
    } })
}

impl App {
    async fn click_for(&self, actions: Value) {
        let actions = actions.as_object().unwrap();
        let context = ActionContext::user_interaction();
        self.wait_for(self.airship.actions().run(actions, context))
            .await;
    }

    /// Has Airship switch exactly these features off, and waits until the app knows.
    async fn switch_off_remotely(&self, disabled: &[Feature]) {
        let url = self.server.url();
        let names: Vec<_> = disabled.iter().map(|feature| feature.as_str()).collect();
        self.server.set_remote_data_payload(
            "app_config",
            json!({
                "airship_config": {
                    "device_api_url": url, "analytics_url": url, "metered_usage_url": url,
                },
                "disabled_features": names,
            }),
        );
        let privacy = self.airship.privacy();
        let is_done = || {
            let mut features = Feature::ALL.into_iter();
            features.all(|it| privacy.is_enabled(it) != disabled.contains(&it))
        };
        for _ in 0..20 {
            // A refresh under way when the server changed its mind counts as the latest one.
            self.airship.background();
            self.clock.advance(Duration::from_secs(6 * 60));
            self.airship.foreground();
            self.settle().await;
            if is_done() {
                return;
            }
        }
        panic!("the app never heard of {names:?}");
    }
}

#[tokio::test]
async fn schedules_of_the_device_outlast_a_remote_switch_off() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    app.click_for(on_screen("menu")).await;
    app.switch_off_remotely(&[Feature::InAppAutomation]).await;
    app.finish().await;

    let app = world.launch();
    app.switch_off_remotely(&[]).await;
    app.wait_for(app.airship.track_screen("menu"))
        .await
        .unwrap();
    app.until_true("the tag", || app.channel().tags.contains_key("seen"))
        .await;
    app.finish().await;
}

#[tokio::test]
async fn a_user_outlasts_a_remote_switch_off() {
    let app = App::registered().await;
    let contact = app.airship.contact();
    app.wait_for(contact.identify("ada")).await.unwrap();
    app.settle().await;
    app.switch_off_remotely(&[Feature::Contacts]).await;
    app.switch_off_remotely(&[]).await;
    assert_eq!(contact.named_user_id().unwrap().as_str(), "ada");
    let edit = contact.edit_tags().add("trips", ["island"]);
    edit.apply().unwrap();
    app.until_true("the tag", || {
        app.contact().unwrap().tags.contains_key("trips")
    })
    .await;
    app.finish().await;
}

/// A disk that takes a while to read the cached listing.
struct SlowDisk(MemoryStorage);

impl Storage for SlowDisk {
    fn get(&self, key: &str) -> airship::Result<Option<Value>> {
        if key == "remote_data.app" {
            std::thread::sleep(Duration::from_millis(100));
        }
        self.0.get(key)
    }

    fn set(&self, key: &str, value: Value) -> airship::Result<()> {
        self.0.set(key, value)
    }

    fn remove(&self, key: &str) -> airship::Result<()> {
        self.0.remove(key)
    }

    fn clear(&self) -> airship::Result<()> {
        self.0.clear()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_during_a_remote_switch_off_sends_nothing_about_the_contact() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    app.wait_for(app.airship.contact().identify("ada"))
        .await
        .unwrap();
    app.settle().await;
    app.switch_off_remotely(&[Feature::Contacts]).await;
    app.finish().await;

    // The token of the contact runs out, which is a reason to ask for the contact again.
    world.clock.advance(Duration::from_secs(24 * 3600));
    let identified = || {
        world
            .server
            .requests_to("/api/contacts/identify/v2_web")
            .len()
    };
    let before = identified();
    let mut core = world.core(|config| config);
    core.storage = Arc::new(SlowDisk(world.storage.clone()));
    let airship = Airship::builder_with(core).build().unwrap();
    assert!(!airship.privacy().is_enabled(Feature::Contacts));
    airship.start();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(identified(), before);
}

/// The Web SDK sends the same numbers of requests at these steps.
#[tokio::test]
async fn a_sign_out_in_steps_asks_for_each_new_contact_once() {
    let app = App::registered().await;
    app.wait_for(app.airship.contact().identify("ada"))
        .await
        .unwrap();
    app.settle().await;
    let asked = || {
        let paths = [
            "/api/contacts/identify/v2_web",
            "/api/remote-data/app/*/web/",
            "/api/remote-data-contact/web/*",
        ];
        paths.map(|path| app.server.requests_to(path).len())
    };
    let mut before = asked();
    let mut news = async || {
        app.settle().await;
        let now = asked();
        let news = [0, 1, 2].map(|kind| now[kind] - before[kind]);
        before = now;
        news
    };

    let privacy = app.airship.privacy();
    app.airship.set_data_collection_enabled(false).unwrap();
    assert_eq!(news().await, [1, 0, 0]);
    privacy.disable(Feature::ALL).unwrap();
    assert_eq!(news().await, [0, 0, 0]);
    privacy.enable([Feature::Contacts]).unwrap();
    assert_eq!(news().await, [0, 0, 0]);
    app.wait_for(app.airship.contact().reset()).await.unwrap();
    assert_eq!(news().await, [1, 1, 1]);
    privacy.disable(Feature::ALL).unwrap();
    assert_eq!(news().await, [1, 0, 0]);
    app.finish().await;
}

#[tokio::test]
async fn nothing_names_the_user_after_a_withdrawal() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    app.wait_for(app.airship.contact().identify("ada-lovelace"))
        .await
        .unwrap();
    app.settle().await;
    let flags = app.airship.feature_flags();
    app.wait_for(flags.get("loyalty_offer")).await.unwrap();
    let id = app.airship.contact().id().unwrap().to_string();
    let naming_the_user = || {
        let documents = world.storage.documents().into_iter();
        let naming = documents.filter(|(_, document)| {
            let document = document.to_string();
            document.contains(&id) || document.contains("ada-lovelace")
        });
        naming.map(|(key, _)| key).collect::<Vec<_>>()
    };
    assert!(naming_the_user().contains(&"feature_flags.deferred".to_owned()));
    app.airship.set_data_collection_enabled(false).unwrap();
    app.settle().await;
    let naming = naming_the_user();
    assert!(naming.is_empty(), "{naming:?}");
}

#[tokio::test]
async fn schedules_do_not_outlive_the_consent_to_them() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let stored = || {
        let document = world.storage.get("airship.schedules").unwrap();
        document.map_or(0, |it| it["schedules"].as_array().unwrap().len())
    };
    app.click_for(on_screen("early")).await;
    assert_eq!(stored(), 1);
    app.airship.set_data_collection_enabled(false).unwrap();
    assert_eq!(stored(), 0, "kept after the withdrawal");

    app.click_for(on_screen("late")).await;
    let page = packed_layout(json!({ "type": "empty_view" }));
    app.click_for(json!({ "scene_action": { "dsl": page } }))
        .await;
    assert_eq!(stored(), 0, "added without consent");

    app.airship.set_data_collection_enabled(true).unwrap();
    app.create_channel().await;
    for screen in ["early", "late"] {
        app.wait_for(app.airship.track_screen(screen))
            .await
            .unwrap();
    }
    assert!(!app.has_display().await);
    assert!(!app.channel().tags.contains_key("seen"));
    app.finish().await;
}

#[tokio::test]
async fn one_feature_is_enough_to_leave_opt_in_mode() {
    let world = World::new().await;
    let app = world.launch_with(|config| config.data_collection_opt_in(true));
    assert!(!app.airship.is_data_collection_enabled());
    let refused = app.wait_for(app.airship.create()).await;
    assert!(
        matches!(refused, Err(Error::DataCollectionDisabled)),
        "{refused:?}"
    );

    let privacy = app.airship.privacy();
    privacy.enable([Feature::TagsAndAttributes]).unwrap();
    assert!(app.airship.is_data_collection_enabled());
    app.create_channel().await;
    let tracked = app.airship.analytics().track(CustomEvent::new("early"));
    assert_eq!(
        app.wait_for(tracked).await.unwrap_err(),
        Error::AnalyticsDisabled
    );

    app.airship.set_data_collection_enabled(true).unwrap();
    assert_eq!(privacy.enabled(), Feature::ALL.into());
    let tracked = app.airship.analytics().track(CustomEvent::new("agreed"));
    app.wait_for(tracked).await.unwrap();
    app.until_events("enhanced_custom_event", 1).await;
    app.finish().await;
}
