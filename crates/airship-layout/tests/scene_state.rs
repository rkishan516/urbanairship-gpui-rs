//! Layout state, visibility, overrides, triggers and buttons.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use airship_layout::environment::Environment;
use airship_layout::model::{Rgba, ViewKind};
use airship_layout::report::Cause;
use airship_layout::scene::{SceneEffect, SceneEvent, SceneState};
use serde_json::{Map, Value, json};
use support::stage::{Stage, button, column, key_equals, label, layout, setter, with_state};

fn visible_when(key: &str, value: Value) -> Value {
    json!({
        "visibility": {
            "default": false,
            "invert_when_state_matches": key_equals(key, value),
        }
    })
}

#[test]
fn a_tap_changes_state_and_with_it_what_shows() {
    let mut stage = Stage::new(with_state(column(vec![
        setter("open", "is_open", json!(true)),
        setter("close", "is_open", Value::Null),
        label("details", visible_when("is_open", json!(true))),
    ])));
    assert!(!stage.is_visible("details"));
    stage.tap("open");
    assert!(stage.is_visible("details"));
    stage.tap("close");
    assert!(!stage.is_visible("details"));
}

#[test]
fn initial_state_applies_and_clear_removes_everything() {
    let clear = json!({ "event_handlers": [
        { "type": "tap", "state_actions": [{ "type": "clear" }] }
    ] });
    let mut stage = Stage::new(json!({
        "type": "state_controller",
        "initial_state": { "tab": "news" },
        "view": column(vec![
            label("news", visible_when("tab", json!("news"))),
            button("clear", clear),
        ]),
    }));
    assert!(stage.is_visible("news"));
    stage.tap("clear");
    assert_eq!(stage.state("news")["tab"], Value::Null);
    assert!(!stage.is_visible("news"));
}

#[test]
fn state_with_a_lifetime_ends_by_itself() {
    let action = json!({ "type": "set", "key": "toast", "value": 1, "ttl_seconds": 2 });
    let mut stage = Stage::new(with_state(column(vec![
        button(
            "show",
            json!({ "event_handlers": [{ "type": "tap", "state_actions": [action] }] }),
        ),
        label("toast", visible_when("toast", json!(1))),
    ])));
    stage.tap("show");
    stage.wait(1.9);
    assert!(stage.is_visible("toast"));
    stage.wait(0.1);
    assert!(!stage.is_visible("toast"));
}

#[test]
fn an_answer_in_the_state_can_have_a_lifetime_too() {
    let store =
        |key: &str, ttl: f64| json!({ "type": "set_form_value", "key": key, "ttl_seconds": ttl });
    let actions = [store("short", 2.), store("none", 0.)];
    let mut input = support::form::toggle("agree", false);
    input["event_handlers"] = json!([{ "type": "form_input", "state_actions": actions }]);
    let mut stage = Stage::new(with_state(support::form::form("immediate", vec![input])));
    stage.tap("agree");
    assert_eq!(stage.state("agree")["short"], json!(true));
    stage.wait(2.);
    assert_eq!(stage.state("agree")["short"], Value::Null);
    assert_eq!(
        stage.state("agree")["none"],
        json!(true),
        "0 is no lifetime"
    );
}

#[test]
fn a_nested_controller_keeps_its_state_to_itself() {
    let mut stage = Stage::new(with_state(column(vec![
        label("outside", visible_when("on", json!(true))),
        with_state(column(vec![
            setter("inner", "on", json!(true)),
            label("inside", visible_when("on", json!(true))),
        ])),
    ])));
    stage.tap("inner");
    assert!(stage.is_visible("inside"));
    assert!(!stage.is_visible("outside"));
}

#[test]
fn an_override_replaces_a_property_while_it_matches() {
    let color = |hex: &str| json!({ "default": { "type": "hex", "hex": hex, "alpha": 1 } });
    let mut stage = Stage::new(with_state(column(vec![
        setter("on", "on", json!(true)),
        label(
            "text",
            json!({
                "ref": "greeting",
                "background_color": color("#FFFFFF"),
                "view_overrides": {
                    "text": [{ "when_state_matches": key_equals("on", json!(true)), "value": "changed" }],
                    "background_color": [
                        { "when_state_matches": key_equals("on", json!(true)), "value": color("#FF0000") }
                    ],
                },
            }),
        ),
    ])));
    let id = stage.id("text");
    let text = |stage: &Stage| {
        let ViewKind::Label(label) = &stage.scene.view(id).unwrap().kind else {
            panic!("not a label");
        };
        let content = stage.scene.label(id, label);
        (content.text.to_owned(), content.refs.join(","))
    };
    assert_eq!(text(&stage), ("text".into(), "greeting".into()));
    assert_eq!(stage.scene.background_color(id), Some(Rgba::WHITE));
    stage.tap("on");
    assert_eq!(text(&stage), ("changed".into(), "greeting".into()));
    assert_eq!(
        stage.scene.background_color(id),
        Some(Rgba::opaque(255, 0, 0))
    );
}

