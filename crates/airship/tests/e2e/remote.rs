//! Feature flags, preference centers and the remote data behind them.

use std::time::Duration;

use airship::{
    Clock, Error, PreferenceCenterState, Storage,
    preference_center::{Item, Section, Toggle},
};
use serde_json::{Value, json};

use crate::support::{App, World, field};

/// Longer than the SDK is content with the remote data it has.
const STALE: Duration = Duration::from_secs(6 * 60);

fn flag(name: &str, audience: Value) -> Value {
    json!({
        "flag_id": name,
        "created": "2025-12-01T09:00:00",
        "last_updated": "2025-12-01T09:00:00",
        "platforms": ["web"],
        "flag": {
            "name": name,
            "type": "static",
            "reporting_metadata": { "flag_id": name },
            "audience_selector": audience,
        },
    })
}

fn flags(all: &[Value]) -> Value {
    json!({ "feature_flags": all })
}

#[tokio::test]
async fn a_static_flag_is_decided_here_and_its_use_reported() {
    let app = App::registered().await;
    let flags = app.airship.feature_flags();
    let rebook = app.wait_for(flags.get("quick_rebook")).await.unwrap();
    assert!(rebook.exists && rebook.eligible);
    assert_eq!(rebook.data.as_ref().unwrap()["max_past_trips"], 5);
    let over = app.wait_for(flags.get("regatta_2025")).await.unwrap();
    assert!(!over.exists, "its time is over");
    let unknown = app.wait_for(flags.get("teleport")).await.unwrap();
    assert!(!unknown.exists && !unknown.eligible);

    app.wait_for(flags.track_interaction(&rebook))
        .await
        .unwrap();
    let events = app.until_events("feature_flag_interaction", 1).await;
    assert_eq!(field(&events, "/data/flag_name"), ["quick_rebook"]);
    assert_eq!(field(&events, "/data/eligible"), [true]);
    app.finish().await;
}

#[tokio::test]
async fn a_flag_sees_a_tag_the_server_has_not_heard_of_yet() {
    let app = App::registered().await;
    let flags = app.airship.feature_flags();
    let before = app.wait_for(flags.get("crew_tools")).await.unwrap();
    assert!(before.exists && !before.eligible);
    let tags = app.airship.channel().edit_tags();
    tags.add("device", ["crew"]).apply().unwrap();
    let after = app.wait_for(flags.get("crew_tools")).await.unwrap();
    assert!(after.eligible);
    app.finish().await;
}

#[tokio::test]
async fn a_deferred_flag_is_decided_by_the_server_and_kept_for_a_while() {
    let app = App::registered().await;
    let flags = app.airship.feature_flags();
    let offer = app.wait_for(flags.get("loyalty_offer")).await.unwrap();
    assert!(offer.eligible);
    assert_eq!(offer.data.unwrap()["points"], 250);

    let answer = json!({ "is_eligible": false, "reporting_metadata": {} });
    app.server.set_deferred_flag("loyalty_offer", answer);
    let kept = flags.get("loyalty_offer").await.unwrap();
    assert!(kept.eligible, "asked again too early");
    app.clock.advance(Duration::from_secs(61));
    let fresh = app.wait_for(flags.get("loyalty_offer")).await.unwrap();
    assert!(!fresh.eligible);

    let asked = app.server.requests_to("/deferred/flags/loyalty_offer");
    let channel = &asked[0].body["channel_id"];
    assert_eq!((asked.len(), channel), (2, &json!(app.channel().id)));
    app.finish().await;
}

#[tokio::test]
async fn remote_data_is_looked_at_again_when_the_app_comes_forward() {
    let app = App::registered().await;
    let get = || app.airship.feature_flags().get("night_boat");
    assert!(!app.wait_for(get()).await.unwrap().exists);
    let night_boat = flags(&[flag("night_boat", json!({}))]);
    app.server
        .set_remote_data_payload("feature_flags", night_boat);
    app.airship.background();
    app.clock.advance(STALE);
    app.airship.foreground();
    assert!(app.wait_for(get()).await.unwrap().eligible);
    app.finish().await;
}

