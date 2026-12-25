use std::{sync::Arc, time::Duration};

use airship_core::{
    ApiRequest, Auth, Clock, Error, Feature, FileStorage, HttpRequest, HttpResponse, Locale,
    Method, Permission, PermissionDelegate, PermissionStatus, PermissionsManager, PrivacyManager,
    Site, Storage, StorageExt,
    clock::{iso8601, parse_iso8601},
    testing::{TEST_EPOCH_MS, harness, harness_with, json_response, test_config},
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Value, json};

#[tokio::test]
async fn app_requests_carry_the_app_credential() {
    let h = harness();
    h.transport
        .set_handler(|_| json_response(200, json!({"ok": true})));
    let request = ApiRequest::post("/api/web-channels")
        .query("a", "b c")
        .json(&json!({"x": 1}))
        .unwrap();
    let body: Value = h.context.api.send_json(request).await.unwrap();
    assert_eq!(body, json!({"ok": true}));

    let sent = &h.transport.requests()[0];
    assert_eq!(sent.url, "https://aswpapius.com/api/web-channels?a=b+c");
    assert_eq!(sent.header("authorization"), Some("Bearer test-token"));
    assert_eq!(sent.header("x-ua-appkey"), Some("test-app-key"));
    assert_eq!(sent.header("content-type"), Some("application/json"));
}

#[tokio::test]
async fn a_credential_only_goes_to_the_configured_host_and_to_hosts_of_airship() {
    let custom = |url: &str| Site::Custom(url.parse().unwrap());
    let own = "https://go.example.test/airship/collect";
    let mock = "http://127.0.0.1:8080/collect";
    let airship = [
        "https://aswpapius.com/collect",
        "https://aswpapieu.com/collect",
        "https://flags.aswpapius.com/collect",
    ];
    // The site, and what may be asked besides or instead of the hosts of Airship.
    let table = [
        (Site::Us, vec![], true),
        (Site::Eu, vec![], true),
        (custom("https://go.example.test/airship"), vec![own], true),
        // Only a server for tests has no https. What it hands out must not lead to the real one.
        (custom("http://127.0.0.1:8080"), vec![mock], false),
    ];
    for (site, trusted, trusts_airship) in table {
        let addresses = airship.into_iter().chain([
            own,
            mock,
            "http://aswpapius.com/collect",
            "https://aswpapius.com:8443/collect",
            "https://aswpapius.com.example.com/collect",
            "https://notaswpapius.com/collect",
            "https://aswpapius.com@example.com/collect",
            "https://example.com/collect",
            "//example.com/collect",
            "/\\example.com/collect",
            "http://go.example.test/collect",
        ]);
        for address in addresses {
            let is_trusted =
                trusted.contains(&address) || (trusts_airship && airship.contains(&address));
            for auth in [Auth::App, Auth::Bearer("contact".into()), Auth::AppKeyOnly] {
                let row = format!("{site:?}, {address}, {auth:?}");
                let h = harness_with(test_config().site(site.clone()), Default::default());
                let sent = h
                    .context
                    .api
                    .send(ApiRequest::get(address).auth(auth))
                    .await;
                let urls: Vec<_> = (h.transport.requests().into_iter())
                    .map(|request| request.url)
                    .collect();
                if is_trusted {
                    assert_eq!(urls, [address], "{row}");
                } else {
                    assert!(matches!(sent, Err(Error::InvalidValue(_))), "{row}");
                    assert!(urls.is_empty(), "{row}");
                }
            }
        }
    }
}

#[tokio::test]
async fn a_path_in_the_address_of_the_site_is_kept() {
    for (site, asked) in [
        (
            "https://go.example.test",
            "https://go.example.test/api/contacts",
        ),
        (
            "https://go.example.test/",
            "https://go.example.test/api/contacts",
        ),
        (
            "https://go.example.test/airship",
            "https://go.example.test/airship/api/contacts",
        ),
        (
            "https://go.example.test/a/b/",
            "https://go.example.test/a/b/api/contacts",
        ),
    ] {
        let config = test_config().site(Site::Custom(site.parse().unwrap()));
        let h = harness_with(config, Default::default());
        let request = ApiRequest::get("/api/contacts");
        h.context.api.send(request).await.unwrap();
        assert_eq!(h.transport.requests()[0].url, asked, "{site}");
    }
}