#[test]
fn a_trigger_fires_once_until_its_reset_matches() {
    let mut stage = Stage::new(json!({
        "type": "state_controller",
        "view": {
            "type": "container",
            "state_triggers": [{
                "identifier": "count",
                "trigger_when_state_matches": key_equals("step", json!("go")),
                "reset_when_state_matches": key_equals("step", json!("rearm")),
                "on_trigger": { "outcomes": [
                    { "type": "airship_action", "actions": { "fired": true } }
                ] },
            }],
            "items": [{
                "position": { "horizontal": "center", "vertical": "center" },
                "size": { "width": "100%", "height": "100%" },
                "view": column(vec![
                    setter("go", "step", json!("go")),
                    setter("pause", "step", json!("pause")),
                    setter("rearm", "step", json!("rearm")),
                ]),
            }],
        },
    }));
    stage.tap("go");
    assert_eq!(stage.take_actions().len(), 1);
    stage.tap("pause");
    stage.tap("go");
    assert_eq!(stage.take_actions().len(), 0, "still disarmed");
    stage.tap("rearm");
    stage.tap("go");
    assert_eq!(stage.take_actions().len(), 1);
}

#[test]
fn a_trigger_is_looked_at_only_when_the_state_changes() {
    let mut go = setter("go", "step", json!("go"));
    go["state_triggers"] = json!([{
        "identifier": "both",
        "trigger_when_state_matches": key_equals("step", json!("go")),
        "reset_when_state_matches": key_equals("step", json!("go")),
        "on_trigger": { "outcomes": [
            { "type": "airship_action", "actions": { "fired": true } }
        ] },
    }]);
    let mut stage = Stage::new(with_state(go));
    stage.tap("go");
    assert_eq!(stage.take_actions().len(), 1);
    stage.wait(1.0);
    stage.tap("go");
    assert_eq!(stage.take_actions().len(), 0, "the state is the same");
}

#[test]
fn triggers_that_cause_each_other_come_to_rest() {
    let flip = |from: bool| {
        json!({
            "identifier": format!("from {from}"),
            "trigger_when_state_matches": key_equals("side", json!(from)),
            "reset_when_state_matches": key_equals("side", json!(!from)),
            "on_trigger": { "state_actions": [{ "type": "set", "key": "side", "value": !from }] },
        })
    };
    let mut start = setter("start", "side", json!(true));
    start["state_triggers"] = json!([flip(true), flip(false)]);
    let mut stage = Stage::new(with_state(start));
    stage.tap("start");
    // Still answers, and that is all there is to ask of such a layout.
    assert!(stage.scene.is_open());
}

#[test]
fn a_button_reports_then_acts_then_dismisses_the_scene() {
    let mut stage = Stage::new(button(
        "buy",
        json!({
            "button_click": ["dismiss"],
            "actions": {
                "add_tags": "buyer",
                "share": "x",
                "platform_action_overrides": { "web": { "share": null }, "ios": { "add_tags": "no" } },
            },
            "reporting_metadata": { "price": 3 },
        }),
    ));
    stage.wait(2.5);
    stage.tap("buy");
    let effects = stage.take();
    assert_eq!(effects[0], SceneEffect::ClearFocus);
    let SceneEffect::Report { report, context } = &effects[1] else {
        panic!("{:?}", effects[1]);
    };
    assert_eq!(report.event_type(), "in_app_button_tap");
    assert_eq!(
        report.body(),
        json!({ "button_identifier": "buy", "reporting_metadata": { "price": 3 } })
    );
    assert_eq!(context.button_identifier.as_deref(), Some("buy"));
    assert_eq!(context.to_json(), Map::new(), "the web SDK names no button");
    assert_eq!(effects[2], SceneEffect::Dismiss { cancel: false });
    let SceneEffect::RunActions { actions, .. } = &effects[3] else {
        panic!("{:?}", effects[3]);
    };
    assert_eq!(
        Value::Object(actions.clone()),
        json!({ "add_tags": "buyer" })
    );
    let SceneEffect::Report { report, .. } = &effects[4] else {
        panic!("{:?}", effects[4]);
    };
    assert_eq!(
        report.body(),
        json!({ "resolution": {
            "type": "user_dismissed", "display_time": "2.500"
        } })
    );
    assert_eq!(effects.len(), 5);

    stage.tap("buy");
    assert_eq!(stage.take(), []);
    assert!(!stage.scene.is_open());
}

