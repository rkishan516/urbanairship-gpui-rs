//! Registration: when it is sent, what it says and what happens when it fails.

#![allow(clippy::unwrap_used)]

mod support;

use std::{sync::Arc, time::Duration};

use airship_core::{
    ChannelId, Error, Feature, Permission, PermissionDelegate, PermissionStatus,
    seams::Identity,
    testing::{TEST_EPOCH_MS, test_config},
};
use futures::FutureExt;
use serde_json::{Value, json};
use support::{CREATE, Session, settle, subscription};

const UPDATE: &str = "/api/web-channels/channel-1";

struct Fixed(PermissionStatus);

#[async_trait::async_trait]
impl PermissionDelegate for Fixed {
    async fn check(&self) -> PermissionStatus {
        self.0
    }

    async fn request(&self) -> PermissionStatus {
        self.0
    }
}

/// Fields that depend on the machine running the test.
fn without_machine_facts(mut body: Value) -> Value {
    let channel = &mut body["channel"];
    assert!(channel["timezone"].take().is_string());
    assert!(channel["web"]["user_agent_string"].take().is_string());
    body
}

#[tokio::test]
async fn nothing_is_sent_until_a_channel_is_asked_for() {
    let session = Session::new();
    session.identity.contact.identify("ann").await.unwrap();
    let editor = session.identity.channel.edit_tags();
    editor.add("device", ["a"]).apply().unwrap();
    session.pass(100_000).await;
    assert_eq!(session.trace(), Vec::<String>::new());
    assert_eq!(session.identity.channel.id(), None);
}

#[tokio::test]
async fn creating_a_channel_reports_this_installation() {
    let session = Session::with(test_config().app_version("1.2.3"), Default::default());
    let mut created = session.identity.channel.created();
    let id = session.identity.channel.create().await.unwrap();

    assert_eq!(id, ChannelId::from("channel-1"));
    assert_eq!(created.recv().await, Some(id));
    assert_eq!(
        without_machine_facts(session.bodies(CREATE)[0].clone()),
        json!({ "channel": {
            "device_type": "web",
            "timezone": null,
            "locale_country": "US",
            "locale_language": "en",
            "opt_in": false,
            "app_version": "1.2.3",
            "web": {
                "user_agent_string": null,
                "browser_name": "unknown",
                "browser_version": concat!("unknown-", env!("CARGO_PKG_VERSION")),
                "browser_type": "desktop",
                "web_sdk_version": "2.25.2",
            },
        }})
    );
}

#[tokio::test]
async fn concurrent_creates_share_one_channel() {
    let session = Session::new();
    let channel = &session.identity.channel;
    let (first, second) = futures::join!(channel.create(), channel.create());
    assert_eq!(first, second);
    assert_eq!(session.sent(CREATE).len(), 1);
}

#[tokio::test]
async fn a_restored_channel_is_not_registered_again_while_it_is_current() {
    let session = Session::with_channel().await.restart().await;
    settle().await;
    assert_eq!(session.identity.channel.id(), Some("channel-1".into()));
    assert_eq!(session.sent(CREATE).len(), 0);
}

#[tokio::test]
async fn an_unchanged_registration_is_repeated_every_24_hours() {
    let session = Session::with_channel().await;
    session.pass(24 * 3600 - 1).await;
    assert_eq!(session.sent(UPDATE).len(), 0);
    session.pass(1).await;
    assert_eq!(session.sent(UPDATE).len(), 1);
    session.pass(24 * 3600).await;
    assert_eq!(session.sent(UPDATE).len(), 2);
}

#[tokio::test]
async fn a_locale_change_is_reported_with_the_channel_id() {
    let session = Session::with_channel().await;
    let locale = &session.harness.context.locale;
    locale.set("de-AT".parse().unwrap()).unwrap();
    settle().await;
    let body = session.bodies(UPDATE)[0].clone();
    assert_eq!(body["channel"]["channel_id"], "channel-1");
    assert_eq!(body["channel"]["locale_language"], "de");
    assert_eq!(body["channel"]["locale_country"], "AT");
}

#[tokio::test]
async fn opting_in_and_out_reports_the_push_address() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    let mut changes = channel.opt_in_changes();

    channel.opt_in(subscription()).await.unwrap();
    assert!(session.identity.is_push_opted_in());
    let body = session.bodies(UPDATE)[0].clone();
    assert_eq!(body["channel"]["opt_in"], true);
    assert_eq!(body["channel"]["push_address"], "https://push.example/abc");
    assert_eq!(
        body["channel"]["web"]["subscription"],
        json!({ "p256dh": "public", "auth": "secret" })
    );

    channel.opt_out().await.unwrap();
    assert!(!channel.is_opted_in());
    let body = session.bodies(UPDATE)[1].clone();
    assert_eq!(body["channel"]["opt_in"], false);
    assert_eq!(body["channel"].get("push_address"), None);
    assert_eq!(body["channel"]["web"].get("subscription"), None);
    assert_eq!(changes.recv().await, Some(true));
    assert_eq!(changes.recv().await, Some(false));
}