#[test]
fn debug_output_hides_credentials_and_bodies() {
    let secrets = [
        "contact-token",
        "basic-pair",
        "session-id",
        "person@example.com",
    ];
    let auth = Auth::Bearer(secrets[0].into());
    let request = ApiRequest::post("/api/contacts")
        .auth(auth.clone())
        .header("Authorization", format!("Basic {}", secrets[1]))
        .header("Cookie", secrets[2])
        .header("X-UA-Lib-Version", "2.25.2")
        .json(&json!({"email": secrets[3]}))
        .unwrap();
    let headers = vec![
        ("authorization".into(), format!("Bearer {}", secrets[0])),
        ("set-cookie".into(), secrets[2].into()),
        ("x-ua-lib-version".into(), "2.25.2".into()),
    ];
    let sent = HttpRequest {
        method: Method::Post,
        url: "https://aswpapius.com/api/contacts".into(),
        headers: headers.clone(),
        body: Some(secrets[3].into()),
        timeout: Duration::from_secs(1),
    };
    let received = HttpResponse {
        status: 200,
        headers,
        body: secrets[3].into(),
    };
    for shown in [
        format!("{auth:?}"),
        format!("{request:?}"),
        format!("{sent:?}"),
        format!("{received:?}"),
    ] {
        for secret in secrets {
            assert!(!shown.contains(secret), "{shown}");
        }
        // Bytes print as numbers. These are "per".
        assert!(!shown.contains("112, 101, 114"), "{shown}");
    }
    for shown in [
        format!("{request:?}"),
        format!("{sent:?}"),
        format!("{received:?}"),
    ] {
        assert!(shown.contains("2.25.2"), "{shown}");
    }
}

#[tokio::test]
async fn failed_status_becomes_an_error() {
    let h = harness();
    let error = h
        .context
        .api
        .send_ok(ApiRequest::get("/x"))
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(404));
    assert!(error.is_client_error() && !error.is_retryable());
}

#[tokio::test]
async fn privacy_choices_survive_a_restart() {
    let h = harness();
    let mut changes = h.context.privacy.changes();
    h.context.privacy.disable([Feature::Analytics]).unwrap();
    assert!(!changes.recv().await.unwrap().contains(&Feature::Analytics));

    let restarted = harness_with(test_config(), h.storage.clone());
    assert_eq!(
        restarted.context.privacy.require(Feature::Analytics),
        Err(Error::AnalyticsDisabled)
    );
    assert_eq!(restarted.context.privacy.require(Feature::Push), Ok(()));
}

#[tokio::test]
async fn a_remote_switch_holds_back_a_choice_until_it_is_lifted() {
    let privacy = harness().context.privacy;
    privacy.disable([Feature::Push]).unwrap();
    privacy.set_remotely_disabled([Feature::Push].into());
    privacy.enable(Feature::ALL).unwrap();
    assert!(!privacy.is_enabled(Feature::Push));
    assert!(privacy.is_enabled(Feature::Analytics));
    privacy.set_remotely_disabled(Default::default());
    assert!(privacy.is_enabled(Feature::Push));
}

#[tokio::test]
async fn observers_run_before_the_change_returns() {
    let privacy = harness().context.privacy;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let observation = privacy.observe({
        let seen = seen.clone();
        move |enabled| seen.lock().push(enabled.contains(&Feature::Push))
    });
    privacy.disable([Feature::Push]).unwrap();
    privacy.enable([Feature::Push]).unwrap();
    privacy.enable([Feature::Push]).unwrap();
    assert_eq!(*seen.lock(), [false, true]);
    drop(observation);
    privacy.disable([Feature::Push]).unwrap();
    assert_eq!(seen.lock().len(), 2);
}