#[test]
fn the_cancel_behaviour_also_cancels_the_schedule() {
    let mut stage = Stage::new(button("never", json!({ "button_click": ["cancel"] })));
    stage.tap("never");
    assert!(
        stage
            .effects
            .contains(&SceneEffect::Dismiss { cancel: true })
    );
}

#[test]
fn the_host_can_dismiss_and_open_links() {
    let mut stage = Stage::new(label("text", json!({})));
    stage.send(SceneEvent::LinkTapped("https://example.com".into()));
    assert_eq!(
        stage.take(),
        [SceneEffect::OpenUrl("https://example.com".into())]
    );
    stage.send(SceneEvent::DismissRequested(
        airship_layout::report::Resolution::UserDismissed,
    ));
    assert_eq!(stage.take_report_types(), ["in_app_resolution"]);
}

#[test]
fn a_banner_times_out() {
    let layout = airship_layout::model::AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": {
            "type": "banner",
            "duration_seconds": 7,
            "default_placement": {
                "position": { "horizontal": "center", "vertical": "top" },
                "size": { "width": "100%", "height": "auto" },
            },
        },
        "view": label("hello", json!({})),
    }))
    .unwrap();
    let mut scene = SceneState::new(Arc::new(layout), Environment::default(), "");
    let seconds = std::time::Duration::from_secs;
    // Time off screen does not count.
    assert_eq!(scene.apply(SceneEvent::Tick(seconds(60))), []);
    scene.apply(SceneEvent::Displayed);
    assert_eq!(scene.apply(SceneEvent::Tick(seconds(6))), []);
    let effects = scene.apply(SceneEvent::Tick(seconds(1)));
    assert_eq!(effects, [SceneEffect::Dismiss { cancel: false }]);
    let effects = scene.apply(SceneEvent::Gone);
    let SceneEffect::Report { report, .. } = &effects[0] else {
        panic!("{effects:?}");
    };
    assert_eq!(
        report.body(),
        json!({ "resolution": { "type": "user_dismissed", "display_time": "7.000" } })
    );
}

/// The Web SDK 2.25.2 reports the end 302 to 316 ms after the click, and counts
/// that time.
#[test]
fn a_scene_reports_its_end_when_it_has_left_the_screen() {
    let close = |id: &str| button(id, json!({ "button_click": ["dismiss"] }));
    let mut stage = Stage::new(column(vec![close("close"), close("other")]));
    stage.lingers = true;
    stage.wait(2.);
    stage.tap("close");
    assert_eq!(stage.take_report_types(), ["in_app_button_tap"]);
    assert!(!stage.scene.is_open());
    assert_eq!(stage.scene.next_deadline(), None);

    stage.wait(0.3);
    stage.tap("other");
    assert_eq!(stage.take(), [], "nothing happens on the way out");

    stage.send(SceneEvent::Gone);
    assert_eq!(
        stage.take_reports(),
        [json!(["in_app_resolution", { "resolution": {
            "type": "user_dismissed", "display_time": "2.300",
        } }])]
    );
    stage.send(SceneEvent::Gone);
    assert_eq!(stage.take(), [], "reported once");
}

#[test]
fn a_scene_that_is_taken_away_counts_as_dismissed_by_the_user() {
    let mut stage = Stage::new(label("text", json!({})));
    stage.wait(2.);
    stage.send(SceneEvent::Gone);
    assert!(!stage.scene.is_open());
    let [SceneEffect::Report { report, context }] = &stage.take()[..] else {
        panic!("only the end is reported");
    };
    assert_eq!(
        report.body(),
        json!({ "resolution": { "type": "user_dismissed", "display_time": "2.000" } })
    );
    assert_eq!(context.cause, Cause::User);
}