#[tokio::test]
async fn opting_in_creates_the_channel() {
    let session = Session::new();
    let mut changes = session.identity.channel.opt_in_changes();
    session
        .identity
        .channel
        .opt_in(subscription())
        .await
        .unwrap();
    assert_eq!(session.bodies(CREATE)[0]["channel"]["opt_in"], true);
    assert_eq!(changes.recv().await, Some(true));
}

#[tokio::test]
async fn an_opt_in_survives_a_restart() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    channel.opt_in(subscription()).await.unwrap();
    let session = session.restart().await;
    settle().await;
    assert!(session.identity.channel.is_opted_in());
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn a_refused_opt_in_is_undone() {
    let session = Session::with_channel().await;
    session.answer(UPDATE, 400, json!({}));
    let outcome = session.identity.channel.opt_in(subscription()).await;
    assert_eq!(outcome.unwrap_err().status(), Some(400));
    assert!(!session.identity.channel.is_opted_in());
}

#[tokio::test]
async fn an_opt_in_that_could_not_be_reported_yet_is_retried() {
    let session = Session::with_channel().await;
    session.answer(UPDATE, 503, json!({}));
    let outcome = session.identity.channel.opt_in(subscription()).await;
    assert_eq!(outcome.unwrap_err().status(), Some(503));
    assert!(session.identity.channel.is_opted_in());
    session.recover();
    session.pass(5).await;
    let last = session.bodies(UPDATE).pop().unwrap();
    assert_eq!(last["channel"]["opt_in"], true);
}

#[tokio::test]
async fn a_denied_permission_prevents_and_ends_the_opt_in() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    channel.opt_in(subscription()).await.unwrap();
    let permissions = &session.harness.context.permissions;
    let denied = Arc::new(Fixed(PermissionStatus::Denied));
    permissions.set_delegate(Permission::DisplayNotifications, denied);
    permissions
        .request(Permission::DisplayNotifications, false)
        .await;
    settle().await;
    assert!(!channel.is_opted_in());
    let last = session.bodies(UPDATE).pop().unwrap();
    assert_eq!(last["channel"]["opt_in"], false);
    assert_eq!(
        channel.opt_in(subscription()).await,
        Err(Error::UserDeniedPermission)
    );
}

#[tokio::test]
async fn creation_is_retried_with_growing_delays() {
    let session = Session::new();
    session.answer(CREATE, 500, json!({}));
    let outcome = session.identity.channel.create().await;
    assert_eq!(outcome.unwrap_err().status(), Some(500));
    for (wait, attempts) in [(4, 1), (1, 2), (9, 2), (1, 3), (20, 4)] {
        session.pass(wait).await;
        assert_eq!(session.sent(CREATE).len(), attempts, "after {wait} s");
    }
    session.recover();
    session.pass(40).await;
    assert_eq!(session.identity.channel.id(), Some("channel-1".into()));
}

#[tokio::test]
async fn a_pending_creation_continues_after_a_restart() {
    let session = Session::new();
    session.answer(CREATE, 500, json!({}));
    session.identity.channel.create().await.unwrap_err();
    let session = session.restart().await;
    let id = session.identity.channel.wait_for_id().await.unwrap();
    assert_eq!(id, ChannelId::from("channel-1"));
}

#[tokio::test]
async fn a_refused_creation_is_not_retried_until_asked_again() {
    let session = Session::new();
    session.answer(CREATE, 403, json!({}));
    let outcome = session.identity.channel.create().await;
    assert_eq!(outcome.unwrap_err().status(), Some(403));
    session.pass(3600).await;
    assert_eq!(session.sent(CREATE).len(), 1);
    session.recover();
    session.identity.channel.create().await.unwrap();
}

#[tokio::test]
async fn an_answer_without_a_channel_id_is_an_error() {
    for body in [
        json!({}),
        json!({ "ok": false, "channel_id": "x" }),
        json!([1]),
    ] {
        let session = Session::new();
        session.answer(CREATE, 200, body);
        let outcome = session.identity.channel.create().await;
        assert!(matches!(outcome, Err(Error::InvalidResponse(_))));
    }
}