#[tokio::test]
async fn an_observer_tells_an_opt_out_from_a_remote_switch() {
    let privacy = harness().context.privacy;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let _observation = privacy.observe({
        let (seen, privacy) = (seen.clone(), privacy.clone());
        move |chosen| {
            let is_chosen = chosen.contains(&Feature::Push);
            seen.lock()
                .push((is_chosen, privacy.is_enabled(Feature::Push)));
        }
    });
    privacy.set_remotely_disabled([Feature::Push].into());
    privacy.disable([Feature::Push]).unwrap();
    privacy.set_remotely_disabled(Default::default());
    privacy.enable([Feature::Push]).unwrap();
    assert_eq!(*seen.lock(), [(true, false), (false, false), (true, true)]);
}

#[test]
fn a_privacy_choice_in_an_unknown_form_counts_as_an_opt_out() {
    for (document, expected) in [
        (r#"{"features":["push","telepathy"]}"#, vec![Feature::Push]),
        (r#"{"features":7}"#, vec![]),
        // The form from before the first release.
        (r#"{"enabled":["push"],"data_collection":true}"#, vec![]),
        ("", vec![]),
        ("[]", vec![]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("privacy.json"), document).unwrap();
        let storage = Arc::new(FileStorage::open(dir.path()).unwrap());
        let privacy = PrivacyManager::new(storage, &test_config().build().unwrap()).unwrap();
        let enabled: Vec<_> = privacy.enabled().into_iter().collect();
        assert_eq!(enabled, expected, "{document}");
    }
}

#[test]
fn a_storage_directory_has_one_user_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let first = FileStorage::open(dir.path()).unwrap();
    assert!(matches!(
        FileStorage::open(dir.path()),
        Err(Error::Storage(_))
    ));
    drop(first);
    assert!(FileStorage::open(dir.path()).is_ok());
}

#[tokio::test]
async fn opt_in_mode_blocks_every_feature_until_consent() {
    let config = test_config().data_collection_opt_in(true);
    let privacy = harness_with(config, Default::default()).context.privacy;
    assert!(privacy.enabled().is_empty());
    privacy.set_data_collection_enabled(true).unwrap();
    assert_eq!(privacy.enabled().len(), Feature::ALL.len());
}

#[tokio::test]
async fn analytics_ruled_out_by_the_configuration_stay_off() {
    let config = || test_config().disable_analytics(true);
    let h = harness_with(config(), Default::default());
    let privacy = &h.context.privacy;
    assert_eq!(privacy.enabled().len(), Feature::ALL.len() - 1);
    privacy.disable(Feature::ALL).unwrap();
    privacy.enable([Feature::Contacts]).unwrap();

    let refused = Err(Error::AnalyticsDisabled);
    assert_eq!(privacy.enable([Feature::Analytics]), refused);
    assert_eq!(privacy.enable(Feature::ALL), refused);
    assert_eq!(privacy.set_data_collection_enabled(true), refused);
    assert_eq!(privacy.enabled(), [Feature::Contacts].into());
}

#[test]
fn a_server_can_ask_to_be_left_alone() {
    let wait = |value: &str| {
        let response = HttpResponse {
            status: 503,
            headers: vec![("retry-after".into(), value.into())],
            body: Vec::new(),
        };
        response.retry_after(1_700_000_000_000)
    };
    assert_eq!(wait(" 30 "), Some(Duration::from_secs(30)));
    for date in ["2023-11-14T22:14:00Z", "Tue, 14 Nov 2023 22:14:00 GMT"] {
        assert_eq!(wait(date), Some(Duration::from_secs(40)));
    }
    assert_eq!(wait("2020-01-01T00:00:00Z"), Some(Duration::ZERO));
    assert_eq!(wait("soon"), None);
    assert_eq!(HttpResponse::default().retry_after(0), None);
}

#[test]
fn a_request_that_took_too_long_is_worth_repeating() {
    let is_retryable = |status| {
        let body = String::new();
        Error::Http { status, body }.is_retryable()
    };
    let worth_it = [408, 429, 500, 503];
    let pointless = [400, 401, 404, 409, 413];
    assert!(worth_it.into_iter().all(is_retryable));
    assert!(!pointless.into_iter().any(is_retryable));
}

#[tokio::test]
async fn locale_override_is_kept_and_can_be_cleared() {
    let h = harness();
    h.context.locale.set("fr_ca".parse().unwrap()).unwrap();
    let restarted = harness_with(test_config(), h.storage.clone())
        .context
        .locale;
    assert_eq!(restarted.get().to_string(), "fr-CA");
    restarted.clear().unwrap();
    assert_eq!(restarted.get().to_string(), "en-US");
}

#[tokio::test]
async fn a_locale_without_a_country_keeps_the_country_in_effect() {
    let locale = harness().context.locale;
    let mut changes = locale.changes();
    let set = |tag: &str| {
        locale.set(tag.parse().unwrap()).unwrap();
        locale.get().to_string()
    };
    assert_eq!(set("es"), "es-US");
    assert_eq!(set("de-AT"), "de-AT");
    assert_eq!(set("it"), "it-AT");
    for expected in ["es-US", "de-AT", "it-AT"] {
        assert_eq!(changes.recv().await.unwrap().to_string(), expected);
    }
}

#[tokio::test]
async fn each_part_of_the_locale_has_its_own_override() {
    let h = harness();
    let locale = &h.context.locale;
    locale.set_country(Some("ch")).unwrap();
    assert_eq!(locale.get().to_string(), "en-CH");
    locale.set_language(Some("DE")).unwrap();
    let restarted = harness_with(test_config(), h.storage.clone());
    let locale = &restarted.context.locale;
    assert_eq!(locale.get().to_string(), "de-CH");
    locale.set_country(None).unwrap();
    assert_eq!(locale.get().to_string(), "de-US");
    locale.set_language(None).unwrap();
    assert_eq!(locale.get().to_string(), "en-US");
    assert_eq!(h.storage.get("locale").unwrap(), None);
    for invalid in ["", "x", "en-US"] {
        assert!(locale.set_language(Some(invalid)).is_err(), "{invalid:?}");
        assert!(locale.set_country(Some(invalid)).is_err(), "{invalid:?}");
    }
}

#[tokio::test]
async fn a_locale_from_before_the_consent_is_stored_with_it() {
    let h = harness_with(
        test_config().data_collection_opt_in(true),
        Default::default(),
    );
    let locale = &h.context.locale;
    locale.set("fr-CA".parse().unwrap()).unwrap();
    assert_eq!(locale.get().to_string(), "fr-CA");
    assert_eq!(h.storage.get("locale").unwrap(), None);
    h.context.privacy.set_data_collection_enabled(true).unwrap();
    assert!(h.storage.get("locale").unwrap().is_some());

    h.context
        .privacy
        .set_data_collection_enabled(false)
        .unwrap();
    locale.set_language(Some("de")).unwrap();
    let restarted = harness_with(
        test_config().data_collection_opt_in(true),
        h.storage.clone(),
    );
    assert_eq!(restarted.context.locale.get().to_string(), "de-CA");
}

#[tokio::test]
async fn a_locale_stored_as_one_tag_is_still_read() {
    let h = harness();
    h.storage.set("locale", json!("fr-CA")).unwrap();
    let restarted = harness_with(test_config(), h.storage.clone());
    assert_eq!(restarted.context.locale.get().to_string(), "fr-CA");
}

struct Answers(PermissionStatus, PermissionStatus);

#[async_trait]
impl PermissionDelegate for Answers {
    async fn check(&self) -> PermissionStatus {
        self.0
    }

    async fn request(&self) -> PermissionStatus {
        self.1
    }
}

#[tokio::test]
async fn a_permission_request_tells_the_status_before_and_after() {
    use PermissionStatus::{Granted, NotDetermined, NotSupported};
    let permissions = PermissionsManager::default();
    let mut requests = permissions.requests();
    let location = Permission::Location;
    permissions.set_delegate(location.clone(), Arc::new(Answers(NotDetermined, Granted)));
    assert_eq!(permissions.request(location.clone(), true).await, Granted);
    let change = requests.recv().await.unwrap();
    assert_eq!((change.before, change.status), (NotDetermined, Granted));
    assert!(change.enable_usage_on_grant);

    permissions.remove_delegate(&location);
    assert_eq!(permissions.check(&location).await, NotSupported);
    let change = permissions.request_change(location, false).await;
    assert_eq!((change.before, change.status), (NotSupported, NotSupported));
    assert_eq!(requests.recv().await, Some(change));
    assert_eq!(json!(NotSupported), "not_supported");
}

#[test]
fn locale_tags() {
    let zh: Locale = "zh-Hant-TW".parse().unwrap();
    assert_eq!((zh.language(), zh.country()), ("zh", Some("TW")));
    let en: Locale = "en".parse().unwrap();
    assert_eq!((en.language(), en.country()), ("en", None));
    for invalid in ["", "C", "123", "../x"] {
        assert!(invalid.parse::<Locale>().is_err(), "{invalid:?}");
    }
}

#[test]
fn file_storage_reopens_and_tolerates_damage() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FileStorage::open(dir.path()).unwrap();
    storage.write("events", &vec![1, 2, 3]).unwrap();
    storage.write("events", &vec![4]).unwrap();
    assert!(storage.set("../escape", Value::Null).is_err());
    drop(storage);

    let reopened = FileStorage::open(dir.path()).unwrap();
    assert_eq!(reopened.read::<Vec<i32>>("events").unwrap(), Some(vec![4]));
    assert_eq!(reopened.read::<String>("events").unwrap(), None);
    drop(reopened);

    std::fs::write(dir.path().join("events.json"), b"{oops").unwrap();
    let damaged = FileStorage::open(dir.path()).unwrap();
    assert_eq!(damaged.read::<Vec<i32>>("events").unwrap(), None);
    damaged.write("events", &1).unwrap();
    damaged.clear().unwrap();
    assert_eq!(damaged.get("events").unwrap(), None);
}

#[test]
fn a_crash_while_a_document_is_replaced_keeps_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FileStorage::open(dir.path()).unwrap();
    storage.write("events", &vec![1]).unwrap();
    drop(storage);
    std::fs::write(dir.path().join("events.tmp"), b"[1, 2").unwrap();

    let reopened = FileStorage::open(dir.path()).unwrap();
    assert_eq!(reopened.read::<Vec<i32>>("events").unwrap(), Some(vec![1]));
    reopened.write("events", &vec![3]).unwrap();
    drop(reopened);
    let reopened = FileStorage::open(dir.path()).unwrap();
    assert_eq!(reopened.read::<Vec<i32>>("events").unwrap(), Some(vec![3]));
}

