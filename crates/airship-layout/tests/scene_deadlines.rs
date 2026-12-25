//! How long a host may let a scene rest.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use airship_layout::environment::Environment;
use airship_layout::model::AirshipLayout;
use airship_layout::scene::{AsyncViewError, InputVerdict, SceneEvent, SceneState};
use serde_json::{Value, json};
use support::form::{form, submit, text};
use support::stage::{Stage, column, with_state};

/// The most seconds that a `Duration` takes from an `f64`.
const LONGEST: f64 = 18_446_744_073_709_549_568.;

fn next(stage: &Stage) -> Option<f64> {
    stage.scene.next_deadline().map(|it| it.as_secs_f64())
}

fn button(identifier: &str, extra: Value) -> Value {
    let mut button = json!({
        "type": "label_button",
        "identifier": identifier,
        "label": { "type": "label", "text": identifier, "text_appearance": { "font_size": 14 } },
    });
    let extra = extra.as_object().unwrap().clone();
    button.as_object_mut().unwrap().extend(extra);
    button
}

fn pager(items: Value) -> Value {
    let items = [
        json!({ "type": "pager", "items": items }),
        button("pause", json!({ "button_click": ["pager_toggle_pause"] })),
    ]
    .map(|view| json!({ "size": { "width": "100%", "height": "auto" }, "view": view }));
    json!({
        "type": "pager_controller", "identifier": "tour",
        "view": { "type": "linear_layout", "direction": "vertical", "items": items },
    })
}

fn page(identifier: &str, delays: &[f64]) -> Value {
    let actions = delays
        .iter()
        .enumerate()
        .map(|(index, delay)| json!({ "identifier": format!("action {index}"), "delay": delay }));
    json!({
        "identifier": identifier,
        "view": { "type": "media", "identifier": "photo", "media_type": "image", "media_fit": "center_inside", "url": "u" },
        "automated_actions": actions.collect::<Value>(),
    })
}

#[test]
fn nothing_is_due_when_nothing_is_timed() {
    let mut stage = Stage::new(button("still", json!({})));
    assert_eq!(next(&stage), None);
    stage.wait(100.);
    assert_eq!(next(&stage), None);
}

#[test]
fn a_page_is_due_until_its_actions_ran() {
    let mut stage = Stage::new(pager(json!([page("one", &[5., 2.])])));
    assert_eq!(next(&stage), Some(2.));
    stage.wait(0.5);
    assert_eq!(next(&stage), Some(1.5));
    stage.wait(1.5);
    assert_eq!(next(&stage), Some(3.));
    stage.wait(3.);
    assert_eq!(next(&stage), None);
}

#[test]
fn a_page_that_stands_still_is_not_due() {
    let mut stage = Stage::new(pager(json!([page("one", &[2.])])));
    stage.tap("pause");
    assert_eq!(next(&stage), None);
    stage.tap("pause");
    assert_eq!(next(&stage), Some(2.));
    stage.send(SceneEvent::MediaLoading(stage.id("photo")));
    assert_eq!(next(&stage), None);
    stage.send(SceneEvent::MediaReady(stage.id("photo")));
    assert_eq!(next(&stage), Some(2.));

    let waiting = Stage::waiting(pager(json!([page("one", &[2.])])));
    assert_eq!(next(&waiting), None, "it is not on screen");
}

/// A deadline that a tick does not reach would wake the host for ever.
#[test]
fn a_tick_up_to_the_deadline_always_reaches_it() {
    for delay in [0.1, 0.3, 1. / 3., 2.7, 1e-9, 86_399.999_999_9] {
        let mut stage = Stage::new(pager(json!([page("one", &[delay])])));
        for part in [0.07, 0.011] {
            stage.wait(delay * part);
        }
        let left = stage.scene.next_deadline().unwrap();
        stage.send(SceneEvent::Tick(left));
        assert_eq!(next(&stage), None, "{delay}");
    }
}

#[test]
fn state_that_expires_is_due() {
    let set = |key: &str, ttl: f64| {
        let action = json!({ "type": "set", "key": key, "value": 1, "ttl_seconds": ttl });
        json!({ "event_handlers": [{ "type": "tap", "state_actions": [action] }] })
    };
    let mut stage = Stage::new(json!({
        "type": "state_controller", "view": button("set", set("a", 4.)),
    }));
    stage.tap("set");
    stage.wait(1.);
    assert_eq!(next(&stage), Some(3.));
    stage.wait(3.);
    assert_eq!(next(&stage), None);

    let mut forever = Stage::new(json!({
        "type": "state_controller", "view": button("set", set("a", LONGEST)),
    }));
    forever.wait(3000.);
    forever.tap("set");
    assert_eq!(forever.state("set")["a"], 1);
}