#[test]
fn a_label_reacts_to_taps_only_with_a_handler() {
    let handler = json!({ "event_handlers": [
        { "type": "tap", "state_actions": [{ "type": "set", "key": "hit", "value": 1 }] }
    ] });
    let mut stage = Stage::new(with_state(column(vec![
        label("plain", json!({})),
        label("live", handler),
    ])));
    assert!(!stage.scene.is_tappable(stage.id("plain")));
    assert!(stage.scene.is_tappable(stage.id("live")));
    stage.tap("live");
    assert_eq!(stage.state("plain")["hit"], json!(1));
    assert_eq!(stage.take_report_types(), Vec::<String>::new());
}

#[test]
fn events_for_unknown_views_do_nothing() {
    let foreign = Stage::new(button("foreign", json!({ "button_click": ["dismiss"] })));
    let mut stage = Stage::new(label("text", json!({})));
    let id = foreign.id("foreign");
    for event in [
        SceneEvent::Tapped(id),
        SceneEvent::TextChanged {
            input: id,
            text: "x".into(),
        },
        SceneEvent::OptionSelected {
            dropdown: id,
            index: 9,
        },
        SceneEvent::PagerTapped {
            pager: id,
            x: 0.5,
            y: 0.5,
        },
        SceneEvent::MediaLoading(id),
        SceneEvent::AsyncViewLoaded {
            controller: id,
            content: json!(3),
        },
    ] {
        stage.send(event);
    }
    assert_eq!(stage.take(), []);
}

#[test]
fn shuffled_items_keep_their_order_for_one_seed_and_obey_order() {
    let items: Vec<_> = (0..6)
        .map(|index| {
            let mut item = json!({
                "size": { "width": "auto", "height": "auto" },
                "view": label(&index.to_string(), json!({})),
            });
            if index == 2 {
                item["config"] = json!({ "order": -1 });
            }
            item
        })
        .collect();
    let view = json!({
        "type": "linear_layout", "identifier": "list", "direction": "vertical",
        "randomize_children": true, "items": items,
    });
    let order = |seed: &str| {
        let shared = Arc::new(layout(view.clone()));
        let root = shared.view.id;
        SceneState::new(shared, Environment::default(), seed).item_order(root)
    };
    assert_eq!(order("a"), order("a"));
    assert!(["b", "c", "d"].iter().any(|seed| order(seed) != order("a")));
    assert_eq!(order("a")[0], 2, "a lower order comes first");
    let mut all = order("a");
    all.sort_unstable();
    assert_eq!(all, [0, 1, 2, 3, 4, 5]);
}

#[test]
fn actions_say_whether_the_user_is_behind_them() {
    let causes = |stage: &mut Stage| -> Vec<Cause> {
        let effects = stage.take().into_iter();
        let causes = effects.filter_map(|it| match it {
            SceneEffect::RunActions { context, .. } => Some(context.cause),
            _ => None,
        });
        causes.collect()
    };
    let acts = json!({ "actions": { "share": "x" } });
    let words = label(
        "words",
        json!({ "event_handlers": [{ "type": "tap", "actions": { "share": "x" } }] }),
    );
    let page = json!({
        "identifier": "one",
        "view": words,
        "display_actions": { "share": "x" },
        "automated_actions": [{ "identifier": "later", "delay": 1, "actions": { "share": "x" } }],
    });
    let pager = json!({
        "type": "pager",
        "items": [page],
        "gestures": [{
            "identifier": "anywhere", "type": "tap", "location": "any", "behavior": acts,
        }],
    });
    let pages = json!({ "type": "pager_controller", "identifier": "tour", "view": pager });
    let mut set = setter("set", "is_set", json!(true));
    set["state_triggers"] = json!([{
        "identifier": "follows",
        "trigger_when_state_matches": key_equals("is_set", json!(true)),
        "on_trigger": acts,
    }]);
    let scene = with_state(column(vec![pages, button("buy", acts), set]));

    let mut stage = Stage::waiting(scene);
    stage.send(SceneEvent::Displayed);
    assert_eq!(causes(&mut stage), [Cause::Scene], "the page came up");
    stage.wait(1.);
    assert_eq!(causes(&mut stage), [Cause::Scene], "the page went on");
    for name in ["buy", "words", "set"] {
        stage.tap(name);
        assert_eq!(causes(&mut stage), [Cause::User], "{name}");
    }
    let pager = stage.id("pager");
    stage.send(SceneEvent::PagerTapped {
        pager,
        x: 0.5,
        y: 0.5,
    });
    assert_eq!(causes(&mut stage), [Cause::User], "a gesture");
}