#[test]
fn a_clear_that_stops_halfway_does_not_bring_documents_back() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FileStorage::open(dir.path()).unwrap();
    let keys = ["a", "b", "c", "d", "w", "x", "y", "z"];
    for key in keys {
        storage.write(key, &1).unwrap();
    }
    // A directory cannot be deleted like a file.
    std::fs::create_dir(dir.path().join("m.json")).unwrap();
    assert!(storage.clear().is_err());
    let seen = keys.map(|key| storage.get(key).unwrap());
    drop(storage);
    let reopened = FileStorage::open(dir.path()).unwrap();
    assert_eq!(seen, keys.map(|key| reopened.get(key).unwrap()));
}

#[test]
fn timestamps_round_trip() {
    assert_eq!(iso8601(TEST_EPOCH_MS), "2026-01-01T00:00:00");
    for form in [
        "2026-01-01T00:00:00",
        "2026-01-01T00:00:00Z",
        "2026-01-01T00:00:00.000Z",
        "2026-01-01 00:00:00",
        "2026-01-01T01:00:00+01:00",
    ] {
        assert_eq!(parse_iso8601(form), Some(TEST_EPOCH_MS), "{form}");
    }
    assert_eq!(parse_iso8601("yesterday"), None);
}

#[tokio::test]
async fn test_clock_wakes_sleepers_only_at_their_deadline() {
    let clock = harness().clock;
    let sleeper = tokio::spawn({
        let clock = clock.clone();
        async move { clock.sleep(Duration::from_secs(10)).await }
    });
    tokio::task::yield_now().await;
    clock.advance(Duration::from_secs(9));
    tokio::task::yield_now().await;
    assert!(!sleeper.is_finished());
    clock.advance(Duration::from_secs(1));
    sleeper.await.unwrap();
}

