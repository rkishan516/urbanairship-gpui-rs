//! The exact bodies that follow a message through its life.

mod common;

use airship_automation::{
    DisplayOutcome, Form, FormAnswer, FormAnswers, InAppReporter, PageSwipe, PageView, Resolution,
};
use airship_core::{MemoryStorage, Permission, PermissionStatus};
use common::*;
use futures::FutureExt;
use serde_json::{Value, json};

/// Shows a message, and hands over its reporter before anything was reported.
async fn showing(extra: Value) -> (Device, InAppReporter) {
    let device = Device::with(json!([modal("m", extra)])).await;
    device.custom_event("go").await;
    let reporter = device.screen.last().reporter.clone();
    (device, reporter)
}

/// The one report since the last look, without what is the same for all of them.
async fn reported(device: &Device) -> (String, Value, Value) {
    settle().await;
    let mut reports = device.reports.take();
    assert_eq!(reports.len(), 1, "{reports:?}");
    let (event_type, mut body) = reports.remove(0);
    let members = body.as_object_mut().expect("a body");
    assert_eq!(members.remove("id"), Some(json!({"message_id": "m"})));
    assert_eq!(members.remove("source"), Some(json!("urban-airship")));
    let context = members.remove("context").expect("a context");
    (event_type, body, context)
}

#[tokio::test]
async fn a_flush_ends_when_the_reports_made_before_it_are_handed_over() {
    let (device, reporter) = showing(json!({})).await;
    let disk = device.reports.disk.clone().lock_owned().await;
    reporter.displayed();
    let mut flush = tokio::spawn(device.automation.flush());
    settle().await;
    assert!((&mut flush).now_or_never().is_none());
    assert_eq!(device.reports.take(), []);
    drop(disk);
    flush.await.unwrap().unwrap();
    assert_eq!(device.reports.take().len(), 1);
}

#[test]
fn a_flush_works_from_any_executor() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let device = {
        let _inside = runtime.enter();
        Device::new(MemoryStorage::default())
    };
    futures::executor::block_on(device.automation.flush()).unwrap();
}

#[tokio::test]
async fn a_display_tells_who_asked_for_it() {
    let (device, reporter) = showing(json!({
        "campaigns": {"categories": ["news"]},
        "reporting_context": {"content_types": ["survey"]},
    }))
    .await;
    reporter.displayed();
    settle().await;
    let reports = device.reports.take();
    let session = reports[0].1["context"]["display"]["trigger_session_id"].clone();
    assert!(session.is_string());
    let body = json!({
        "id": {"message_id": "m", "campaigns": {"categories": ["news"]}},
        "source": "urban-airship",
        "context": {
            "reporting_context": {"content_types": ["survey"]},
            "display": {
                "trigger_session_id": session,
                "is_first_display": true,
                "is_first_display_trigger_session": true,
            },
        },
    });
    assert_eq!(reports, [("in_app_display".into(), body)]);

    device.screen.finish().await;
    device.custom_event("go").await;
    device.screen.last().reporter.displayed();
    settle().await;
    let display = &device.reports.take()[0].1["context"]["display"];
    assert_ne!(display["trigger_session_id"], session);
    assert_eq!(display["is_first_display"], false);
    assert_eq!(display["is_first_display_trigger_session"], true);
}

#[tokio::test]
async fn resolutions() {
    let button = Resolution::ButtonClick { id: "yes".into() };
    for (resolution, expected) in [
        (
            button,
            json!({"type": "button_click", "button_id": "yes", "display_time": "2.000"}),
        ),
        (
            Resolution::MessageClick,
            json!({"type": "message_click", "display_time": "2.000"}),
        ),
        (
            Resolution::UserDismissed,
            json!({"type": "user_dismissed", "display_time": "2.000"}),
        ),
        (
            Resolution::TimedOut,
            json!({"type": "timed_out", "display_time": "2.000"}),
        ),
    ] {
        let (device, reporter) = showing(json!({})).await;
        reporter.displayed();
        device.pass(2).await;
        device.reports.take();
        reporter.resolved(resolution);
        reporter.resolved(Resolution::UserDismissed);
        let (event_type, body, _) = reported(&device).await;
        assert_eq!(event_type, "in_app_resolution");
        assert_eq!(body, json!({ "resolution": expected }));
    }
}

#[tokio::test]
async fn taps() {
    let (device, reporter) = showing(json!({})).await;
    let metadata = json!({"k": 1});
    reporter.button_tapped("b", Some(&metadata));
    let expected = json!({"button_identifier": "b", "reporting_metadata": {"k": 1}});
    let (event_type, body, context) = reported(&device).await;
    assert_eq!((event_type.as_str(), body), ("in_app_button_tap", expected));
    assert_eq!(context, json!({}));

    reporter.gesture("g", None);
    let (event_type, body, _) = reported(&device).await;
    assert_eq!(event_type, "in_app_gesture");
    assert_eq!(body, json!({"gesture_identifier": "g"}));

    reporter.page_action("a", None);
    let (event_type, body, _) = reported(&device).await;
    assert_eq!(event_type, "in_app_page_action");
    assert_eq!(body, json!({"action_identifier": "a"}));

    reporter.permission_result(
        &Permission::DisplayNotifications,
        PermissionStatus::NotDetermined,
        PermissionStatus::Granted,
    );
    let (event_type, body, _) = reported(&device).await;
    assert_eq!(event_type, "in_app_permission_result");
    let expected = json!({"permission": "display_notifications",
        "starting_permission_status": "not_determined", "ending_permission_status": "granted"});
    assert_eq!(body, expected);
}