#[tokio::test]
async fn a_caller_waiting_for_the_id_gets_it_when_the_channel_is_created() {
    let session = Session::new();
    let waiting = session.identity.clone();
    let waiting = tokio::spawn(async move { waiting.channel_id().await });
    settle().await;
    assert!(!waiting.is_finished());
    session.identity.channel.create().await.unwrap();
    assert_eq!(waiting.await.unwrap(), Ok("channel-1".into()));
}

#[tokio::test]
async fn whoever_follows_the_id_hears_of_each_channel_and_of_the_one_from_storage() {
    let session = Session::new();
    let mut ids = session.identity.channel.id_changes();
    assert_eq!(ids.recv().await, Some(None));
    session.identity.channel.create().await.unwrap();
    assert_eq!(ids.recv().await, Some(Some("channel-1".into())));
    session.pass(1).await;
    assert_eq!(ids.recv().now_or_never(), None, "the id is still the same");

    let session = session.restart().await;
    let mut ids = session.identity.channel.id_changes();
    assert_eq!(ids.recv().await, Some(Some("channel-1".into())));
    session.answer(
        CREATE,
        200,
        json!({ "ok": true, "channel_id": "channel-2" }),
    );
    session.answer(UPDATE, 409, json!({}));
    session
        .identity
        .channel
        .opt_in(subscription())
        .await
        .unwrap();
    let replacement = loop {
        if let Some(id) = ids.recv().await.unwrap() {
            break id;
        }
    };
    assert_eq!(replacement, "channel-2".into());
    drop(session);
    assert_eq!(ids.recv().await, None);
    assert_eq!(ids.recv().await, None, "asking again after the end is fine");
}

#[tokio::test]
async fn the_installation_date_is_kept() {
    let session = Session::new();
    session.pass(1000).await;
    let session = session.restart().await;
    assert_eq!(session.identity.installed_at_ms(), TEST_EPOCH_MS);
}

#[tokio::test]
async fn background_work_stops_with_the_last_handle() {
    let session = Session::with_channel().await;
    let Session {
        harness, identity, ..
    } = session;
    let subscriptions = identity.channel.subscriptions();
    drop(identity);
    settle().await;
    harness.clock.advance(Duration::from_secs(24 * 3600));
    settle().await;
    let update_count = harness.transport.requests_to(UPDATE).len();
    assert_eq!(update_count, 1, "one handle is still alive");

    drop(subscriptions);
    settle().await;
    harness.clock.advance(Duration::from_secs(24 * 3600));
    settle().await;
    assert_eq!(harness.transport.requests_to(UPDATE).len(), 1);
}

#[tokio::test]
async fn turning_push_off_reports_an_opt_out() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    channel.opt_in(subscription()).await.unwrap();
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Push]).unwrap();
    settle().await;
    assert!(!channel.is_opted_in());
    let last = session.bodies(UPDATE).pop().unwrap();
    assert_eq!(last["channel"]["opt_in"], false);
    assert_eq!(
        channel.opt_in(subscription()).await,
        Err(Error::FeatureDisabled(Feature::Push))
    );
}

#[tokio::test]
async fn without_analytics_only_the_sdk_version_is_reported() {
    let session = Session::with(test_config().app_version("1.2.3"), Default::default());
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Analytics]).unwrap();
    session.identity.channel.create().await.unwrap();
    let body = session.bodies(CREATE)[0].clone();
    assert_eq!(body["channel"].get("app_version"), None);
    assert_eq!(
        body["channel"]["web"],
        json!({ "web_sdk_version": "2.25.2" })
    );
}

/// As measured on the Web SDK: what only comes with analytics is no reason to register again, and
/// goes along with the next registration.
#[tokio::test]
async fn members_that_come_with_analytics_wait_for_the_next_registration() {
    let with_version = |version| test_config().app_version(version);
    let session = Session::with(with_version("1.2.3"), Default::default());
    let privacy = session.harness.context.privacy.clone();
    privacy.disable([Feature::Analytics]).unwrap();
    session.identity.channel.create().await.unwrap();
    privacy.enable([Feature::Analytics]).unwrap();
    session.pass(60).await;
    assert_eq!(session.sent(UPDATE).len(), 0);

    let session = session.restart_with(with_version("1.2.4")).await;
    session.pass(60).await;
    assert_eq!(session.sent(UPDATE).len(), 0);

    let context = &session.harness.context;
    context.locale.set("de-DE".parse().unwrap()).unwrap();
    settle().await;
    let update = session.bodies(UPDATE).pop().unwrap();
    assert_eq!(update["channel"]["app_version"], "1.2.4");
    assert_eq!(update["channel"]["web"]["browser_type"], "desktop");

    context.privacy.disable([Feature::Analytics]).unwrap();
    session.pass(60).await;
    assert_eq!(session.sent(UPDATE).len(), 1);
}