#[tokio::test]
async fn a_change_of_contact_brings_the_remote_data_of_the_new_one() {
    let world = World::new().await;
    world.server.add_contact("contact-of-ada", Some("ada"));
    let payload = json!({
        "type": "feature_flags",
        "timestamp": "2025-12-01T09:00:00",
        "data": flags(&[flag("captains_table", json!({}))]),
    });
    world
        .server
        .set_contact_remote_data("contact-of-ada", vec![payload]);
    let app = world.launch();
    app.create_channel().await;
    let get = || app.airship.feature_flags().get("captains_table");
    assert!(!app.wait_for(get()).await.unwrap().exists);

    let contact = app.airship.contact();
    app.wait_for(contact.identify("ada")).await.unwrap();
    app.wait_for(contact.settled()).await.unwrap();
    assert!(app.wait_for(get()).await.unwrap().eligible);

    app.wait_for(contact.reset()).await.unwrap();
    app.wait_for(contact.settled()).await.unwrap();
    assert!(!app.wait_for(get()).await.unwrap().exists);
    app.finish().await;
}

/// An app that knows its user and asks for consent before it has a channel.
#[tokio::test]
async fn a_flag_for_the_contact_is_there_right_after_the_channel() {
    let world = World::new().await;
    world.server.add_contact("contact-of-ada", Some("ada"));
    let payload = json!({
        "type": "feature_flags",
        "timestamp": "2025-12-01T09:00:00",
        "data": flags(&[flag("captains_table", json!({}))]),
    });
    world
        .server
        .set_contact_remote_data("contact-of-ada", vec![payload]);
    let app = world.launch();
    app.settle().await;
    app.airship.contact().identify("ada").await.unwrap();
    app.create_channel().await;
    let asked = app.airship.feature_flags().get("captains_table");
    assert!(app.wait_for(asked).await.unwrap().exists);
    app.finish().await;
}

/// The server hears of the change later, so the listing of the user before is still there.
#[tokio::test]
async fn a_flag_for_one_user_is_offline_there_for_nobody_else() {
    for (next, is_there) in [(Some("ada"), true), (Some("bob"), false), (None, false)] {
        let world = World::new().await;
        world.server.add_contact("contact-of-ada", Some("ada"));
        let payload = json!({
            "type": "feature_flags",
            "timestamp": "2025-12-01T09:00:00",
            "data": flags(&[flag("captains_table", json!({}))]),
        });
        world
            .server
            .set_contact_remote_data("contact-of-ada", vec![payload]);
        let app = world.launch();
        app.create_channel().await;
        let contact = app.airship.contact();
        app.wait_for(contact.identify("ada")).await.unwrap();
        app.wait_for(contact.settled()).await.unwrap();
        let get = || app.airship.feature_flags().get("captains_table");
        assert!(app.wait_for(get()).await.unwrap().exists);

        world.network.disconnect();
        app.clock.advance(Duration::from_secs(31 * 24 * 60 * 60));
        let change = async {
            match next {
                Some(user) => contact.identify(user).await,
                None => contact.reset().await,
            }
        };
        let _ = tokio::time::timeout(Duration::from_millis(300), change).await;
        assert_eq!(
            app.wait_for(get()).await.unwrap().exists,
            is_there,
            "{next:?}"
        );
    }
}

#[tokio::test]
async fn flags_and_preference_centers_need_a_channel() {
    let app = World::new().await.launch();
    app.settle().await;
    let start = app.clock.now_ms();
    let centers = app.airship.preference_centers();
    let center = app.wait_for(centers.open("tidewater_preferences")).await;
    assert_eq!(center.err(), Some(Error::MissingChannel));
    let flags = app.airship.feature_flags();
    let flag = app.wait_for(flags.get("quick_rebook")).await;
    assert_eq!(flag, Err(Error::MissingChannel));
    let waited = app.clock.now_ms() - start;
    assert!(waited < 1_000, "{waited} ms");
    assert!(app.server.requests().is_empty());

    app.create_channel().await;
    let center = app.wait_for(centers.open("tidewater_preferences")).await;
    assert!(center.unwrap().is_some());
    let flag = app.wait_for(flags.get("quick_rebook")).await;
    assert!(flag.unwrap().exists);
    app.finish().await;
}

