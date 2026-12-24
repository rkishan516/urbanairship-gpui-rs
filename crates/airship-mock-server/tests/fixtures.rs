//! The SDK this server stands in for can read and show all of the default remote data.

#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use airship::layout::{
    legacy::DisplayContent,
    model::{AirshipLayout, Presentation, View, ViewKind},
};
use airship::preference_center::{Item, Section};
use airship::{Airship, Config, CoreContext, Credential, MemoryStorage, Runtime, Site};
use airship_core::{ReqwestTransport, SystemClock};
use airship_mock_server::MockServer;
use serde_json::Value;

/// The data of every payload the server lists.
async fn listing(server: &MockServer) -> Vec<Value> {
    let url = format!(
        "{}/api/remote-data/app/{}/web/?sdk_version=2.25.2&random_value=7&language=en&country=GB",
        server.url(),
        server.app_key()
    );
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let request = http
        .get(url)
        .header("X-UA-Appkey", server.app_key())
        .header("Accept", "application/vnd.urbanairship+json; version=3;")
        .bearer_auth(server.token());
    let body: Value = request.send().await.unwrap().json().await.unwrap();
    let payloads = body["payloads"].as_array().unwrap();
    payloads.iter().map(|it| it["data"].clone()).collect()
}

fn listed<'a>(listing: &'a [Value], kind: &str) -> &'a Vec<Value> {
    let data = listing.iter().find(|it| it.get(kind).is_some()).unwrap();
    data[kind].as_array().unwrap()
}

/// Every message of the listing, and the ones the server answers deferred schedules with.
fn messages(listing: &[Value]) -> Vec<Value> {
    let deferred: Value =
        serde_json::from_str(include_str!("../src/fixtures/deferred.json")).unwrap();
    let schedules = listed(listing, "in_app_messages").iter();
    schedules
        .chain(deferred.as_object().unwrap().values())
        .filter_map(|it| it.get("message").cloned())
        .collect()
}

fn scene(message: &Value) -> AirshipLayout {
    let name = &message["name"];
    let kind = message["display_type"].as_str().unwrap();
    let display = &message["display"];
    let layout = if kind == "layout" {
        AirshipLayout::from_value(display["layout"].clone())
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    } else {
        DisplayContent::parse(kind, display.clone())
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .into_layout()
            .unwrap_or_else(|| panic!("{name}: nothing to draw"))
    };
    assert_eq!(layout.unsupported_views(), Vec::<&_>::new(), "{name}");
    layout
}

/// Views in the raw document, by the fields that hold them. A bad item of a list is dropped
/// without a word, so only counting shows that none was.
fn raw_views(value: &Value) -> usize {
    match value {
        Value::Object(object) => {
            let own = object.iter().map(|(key, value)| {
                let is_view = match key.as_str() {
                    "view" | "placeholder" => value["type"].is_string(),
                    "label" => value.is_object(),
                    _ => false,
                };
                usize::from(is_view) + raw_views(value)
            });
            own.sum()
        }
        Value::Array(items) => items.iter().map(raw_views).sum(),
        _ => 0,
    }
}

fn count(view: &View, is_counted: impl Fn(&ViewKind) -> bool) -> usize {
    let mut found = 0;
    view.walk(&mut |view| found += usize::from(is_counted(&view.kind)));
    found
}

#[tokio::test]
async fn every_message_becomes_a_scene_with_all_of_its_views() {
    let server = MockServer::start().await.unwrap();
    let messages = messages(&listing(&server).await);
    let mut kinds: Vec<_> = messages
        .iter()
        .map(|message| {
            let layout = scene(message);
            if message["display_type"] == "layout" {
                let raw = raw_views(&message["display"]["layout"]);
                assert_eq!(count(&layout.view, |_| true), raw, "{}", message["name"]);
            }
            match layout.presentation {
                Presentation::Banner(banner) => ("banner", banner.duration_seconds),
                Presentation::Modal(_) => ("modal", None),
                Presentation::Embedded(_) => ("embedded", None),
            }
        })
        .collect();
    kinds.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(
        kinds,
        [
            ("banner", Some(10.0)),
            ("banner", Some(15.0)),
            ("embedded", None),
            ("modal", None),
            ("modal", None),
            ("modal", None),
            ("modal", None),
        ]
    );
}

#[tokio::test]
async fn the_sdk_takes_every_schedule_flag_and_preference() {
    let server = MockServer::start().await.unwrap();
    let listing = listing(&server).await;
    let config = Config::builder(server.app_key(), Credential::Token(server.token().into()))
        .site(Site::Custom(server.url().parse().unwrap()))
        .vapid_public_key(server.vapid_public_key())
        .build()
        .unwrap();
    let core = CoreContext::with_services(
        config,
        Runtime::current(),
        Arc::new(SystemClock),
        Arc::new(MemoryStorage::default()),
        Arc::new(ReqwestTransport::new().unwrap()),
        "en-US".parse().unwrap(),
    );
    let airship = Airship::builder_with(core.unwrap()).build().unwrap();
    airship.start();
    airship.foreground();
    airship.create().await.unwrap();

    let ids = |all: &[Value], key: &str| {
        let ids = all.iter().map(|it| it[key].as_str().unwrap().to_owned());
        let mut ids: Vec<_> = ids.collect();
        ids.sort();
        ids
    };
    let expected = ids(listed(&listing, "in_app_messages"), "id");
    let taken = async {
        loop {
            let schedules = airship.in_app().schedules().await.unwrap();
            let mut taken: Vec<_> = schedules.into_iter().map(|it| it.id).collect();
            taken.sort();
            if taken == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let taken = tokio::time::timeout(Duration::from_secs(10), taken).await;
    assert!(taken.is_ok(), "a schedule was refused");

    for listed in listed(&listing, "feature_flags") {
        let name = listed["flag"]["name"].as_str().unwrap();
        let flag = airship.feature_flags().get(name).await.unwrap();
        assert_eq!(flag.exists, name != "regatta_2025", "{name}");
    }

    for listed in listed(&listing, "preference_forms") {
        let form = &listed["form"];
        let centers = airship.preference_centers();
        let center = centers.get(form["id"].as_str().unwrap()).await;
        let center = center.unwrap().unwrap();
        let shape = |sections: &[Section]| -> Vec<usize> {
            let items = sections.iter().map(|section| match section {
                Section::Items(section) => section.items.len(),
                Section::LabeledSectionBreak(_) => 0,
            });
            items.collect()
        };
        let raw = form["sections"].as_array().unwrap().iter();
        let raw: Vec<_> = raw
            .map(|it| it["items"].as_array().map_or(0, Vec::len))
            .collect();
        assert_eq!(shape(&center.sections), raw);
        let has_groups = center.sections.iter().any(|section| {
            matches!(section, Section::Items(section) if section.items.iter().any(
                |item| matches!(item, Item::ContactSubscriptionGroup(group) if group.components.len() == 3)
            ))
        });
        assert!(has_groups);
    }
    assert!(server.violations().is_empty(), "{:?}", server.violations());
}