fn page(index: usize, is_completed: bool) -> PageView {
    PageView {
        pager_identifier: "pager".into(),
        page_identifier: format!("page {index}"),
        page_index: index,
        page_count: 2,
        is_completed,
    }
}

#[tokio::test]
async fn pages() {
    let (device, reporter) = showing(json!({})).await;
    reporter.page_viewed(&page(0, false));
    let (event_type, body, context) = reported(&device).await;
    assert_eq!(event_type, "in_app_page_view");
    assert_eq!(
        body,
        json!({"pager_identifier": "pager", "page_index": 0, "page_count": 2,
            "viewed_count": 1, "page_identifier": "page 0", "completed": false})
    );
    assert_eq!(
        context,
        json!({"pager": {"identifier": "pager", "completed": false, "count": 1,
            "page_identifier": "page 0", "page_index": 0, "page_history": []}})
    );

    device.pass(3).await;
    reporter.page_swiped(&PageSwipe {
        pager_identifier: "pager".into(),
        from_page_identifier: "page 0".into(),
        from_page_index: 0,
        to_page_identifier: "page 1".into(),
        to_page_index: 1,
    });
    let (event_type, body, _) = reported(&device).await;
    assert_eq!(event_type, "in_app_page_swipe");
    assert_eq!(
        body,
        json!({"pager_identifier": "pager", "to_page_index": 1, "to_page_identifier": "page 1",
            "from_page_index": 0, "from_page_identifier": "page 0"})
    );

    reporter.page_viewed(&page(1, true));
    settle().await;
    let reports = device.reports.take();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].0, "in_app_pager_completed");
    assert_eq!(reports[0].1["page_identifier"], "page 1");
    assert_eq!(reports[0].1["page_index"], 1);
    assert_eq!(reports[1].0, "in_app_page_view");
    assert_eq!(reports[1].1["completed"], true);
    assert_eq!(
        reports[1].1["context"]["pager"]["page_history"],
        json!([{"page_identifier": "page 0", "page_index": 0, "display_time": "3.000"}])
    );

    // Going back does not undo the completion, nor report it again.
    device.pass(1).await;
    reporter.page_viewed(&page(0, false));
    let (_, body, context) = reported(&device).await;
    assert_eq!(body["viewed_count"], 2);
    assert_eq!(body["completed"], true);
    assert_eq!(context["pager"]["count"], 2);

    device.pass(4).await;
    reporter.resolved(Resolution::UserDismissed);
    settle().await;
    let reports = device.reports.take();
    assert_eq!(reports[0].0, "in_app_resolution");
    assert_eq!(reports[1].0, "in_app_pager_summary");
    assert_eq!(reports[1].1["pager_identifier"], "pager");
    assert_eq!(
        reports[1].1["viewed_pages"],
        json!([
            {"page_identifier": "page 0", "page_index": 0, "display_time": "3.000"},
            {"page_identifier": "page 1", "page_index": 1, "display_time": "1.000"},
            {"page_identifier": "page 0", "page_index": 0, "display_time": "4.000"},
        ])
    );
}