#[tokio::test]
async fn each_listing_is_asked_for_once_per_contact_and_not_at_an_early_restart() {
    let world = World::new().await;
    let asked = || {
        let paths = [
            "/api/remote-data/app/*/web/",
            "/api/remote-data-contact/web/*",
        ];
        paths.map(|path| world.server.requests_to(path).len())
    };
    let app = world.launch();
    app.create_channel().await;
    app.settle().await;
    // The anonymous contact becomes Ada's and keeps its id.
    for (user, listings) in [("ada", [1, 1]), ("ben", [2, 2])] {
        let contact = app.airship.contact();
        app.wait_for(contact.identify(user)).await.unwrap();
        app.settle().await;
        assert_eq!(asked(), listings, "{user}");
    }
    app.finish().await;

    let app = world.launch();
    app.create_channel().await;
    app.settle().await;
    assert_eq!(asked(), [2, 2]);
    world.clock.advance(STALE);
    app.airship.foreground();
    app.settle().await;
    assert_eq!(asked(), [3, 3]);
    app.finish().await;
}

fn items(center: &PreferenceCenterState) -> Vec<Item> {
    let sections = center.visible_sections().into_iter();
    let items = sections.filter_map(|section| match section {
        Section::Items(section) => Some(section.items),
        Section::LabeledSectionBreak(_) => None,
    });
    items.flatten().collect()
}

#[tokio::test]
async fn the_toggles_of_a_preference_center_arrive_as_subscriptions() {
    let app = App::registered().await;
    let centers = app.airship.preference_centers();
    let open = || async {
        let center = centers.open("tidewater_preferences").await;
        center.unwrap().unwrap()
    };
    assert!(centers.open("unknown").await.unwrap().is_none());
    let mut center = app.wait_for(open()).await;
    assert!(
        matches!(&items(&center)[0], Item::Alert(_)),
        "notifications are off, so the note about them shows"
    );

    let delays = Toggle::Channel {
        list_id: "sailing_delays".into(),
    };
    let fares = items(&center)
        .iter()
        .filter_map(Toggle::of_item)
        .find(|toggle| matches!(toggle, Toggle::Contact { list_id, .. } if list_id == "fare_deals"))
        .unwrap();
    assert!(!center.is_on(&delays) && !center.is_on(&fares));
    let mut edits = center.set(&delays, true);
    edits.extend(center.set(&fares, true));
    centers.save(&edits).unwrap();

    let reopened = app.wait_for(open()).await;
    assert!(reopened.is_on(&delays) && reopened.is_on(&fares));
    app.until_true("subscriptions", || {
        let is_on_channel = app.channel().subscription_lists.contains("sailing_delays");
        let contact = app.contact().unwrap();
        let scopes = contact.subscription_lists.get("fare_deals");
        is_on_channel && scopes.is_some_and(|it| it.contains("web") && it.contains("app"))
    })
    .await;

    centers.save(&center.set(&delays, false)).unwrap();
    app.until_true("unsubscription", || {
        app.channel().subscription_lists.is_empty()
    })
    .await;
    app.finish().await;
}

/// The name of a contact has a lifetime, so an app that starts offline names its user again.
#[tokio::test]
async fn the_listing_of_a_user_who_is_named_again_outlives_an_offline_restart() {
    for (named_again, is_kept) in [("user-1", true), ("user-2", false)] {
        let world = World::new().await;
        world
            .server
            .set_remote_data_payload("app_config", json!({ "fetch_contact_remote_data": true }));
        let app = world.launch();
        app.create_channel().await;
        app.wait_for(app.airship.contact().identify("user-1"))
            .await
            .unwrap();
        let has_listing = || world.storage.get("remote_data.contact").unwrap().is_some();
        app.until_true("the listing of the contact", has_listing)
            .await;

        world.network.disconnect();
        app.clock.advance(Duration::from_secs(31 * 24 * 60 * 60));
        let contact = app.airship.contact();
        let identify = contact.identify(named_again);
        let _ = tokio::time::timeout(Duration::from_millis(300), identify).await;
        drop(app);

        let _app = world.app(|config| config, |builder| builder);
        assert_eq!(has_listing(), is_kept, "{named_again}");
    }
}