#[test]
fn sdk_futures_resolve_outside_tokio() {
    let runtime = airship_core::Runtime::new().unwrap();
    let value = futures::executor::block_on(runtime.run(async {
        tokio::time::sleep(Duration::from_millis(1)).await;
        Ok(7)
    }));
    assert_eq!(value, Ok(7));
}

#[test]
fn errors_answer_as_the_error_classes_of_the_web_sdk() {
    // The error, whether data collection counts as disabled, and whether reporting does.
    let table = [
        (Error::DataCollectionDisabled, true, true),
        (Error::FeatureCannotEnable, true, true),
        (Error::MissingChannel, true, true),
        (Error::AnalyticsDisabled, false, true),
        (Error::FeatureDisabled(Feature::Push), false, false),
        (Error::Validation("too long".into()), false, false),
        (Error::UserDeniedPermission, false, false),
    ];
    for (error, data_collection, reporting) in table {
        let answers = (
            error.is_data_collection_disabled(),
            error.is_reporting_disabled(),
        );
        assert_eq!(answers, (data_collection, reporting), "{error:?}");
    }
}

#[test]
fn enabled_features_and_opt_in_mode_exclude_each_other() {
    let push_only = || -> airship_core::FeatureSet { [Feature::Push].into() };
    let both = test_config()
        .data_collection_opt_in(true)
        .enabled_features(push_only());
    assert!(matches!(both.build(), Err(Error::InvalidConfiguration(_))));
    let other_order = test_config()
        .enabled_features(Feature::ALL.into())
        .data_collection_opt_in(true);
    assert!(matches!(
        other_order.build(),
        Err(Error::InvalidConfiguration(_))
    ));

    let opt_in = test_config().data_collection_opt_in(true).build();
    assert!(opt_in.is_ok_and(|config| config.data_collection_opt_in));
    let features = test_config().enabled_features(push_only()).build();
    assert!(features.is_ok_and(|config| config.enabled_features == push_only()));
    let opt_in_off = test_config()
        .enabled_features(push_only())
        .data_collection_opt_in(false);
    assert!(opt_in_off.build().is_ok());
}