#[tokio::test]
async fn no_channel_is_created_while_data_collection_is_off() {
    let session = Session::new();
    let privacy = &session.harness.context.privacy;
    privacy.set_data_collection_enabled(false).unwrap();
    let channel = &session.identity.channel;
    assert_eq!(channel.create().await, Err(Error::DataCollectionDisabled));
    assert_eq!(
        channel.wait_for_id().now_or_never(),
        Some(Err(Error::DataCollectionDisabled))
    );
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn turning_data_collection_off_opts_the_channel_out_and_then_goes_quiet() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    channel.opt_in(subscription()).await.unwrap();
    let editor = channel.edit_tags();
    editor.add("device", ["a"]).apply().unwrap();
    settle().await;
    session.harness.transport.clear();

    let privacy = &session.harness.context.privacy;
    privacy.set_data_collection_enabled(false).unwrap();
    settle().await;
    let updates = session.bodies(UPDATE);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["channel"]["opt_in"], false);
    assert_eq!(updates[0]["channel"]["set_tags"], true);
    assert_eq!(updates[0]["channel"]["tags"], json!([]));

    session.harness.transport.clear();
    session.pass(3 * 24 * 3600).await;
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn an_opt_out_for_privacy_does_not_wait_for_a_retry_delay() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    channel.opt_in(subscription()).await.unwrap();
    session.answer("/api/channels/sdk/batch/", 503, json!({}));
    let editor = channel.edit_tags();
    editor.add("g", ["a"]).apply().unwrap();
    settle().await;
    let privacy = &session.harness.context.privacy;
    privacy.set_data_collection_enabled(false).unwrap();
    settle().await;
    let last = session.bodies(UPDATE).pop().unwrap();
    assert_eq!(last["channel"]["opt_in"], false);
}

#[test]
fn public_futures_work_on_a_foreign_executor() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let session = {
        let _inside = runtime.enter();
        Session::new()
    };
    let identity = session.identity.clone();
    futures::executor::block_on(async move {
        identity.channel.create().await.unwrap();
        identity.contact.identify("ann").await.unwrap();
        assert_eq!(
            identity.contact_token().await.unwrap().1,
            "token-of-contact-ann"
        );
        assert!(identity.channel.subscriptions().list().await.is_err());
    });
}

#[test]
fn a_push_subscription_does_not_print_its_secrets() {
    let subscription = airship_channel::PushSubscription {
        endpoint: "https://push.example/device-7".into(),
        p256dh: "public-key".into(),
        auth: "shared-secret".into(),
    };
    let printed = format!("{subscription:?}");
    for secret in ["device-7", "public-key", "shared-secret"] {
        assert!(!printed.contains(secret), "{printed}");
    }
}

#[tokio::test]
async fn a_flush_tries_at_once_and_says_how_it_went() {
    let session = Session::with_channel().await;
    session.identity.flush().await.unwrap();
    assert!(session.trace().is_empty(), "there was nothing to send");

    session.answer(support::CHANNEL_EDITS, 503, Value::Null);
    let edit = session.identity.channel.edit_tags().add("trips", ["ferry"]);
    edit.apply().unwrap();
    session.pass(1).await;
    // The lane waits before its second attempt, and the flush does not wait with it.
    let failed = session.identity.flush().await.unwrap_err();
    assert_eq!(failed.status(), Some(503));
    session.recover();
    session.identity.flush().await.unwrap();
    assert_eq!(session.sent(support::CHANNEL_EDITS).len(), 3);
}

#[tokio::test]
async fn a_flush_sends_contact_changes_although_the_channel_lane_fails() {
    let session = Session::with_channel().await;
    session.answer(support::IDENTIFY, 502, Value::Null);
    let contact = &session.identity.contact;
    contact.identify("ann").await.unwrap_err();
    session.recover();
    session.answer(support::CHANNEL_EDITS, 503, Value::Null);
    let edit = session.identity.channel.edit_tags().add("trips", ["ferry"]);
    edit.apply().unwrap();

    let failed = session.identity.flush().await.unwrap_err();
    assert_eq!(failed.status(), Some(503));
    assert_eq!(contact.named_user_id(), Some("ann".into()));

    session.answer(support::IDENTIFY, 502, Value::Null);
    contact.identify("bob").await.unwrap_err();
    let failed = session.identity.flush().await.unwrap_err();
    assert_eq!(failed.status(), Some(503), "the first failure is reported");
}
