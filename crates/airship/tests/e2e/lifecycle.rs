//! Starting, stopping and starting again.

use std::{sync::Arc, time::Duration};

use airship::{
    Action, ActionContext, ActionOutcome, Airship, Config, Credential, CustomEvent, Error,
    Resolution, Result, Site,
};
use airship_core::Method;
use airship_mock_server::MockServer;
use async_trait::async_trait;
use futures::{FutureExt, executor::block_on};
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::support::{App, World, assert_no_violations};

#[tokio::test]
async fn the_first_start_registers_a_channel_and_the_second_finds_it() {
    let world = World::new().await;
    let first = world.launch();
    first.airship.start();
    first.wait_for(first.airship.ready()).await.unwrap();
    let id = first.create_channel().await;
    assert_eq!(first.create_channel().await, id);
    assert_eq!(first.channel().registration["opt_in"], false);
    first.finish().await;

    let second = world.launch();
    assert_eq!(
        second.airship.channel().id().unwrap().as_str(),
        id,
        "known before any request"
    );
    assert_eq!(second.create_channel().await, id);
    assert_eq!(world.server.channels().len(), 1);
    second.finish().await;
}

#[tokio::test]
async fn an_app_started_offline_catches_up_once_it_is_online() {
    let world = World::new().await;
    world.network.disconnect();
    let app = world.launch_with(|config| config.custom_events_wait_for_channel(true));
    let ready = app.airship.ready().now_or_never();
    assert_eq!(ready, Some(Ok(())), "nothing waits for the network");

    let failure = app.wait_for(app.airship.create()).await;
    assert!(matches!(failure, Err(Error::Network(_))), "{failure:?}");
    app.airship
        .channel()
        .edit_tags()
        .add("device", ["offline"])
        .apply()
        .unwrap();
    app.airship.contact().identify("ada").await.unwrap();
    app.wait_for(app.airship.analytics().track(CustomEvent::new("boarded")))
        .await
        .unwrap();
    app.settle().await;
    assert_eq!(world.server.requests(), []);

    world.network.connect();
    app.clock.advance(Duration::from_secs(120));
    app.wait_for(app.airship.channel().wait_for_id())
        .await
        .unwrap();
    app.until_events("enhanced_custom_event", 1).await;
    app.until_true("contact and tags", || {
        let is_ada = app
            .contact()
            .is_some_and(|it| it.named_user_id.as_deref() == Some("ada"));
        is_ada && app.channel().tags.contains_key("device")
    })
    .await;
    app.finish().await;
}

#[tokio::test]
async fn shutting_down_sends_what_is_queued() {
    let app = App::registered().await;
    let event = CustomEvent::new("last_words");
    app.wait_for(app.airship.analytics().track(event))
        .await
        .unwrap();
    let server = app.server.clone();
    app.finish().await;
    assert_eq!(server.events_of_type("enhanced_custom_event").len(), 1);
}

/// The login that failed offline goes through during the shutdown, and its events after it.
#[tokio::test]
async fn a_shutdown_back_online_sends_the_events_of_the_new_user() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    app.settle().await;
    world.network.disconnect();
    let failure = app.wait_for(app.airship.contact().identify("ada")).await;
    assert!(failure.is_err());
    app.wait_for(app.airship.analytics().track(CustomEvent::new("boarded")))
        .await
        .unwrap();
    app.settle().await;

    world.network.connect();
    let quitting = app.airship.clone().shutdown(Duration::from_secs(30));
    app.wait_for(quitting).await.unwrap();
    let named = app.contact().and_then(|it| it.named_user_id.clone());
    assert_eq!(named.as_deref(), Some("ada"));
    let sent = world.server.events_of_type("enhanced_custom_event");
    assert_eq!(sent.len(), 1);
}

struct Quiet;