#[test]
fn a_custom_site_is_a_host_and_perhaps_a_path() {
    let built = |url: &str| {
        let site = Site::Custom(url.parse().unwrap());
        test_config().site(site).build()
    };
    for address in [
        "https://airship.example.test",
        "https://airship.example.test/",
        "http://127.0.0.1:8080",
        "https://example.test/airship",
        "https://example.test/airship/",
    ] {
        assert!(built(address).is_ok(), "{address}");
    }
    for address in [
        "https://example.test/?via=proxy",
        "https://example.test/#airship",
        "https://user:word@example.test",
        "ftp://example.test",
    ] {
        let refused = matches!(built(address), Err(Error::InvalidConfiguration(_)));
        assert!(refused, "{address}");
    }
}

#[tokio::test]
async fn the_error_of_a_feature_goes_by_its_area() {
    use Error::{AnalyticsDisabled, DataCollectionDisabled, FeatureDisabled};
    use Feature::{Analytics, Contacts, FeatureFlags, InAppAutomation, Push, TagsAndAttributes};
    // The answers while only this feature is off, and while all are.
    let table = [
        (Push, FeatureDisabled(Push), FeatureDisabled(Push)),
        (
            InAppAutomation,
            FeatureDisabled(InAppAutomation),
            FeatureDisabled(InAppAutomation),
        ),
        (
            Contacts,
            FeatureDisabled(Contacts),
            FeatureDisabled(Contacts),
        ),
        (
            FeatureFlags,
            FeatureDisabled(FeatureFlags),
            FeatureDisabled(FeatureFlags),
        ),
        (
            TagsAndAttributes,
            DataCollectionDisabled,
            DataCollectionDisabled,
        ),
        (Analytics, AnalyticsDisabled, DataCollectionDisabled),
    ];
    assert_eq!(table.len(), Feature::ALL.len());
    for (feature, alone, with_all) in table {
        let privacy = harness().context.privacy;
        assert_eq!(privacy.require(feature), Ok(()));
        privacy.disable([feature]).unwrap();
        assert_eq!(privacy.require(feature), Err(alone));
        privacy.disable(Feature::ALL).unwrap();
        assert_eq!(privacy.require(feature), Err(with_all));
    }
}