#[tokio::test]
async fn forms() {
    let (device, reporter) = showing(json!({})).await;
    let form = |response_type: Option<&str>| Form {
        identifier: "f".into(),
        response_type: response_type.map(Into::into),
    };
    reporter.form_displayed(form(None));
    let (event_type, body, context) = reported(&device).await;
    assert_eq!(event_type, "in_app_form_display");
    assert_eq!(body, json!({"form_identifier": "f", "form_type": "form"}));
    assert_eq!(
        context,
        json!({"form": {"identifier": "f", "type": "form", "submitted": false}})
    );

    let answers = |answers: Vec<(&str, FormAnswer)>, score_id: Option<&str>| FormAnswers {
        score_id: score_id.map(Into::into),
        answers: answers.into_iter().map(|(id, a)| (id.into(), a)).collect(),
    };
    let nested = FormAnswer::Nested {
        is_nps: true,
        response_type: None,
        form: answers(vec![("s", FormAnswer::Score(json!(9)))], Some("s")),
    };
    let given = answers(
        vec![
            (
                "many",
                FormAnswer::MultipleChoice(vec![json!("a"), json!(2)]),
            ),
            ("one", FormAnswer::SingleChoice(json!("b"))),
            ("on", FormAnswer::Toggle(true)),
            ("text", FormAnswer::Text("hi".into())),
            ("secret", FormAnswer::RedactedText),
            ("email", FormAnswer::Email("a@b.test".into())),
            ("sms", FormAnswer::Sms("15550100".into())),
            ("inner", nested),
        ],
        None,
    );
    reporter.form_submitted(form(Some("user_feedback")), &given);
    let (event_type, body, context) = reported(&device).await;
    assert_eq!(event_type, "in_app_form_result");
    let children = json!({
        "many": {"type": "multiple_choice", "value": ["a", 2]},
        "one": {"type": "single_choice", "value": "b"},
        "on": {"type": "toggle", "value": true},
        "text": {"type": "text_input", "value": "hi"},
        "secret": {"type": "text_input", "value": "REDACTED", "is_redacted": true},
        "email": {"type": "email_input", "value": "a@b.test"},
        "sms": {"type": "sms_input", "value": "15550100"},
        "inner": {"type": "nps", "response_type": "nps", "score_id": "s",
            "children": {"s": {"type": "score", "value": 9}}},
    });
    assert_eq!(
        body,
        json!({"forms": {"f": {
            "type": "form", "response_type": "user_feedback", "children": children}}})
    );
    assert_eq!(
        context["form"],
        json!({"identifier": "f", "type": "form", "submitted": true,
            "response_type": "user_feedback"})
    );

    reporter.form_displayed(form(Some("nps")));
    let (_, body, _) = reported(&device).await;
    assert_eq!(
        body,
        json!({"form_identifier": "f", "form_type": "nps", "form_response_type": "nps"})
    );
}

#[tokio::test]
async fn the_response_type_alone_says_what_kind_of_form_was_submitted() {
    let (device, reporter) = showing(json!({})).await;
    let feedback = json!({"type": "form", "response_type": "user_feedback", "children": {}});
    let nps = json!({"type": "nps", "response_type": "nps", "score_id": "s", "children": {}});
    let cases = [
        (None, None, Some(&feedback)),
        (Some("feedback"), None, Some(&feedback)),
        (Some("feedback"), Some("s"), Some(&feedback)),
        (Some("nps"), Some("s"), Some(&nps)),
        (Some("nps"), None, None),
    ];
    for (response_type, score_id, expected) in cases {
        let form = Form {
            identifier: "f".into(),
            response_type: response_type.map(Into::into),
        };
        let answers = FormAnswers {
            score_id: score_id.map(Into::into),
            answers: vec![],
        };
        reporter.form_displayed(form.clone());
        let (_, body, _) = reported(&device).await;
        assert_eq!(body["form_response_type"], json!(response_type));

        reporter.form_submitted(form, &answers);
        settle().await;
        let results = device.reports.take();
        let result = results.first().map(|(_, body)| &body["forms"]["f"]);
        assert_eq!(result, expected, "{response_type:?} {score_id:?}");

        reporter.button_tapped("send", None);
        let (_, _, context) = reported(&device).await;
        assert_eq!(context["form"]["submitted"], json!(true));
        assert_eq!(context["form"]["response_type"], json!(response_type));
    }
}

#[tokio::test]
async fn a_schedule_can_forbid_events_but_impressions_still_count() {
    let extra = json!({"product_id": "p", "reporting_context": {"r": 1}});
    let mut schedule = modal("m", extra);
    schedule["message"]["reporting_enabled"] = json!(false);
    let device = Device::with(json!([schedule])).await;
    device.custom_event("go").await;
    let reporter = device.screen.last().reporter.clone();
    reporter.displayed();
    reporter.resolved(Resolution::UserDismissed);
    settle().await;
    assert_eq!(device.reports.take(), []);
    let usage = device.reports.usage.lock().clone();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].usage_type, "in_app_experience_impression");
    assert_eq!(usage[0].product, "p");
    assert_eq!(usage[0].entity_id, "m");
    assert_eq!(usage[0].reporting_context, Some(json!({"r": 1})));
    assert_eq!(usage[0].contact_id.as_ref().unwrap().as_str(), "a contact");
}

#[tokio::test]
async fn an_embedded_message_counts_as_seen_twice_after_half_an_hour() {
    let device = Device::with(json!([embedded("e", json!({"product_id": "p"}))])).await;
    let shelf = device.automation.embedded_messages("home");
    let impressions = || device.reports.usage.lock().len();
    device.custom_event("go").await;
    let message = shelf.borrow()[0].clone();
    message.displayed();
    settle().await;
    assert_eq!(impressions(), 1);
    device.pass(30 * 60).await;
    message.displayed();
    settle().await;
    assert_eq!(impressions(), 1);
    device.pass(1).await;
    message.displayed();
    settle().await;
    assert_eq!(impressions(), 2);
    message.dismiss(DisplayOutcome::Finished);
    settle().await;
    device.custom_event("go").await;
    let message = shelf.borrow()[0].clone();
    message.displayed();
    settle().await;
    assert_eq!(impressions(), 3, "it was triggered anew");
}