#[async_trait]
impl Action for Quiet {
    async fn run(&self, _value: &Value, _context: &ActionContext) -> Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn nothing_reacts_after_a_shutdown() {
    let app = App::registered().await;
    app.airship.actions().register("quiet", Arc::new(Quiet));
    let kept = app.airship.clone();
    kept.shutdown(Duration::ZERO).now_or_never();
    app.airship.start();
    let actions = json!({ "quiet": 1 }).as_object().unwrap().clone();
    let outcomes = app
        .airship
        .actions()
        .run(&actions, ActionContext::passive())
        .await;
    assert_eq!(outcomes, [("quiet".into(), ActionOutcome::Unknown)]);
    app.finish().await;
}

#[tokio::test]
async fn dropping_the_last_handle_stops_every_task() {
    let world = World::new().await;
    let tasks = || Handle::current().metrics().num_alive_tasks();
    let before = tasks();
    let app = world.launch();
    app.create_channel().await;
    app.wait_for(app.airship.push().register()).await.unwrap();
    let weak = app.airship.downgrade();
    assert!(weak.upgrade().is_some());
    assert!(tasks() > before);

    let server = world.server.clone();
    drop((app, world));
    assert!(weak.upgrade().is_none(), "no task holds on to the SDK");
    for _ in 0..500 {
        if tasks() <= before {
            break;
        }
        // Lets idle connections close as well.
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(tasks() <= before, "{} tasks left", tasks() - before);
    assert_no_violations(&server);
}

/// The way a GUI uses it: no tokio in sight, system clock, data on disk.
#[test]
fn an_app_without_tokio_can_use_the_default_services() {
    let runtime = airship::Runtime::new().unwrap();
    let server = block_on(runtime.run(async { Ok(MockServer::start().await.unwrap()) })).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let launch = || {
        let config = Config::builder(server.app_key(), Credential::Token(server.token().into()))
            .site(Site::Custom(server.url().parse().unwrap()))
            .storage_dir(directory.path())
            .build()
            .unwrap();
        let airship = Airship::builder(config).build().unwrap();
        airship.start();
        airship
    };

    let first = launch();
    let id = block_on(first.create()).unwrap();
    block_on(first.track_screen("harbour")).unwrap();
    block_on(first.contact().identify("ada")).unwrap();
    block_on(first.contact().settled()).unwrap();
    block_on(first.shutdown(Duration::from_secs(5))).unwrap();
    let second = launch();
    assert_eq!(second.channel().id(), Some(id));
    assert_eq!(second.contact().named_user_id().unwrap().as_str(), "ada");
    assert_no_violations(&server);
}

#[tokio::test]
async fn a_shutdown_sends_what_is_waiting() {
    let app = App::registered().await;
    app.settle().await;
    let (channel, contact) = (app.airship.channel(), app.airship.contact());
    channel.edit_tags().add("trips", ["ferry"]).apply().unwrap();
    contact
        .edit_tags()
        .add("trips", ["island"])
        .apply()
        .unwrap();
    let quitting = app.airship.clone().shutdown(Duration::from_secs(60));
    app.wait_for(quitting).await.unwrap();
    assert!(app.channel().tags["trips"].contains("ferry"));
    assert!(app.contact().unwrap().tags["trips"].contains("island"));
}

#[tokio::test]
async fn a_shutdown_keeps_what_an_open_message_just_reported() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    let booked = app
        .airship
        .analytics()
        .track(CustomEvent::new("booking_confirmed"));
    app.wait_for(booked).await.unwrap();
    let reporter = app.next_display().await.message.reporter.clone();
    world.network.disconnect();
    for _ in 0..50 {
        reporter.button_tapped("add_to_trips", None);
    }
    reporter.resolved(Resolution::UserDismissed);
    let quitting = app.airship.clone().shutdown(Duration::from_secs(60));
    app.wait_for(quitting).await.unwrap_err();
    let events = world.storage.documents()["analytics_events"].to_string();
    assert_eq!(events.matches("in_app_button_tap").count(), 50);
    assert_eq!(events.matches("in_app_resolution").count(), 1);
}

#[tokio::test]
async fn a_shutdown_without_a_network_ends_in_time() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    app.settle().await;
    world.network.hold(Method::Put, "/channels/sdk/batch/");
    let edit = app.airship.channel().edit_tags().add("trips", ["ferry"]);
    edit.apply().unwrap();
    let started = app.clock_ms();
    let quitting = app.airship.clone().shutdown(Duration::from_secs(5));
    let outcome = app.wait_for(quitting).await;
    assert!(matches!(outcome, Err(Error::Timeout)), "{outcome:?}");
    assert!(app.clock_ms() - started < 60_000, "waited too long");

    world.network.release();
    let next = world.launch();
    next.until_true("the tag", || next.channel().tags.contains_key("trips"))
        .await;
    next.finish().await;
}

#[tokio::test]
async fn a_shutdown_while_offline_fails_at_once_and_keeps_what_is_queued() {
    let world = World::new().await;
    let app = world.launch();
    app.create_channel().await;
    app.settle().await;
    world.network.disconnect();
    let track = app.airship.analytics().track(CustomEvent::new("last"));
    app.wait_for(track).await.unwrap();
    let quitting = app.airship.clone().shutdown(Duration::from_secs(60));
    let outcome = app.wait_for(quitting).await;
    assert!(matches!(outcome, Err(Error::Network(_))), "{outcome:?}");

    world.network.connect();
    let next = world.launch();
    next.until_events("enhanced_custom_event", 1).await;
    next.finish().await;
}

#[tokio::test]
async fn an_app_that_is_shut_down_before_its_start_never_gets_ready() {
    let world = World::new().await;
    let app = world.app(|config| config, |builder| builder);
    let ready = tokio::spawn({
        let airship = app.airship.clone();
        async move { airship.ready().await }
    });
    let quitting = app.airship.clone().shutdown(Duration::from_secs(5));
    app.wait_for(quitting).await.unwrap();
    let waited = app.wait_for(ready).await.unwrap();
    assert!(matches!(waited, Err(Error::Shutdown)), "{waited:?}");
    let asked_late = app.wait_for(app.airship.ready()).await;
    assert!(matches!(asked_late, Err(Error::Shutdown)), "{asked_late:?}");
}