#[test]
fn checks_of_the_host_are_due_after_their_pauses() {
    let mut stage = Stage::new(form(
        "immediate",
        vec![text("email", "email", true), submit()],
    ));
    assert_eq!(next(&stage), None);
    stage.type_text("email", "a@b.co");
    assert_eq!(next(&stage), Some(1.));
    stage.wait(1.);
    assert_eq!(next(&stage), None, "the host has it");
    stage.answer_check(InputVerdict::Unavailable);
    assert_eq!(next(&stage), Some(3.), "the first retry");
    stage.wait(3.);
    stage.answer_check(InputVerdict::Valid("a@b.co".into()));
    assert_eq!(next(&stage), Some(1.), "the rest of the validation");
    stage.wait(1.);
    assert_eq!(next(&stage), None);
}

#[test]
fn a_form_that_waits_for_a_tap_retries_only_then() {
    let mut stage = Stage::new(form(
        "on_demand",
        vec![text("email", "email", true), submit()],
    ));
    stage.type_text("email", "a@b.co");
    assert_eq!(next(&stage), Some(1.));
    stage.tap("send");
    stage.wait(1.);
    assert_eq!(next(&stage), None, "the host has it");
    stage.answer_check(InputVerdict::Unavailable);
    assert_eq!(next(&stage), Some(1.), "the rest of the validation");
    stage.wait(1.);
    assert_eq!(next(&stage), None);
    stage.take();
    stage.tap("send");
    stage.answer_check(InputVerdict::Valid("a@b.co".into()));
}

fn later(backoff: f64) -> Stage {
    Stage::new(json!({
        "type": "async_view_controller",
        "identifier": "later",
        "placeholder": button("wait", json!({})),
        "request": { "type": "content", "url": "https://example.com" },
        "retry": {
            "max_retries": 3,
            "initial_backoff_seconds": backoff,
            "max_backoff_seconds": backoff,
        },
    }))
}

#[test]
fn a_request_that_failed_is_due_again() {
    let fail = |stage: &mut Stage| {
        stage.send(SceneEvent::AsyncViewFailed {
            controller: stage.id("later"),
            error: AsyncViewError::Server { status: 503 },
        });
    };
    let mut stage = later(7.);
    assert_eq!(next(&stage), None);
    fail(&mut stage);
    assert_eq!(next(&stage), Some(7.));
    stage.wait(7.);
    assert_eq!(next(&stage), None);

    let mut stage = later(LONGEST);
    stage.wait(3000.);
    fail(&mut stage);
    assert!(next(&stage).is_some());
}

fn banner(view: Value) -> SceneState {
    let layout = AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": {
            "type": "banner",
            "duration_seconds": 3,
            "default_placement": {
                "size": { "width": "100%", "height": "auto" },
                "position": { "horizontal": "center", "vertical": "top" },
            },
        },
        "view": view,
    }))
    .unwrap();
    SceneState::new(Arc::new(layout), Environment::default(), "seed")
}

#[test]
fn a_banner_is_due_until_it_is_gone() {
    let mut scene = banner(button("still", json!({})));
    assert_eq!(scene.next_deadline(), None);
    scene.apply(SceneEvent::Displayed);
    scene.apply(SceneEvent::Tick(Duration::from_secs(1)));
    assert_eq!(scene.next_deadline(), Some(Duration::from_secs(2)));
    scene.apply(SceneEvent::Tick(Duration::from_secs(2)));
    assert!(!scene.is_open());
    assert_eq!(scene.next_deadline(), None);
}

#[test]
fn only_the_banner_and_its_pages_wait_while_the_user_holds_it() {
    let action = json!({ "type": "set", "key": "a", "value": 1, "ttl_seconds": 6 });
    let handlers = json!([{ "type": "tap", "state_actions": [action] }]);
    let set = button("set", json!({ "event_handlers": handlers }));
    let view = with_state(column(vec![set, pager(json!([page("one", &[2.])]))]));
    let mut stage = Stage {
        scene: banner(view),
        effects: Vec::new(),
    };
    stage.send(SceneEvent::Displayed);
    stage.tap("set");
    stage.wait(1.);
    assert_eq!(next(&stage), Some(1.), "the page");

    stage.send(SceneEvent::BannerHeld { is_held: true });
    assert_eq!(next(&stage), Some(5.), "the state");
    stage.wait(10.);
    assert_eq!(stage.state("set")["a"], Value::Null);
    assert_eq!(next(&stage), None);

    stage.send(SceneEvent::BannerHeld { is_held: false });
    assert_eq!(next(&stage), Some(1.), "the page goes on");
    stage.wait(1.);
    assert_eq!(next(&stage), Some(1.), "and the banner");
    stage.wait(1.);
    assert!(!stage.scene.is_open());
}