#[tokio::test]
async fn opt_in_mode_lets_one_feature_be_turned_on_alone() {
    let config = test_config().data_collection_opt_in(true);
    let privacy = harness_with(config, Default::default()).context.privacy;
    assert!(!privacy.is_data_collection_enabled());

    privacy.enable([Feature::Push]).unwrap();
    assert_eq!(privacy.enabled(), [Feature::Push].into());
    assert_eq!(privacy.require(Feature::Push), Ok(()));
    assert_eq!(
        privacy.require(Feature::Contacts),
        Err(Error::FeatureDisabled(Feature::Contacts))
    );
    assert!(privacy.is_data_collection_enabled());
}

#[tokio::test]
async fn data_collection_is_off_while_everything_is_switched_off_remotely() {
    let h = harness();
    let privacy = &h.context.privacy;
    let mut all_but_one = Feature::ALL.to_vec();
    all_but_one.pop();
    privacy.set_remotely_disabled(all_but_one.into_iter().collect());
    assert!(privacy.is_data_collection_enabled());

    privacy.set_remotely_disabled(Feature::ALL.into());
    assert!(!privacy.is_data_collection_enabled());
    // The user still agrees, so what they choose now is there after a restart.
    h.context.locale.set("fr-CA".parse().unwrap()).unwrap();
    assert!(h.storage.get("locale").unwrap().is_some());

    privacy.set_remotely_disabled(Default::default());
    assert!(privacy.is_data_collection_enabled());
}

#[tokio::test]
async fn the_data_collection_switch_stands_for_all_features() {
    let h = harness();
    let privacy = &h.context.privacy;
    privacy.disable([Feature::Analytics]).unwrap();
    privacy.set_data_collection_enabled(false).unwrap();
    assert!(privacy.enabled().is_empty());
    assert!(!privacy.is_data_collection_enabled());

    privacy.enable([Feature::Contacts]).unwrap();
    assert_eq!(privacy.enabled(), [Feature::Contacts].into());
    assert!(privacy.is_data_collection_enabled());

    privacy.set_data_collection_enabled(true).unwrap();
    assert_eq!(privacy.enabled(), Feature::ALL.into());

    privacy.disable(Feature::ALL).unwrap();
    assert!(!privacy.is_data_collection_enabled());
    privacy.set_data_collection_enabled(true).unwrap();
    let restarted = harness_with(test_config(), h.storage.clone());
    assert_eq!(restarted.context.privacy.enabled(), Feature::ALL.into());
}
