//! Layout state, visibility, overrides, triggers and buttons.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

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
fn a_nested_controller_shares_its_state_with_what_is_outside() {
    let mut stage = Stage::new(with_state(column(vec![
        label("outside", visible_when("on", json!(true))),
        with_state(column(vec![
            setter("inner", "on", json!(true)),
            label("inside", visible_when("on", json!(true))),
        ])),
    ])));
    stage.tap("inner");
    assert!(stage.is_visible("inside"));
    assert!(stage.is_visible("outside"));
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

/// Buttons that set `x` or `z`, and a trigger that waits for `x` to be 1.
fn waiting_for_one(reset: Option<Value>) -> Stage {
    let set = |key: &str, value: i32| json!({ "type": "set", "key": key, "value": value });
    let sets = |name: &str, actions: Value| {
        let on_tap = json!([{ "type": "tap", "state_actions": actions }]);
        button(name, json!({ "event_handlers": on_tap }))
    };
    let mut views = column(vec![
        sets("x=1", json!([set("x", 1)])),
        sets("x=2", json!([set("x", 2)])),
        sets("x=3", json!([set("x", 3)])),
        sets("z=1", json!([set("z", 1)])),
        sets("z=2", json!([set("z", 2)])),
        sets("x=1, x=2", json!([set("x", 1), set("x", 2)])),
        sets("x=2, x=1", json!([set("x", 2), set("x", 1)])),
    ]);
    views["state_triggers"] = json!([{
        "identifier": "one",
        "trigger_when_state_matches": key_equals("x", json!(1)),
        "reset_when_state_matches": reset,
        "on_trigger": { "outcomes": [
            { "type": "airship_action", "actions": { "fired": true } }
        ] },
    }]);
    Stage::new(with_state(views))
}

/// The buttons to tap, each with how often the trigger fires then.
type Taps = &'static [(&'static str, usize)];

/// Played on Web SDK 2.25.2 with the same taps.
#[test]
fn a_trigger_fires_whenever_the_state_comes_to_match() {
    let on = |key: &str, value: i32| Some(key_equals(key, json!(value)));
    let cases: [(Option<Value>, Taps); 5] = [
        (
            None,
            &[("x=1", 1), ("x=1", 0), ("z=1", 0), ("x=2", 0), ("x=1", 1)],
        ),
        (
            None,
            &[("x=1, x=2", 0), ("x=1", 1), ("x=2, x=1", 0), ("z=1", 0)],
        ),
        (
            on("x", 3),
            &[("x=1", 1), ("x=2", 0), ("x=1", 1), ("x=3", 0), ("x=1", 1)],
        ),
        // The reset lets it fire again although `x` never changed, but only
        // once the reset is over.
        (
            on("z", 1),
            &[("x=1", 1), ("z=1", 0), ("z=2", 1), ("z=1", 0), ("x=2", 0)],
        ),
        (
            on("z", 1),
            &[("z=1", 0), ("x=1", 0), ("x=2", 0), ("x=1", 0), ("z=2", 1)],
        ),
    ];
    for (reset, taps) in cases {
        let mut stage = waiting_for_one(reset.clone());
        for (index, (name, fired)) in taps.iter().enumerate() {
            stage.tap(name);
            let count = stage.take_actions().len();
            assert_eq!(count, *fired, "reset {reset:?}, tap {index} on {name}");
        }
    }
}

#[test]
fn a_tap_that_closes_the_scene_still_fires_its_triggers() {
    let mut bye = button(
        "bye",
        json!({
            "button_click": ["dismiss"],
            "event_handlers": [{
                "type": "tap",
                "state_actions": [{ "type": "set", "key": "x", "value": 1 }],
            }],
        }),
    );
    bye["state_triggers"] = json!([{
        "identifier": "one",
        "trigger_when_state_matches": key_equals("x", json!(1)),
        "on_trigger": { "outcomes": [
            { "type": "airship_action", "actions": { "fired": true } }
        ] },
    }]);
    let mut stage = Stage::new(with_state(bye));
    stage.tap("bye");
    assert_eq!(stage.take_actions().len(), 1);
}

fn action(name: &str) -> Value {
    json!({ "type": "airship_action", "actions": { name: true } })
}

fn set(key: &str, value: i32) -> Value {
    json!({ "type": "state_action", "action": { "type": "set", "key": key, "value": value } })
}

fn when_state(matches: Value, outcomes: Value) -> Value {
    json!({
        "identifier": format!("{matches}"),
        "trigger_when_state_matches": matches,
        "on_trigger": { "outcomes": outcomes },
    })
}

fn with_triggers(mut view: Value, triggers: Vec<Value>) -> Stage {
    view["state_triggers"] = triggers.into();
    Stage::waiting(with_state(view))
}

/// Played on Web SDK 2.25.2.
#[test]
fn a_trigger_runs_its_outcomes_or_else_its_state_actions() {
    let sets = |value: i32| json!([{ "type": "set", "key": "x", "value": value }]);
    for (on_trigger, told, x) in [
        (
            json!({ "outcomes": [action("a")] }),
            &["a"][..],
            json!(null),
        ),
        (
            json!({ "outcomes": [{ "type": "dismiss" }] }),
            &["dismiss"],
            json!(null),
        ),
        (json!({ "state_actions": sets(1) }), &[], json!(1)),
        (
            json!({ "outcomes": [set("x", 2)], "state_actions": sets(1) }),
            &[],
            json!(2),
        ),
        (
            json!({ "outcomes": [], "state_actions": sets(1) }),
            &[],
            json!(null),
        ),
        (json!({ "button_click": ["dismiss"] }), &[], json!(null)),
        (
            json!({ "behaviors": ["dismiss"], "state_actions": sets(1) }),
            &[],
            json!(1),
        ),
        (json!({ "actions": { "a": 1 } }), &[], json!(null)),
        (
            json!({ "actions": [{ "a": 1 }], "state_actions": sets(1) }),
            &[],
            json!(1),
        ),
    ] {
        let mut go = setter("go", "step", json!(1));
        go["state_triggers"] = json!([{
            "identifier": "t",
            "trigger_when_state_matches": key_equals("step", json!(1)),
            "on_trigger": on_trigger,
        }]);
        let mut stage = Stage::new(with_state(go));
        stage.tap("go");
        let found = take_told(&mut stage);
        let found: Vec<&str> = found
            .iter()
            .map(String::as_str)
            .filter(|it| !it.contains("in_app"))
            .collect();
        assert_eq!(found, told, "{on_trigger}");
        assert_eq!(stage.state("go")["x"], x, "{on_trigger}");
    }
}

/// Everything since the last look: reports by type, and actions by name.
fn take_told(stage: &mut Stage) -> Vec<String> {
    let told = stage.take().into_iter().filter_map(|it| match it {
        SceneEffect::Report { report, .. } => Some(report.event_type().to_owned()),
        SceneEffect::RunActions { actions, .. } => {
            Some(actions.keys().cloned().collect::<Vec<_>>().join("+"))
        }
        SceneEffect::Dismiss { .. } => Some("dismiss".to_owned()),
        _ => None,
    });
    told.collect()
}

/// Played on Web SDK 2.25.2, which reports one end for each of these.
#[test]
fn what_follows_from_a_dismissal_still_runs() {
    let dismiss = || json!({ "type": "dismiss" });
    let is = |key: &str, value: i32| key_equals(key, json!(value));
    let cases = [
        (
            "the rest of the list, and a trigger that it sets off",
            vec![
                when_state(
                    is("x", 1),
                    json!([dismiss(), action("one"), set("y", 1), action("two")]),
                ),
                when_state(is("y", 1), json!([action("three")])),
            ],
            vec!["dismiss", "one", "two", "three"],
        ),
        (
            "a chain with more dismissals in it",
            vec![
                when_state(is("x", 1), json!([dismiss(), set("x", 2)])),
                when_state(is("x", 2), json!([action("two"), dismiss(), set("x", 3)])),
                when_state(is("x", 3), json!([action("three")])),
            ],
            vec!["dismiss", "two", "three"],
        ),
    ];
    for (name, triggers, expected) in cases {
        let mut stage = with_triggers(setter("go", "x", json!(1)), triggers);
        stage.lingers = true;
        stage.send(SceneEvent::Displayed);
        stage.take();
        stage.tap("go");
        stage.send(SceneEvent::Gone);
        let expected: Vec<_> = ["in_app_button_tap"]
            .into_iter()
            .chain(expected)
            .chain(["in_app_resolution"])
            .collect();
        assert_eq!(take_told(&mut stage), expected, "{name}");
    }
}

/// Played on Web SDK 2.25.2: a scene that closes itself at once was displayed.
#[test]
fn a_scene_that_a_trigger_closes_at_open_is_displayed_first() {
    let closes = |set_off_by: Value| when_state(set_off_by, json!([{ "type": "dismiss" }]));
    let is_new = json!({ "not": key_equals("x", json!(1)) });
    let cases = [
        vec![closes(is_new.clone())],
        vec![
            when_state(is_new, json!([set("x", 1)])),
            closes(key_equals("x", json!(1))),
        ],
    ];
    for triggers in cases {
        let mut stage = with_triggers(label("words", json!({})), triggers);
        assert!(stage.scene.is_open());
        stage.send(SceneEvent::Displayed);
        assert_eq!(
            take_told(&mut stage),
            ["in_app_display", "dismiss", "in_app_resolution"]
        );
    }
}

/// Played on Web SDK 2.25.2.
#[test]
fn time_still_changes_the_state_while_the_scene_leaves() {
    let brief = json!({ "type": "state_action", "action": {
        "type": "set", "key": "brief", "value": 1, "ttl_seconds": 0.3,
    } });
    let is_over = json!({ "and": [
        key_equals("closed", json!(1)),
        { "key": "brief", "value": { "is_present": false } },
    ] });
    let mut stage = with_triggers(
        setter("go", "x", json!(1)),
        vec![
            when_state(
                key_equals("x", json!(1)),
                json!([brief, { "type": "dismiss" }, set("closed", 1)]),
            ),
            when_state(is_over, json!([action("over")])),
        ],
    );
    stage.lingers = true;
    stage.send(SceneEvent::Displayed);
    stage.tap("go");
    stage.take();
    assert_eq!(
        stage.scene.next_deadline(),
        Some(Duration::from_millis(300))
    );
    stage.wait(0.3);
    assert_eq!(take_told(&mut stage), ["over"]);
}

/// A circle never ends on the web. Here it stops where it has been before.
#[test]
fn triggers_that_cause_each_other_come_to_rest() {
    let flip = |from: i32, to: i32| {
        json!({
            "identifier": format!("from {from}"),
            "trigger_when_state_matches": key_equals("side", json!(from)),
            "reset_when_state_matches": key_equals("side", json!(to)),
            "on_trigger": { "outcomes": [
                { "type": "airship_action", "actions": { "flipped": true } },
                { "type": "state_action", "action": { "type": "set", "key": "side", "value": to } },
            ] },
        })
    };
    let mut start = setter("start", "side", json!(1));
    start["state_triggers"] = json!([flip(1, 2), flip(2, 1)]);
    let mut stage = Stage::new(with_state(start));
    stage.tap("start");
    assert_eq!(stage.take_actions().len(), 2, "once around");
    stage.wait(1.0);
    assert_eq!(stage.take_actions().len(), 0, "time does not wake them");
}

#[test]
fn a_long_chain_of_triggers_runs_to_its_end() {
    let mut start = setter("start", "step", json!(0));
    let link = |it: i32| {
        json!({
            "identifier": format!("link {it}"),
            "trigger_when_state_matches": key_equals("step", json!(it)),
            "on_trigger": { "state_actions": [{ "type": "set", "key": "step", "value": it + 1 }] },
        })
    };
    start["state_triggers"] = (0..90).map(link).collect();
    let end = label("end", visible_when("step", json!(90)));
    let mut stage = Stage::new(with_state(column(vec![start, end])));
    stage.tap("start");
    assert!(stage.is_visible("end"));
}

/// A counter of twelve digits comes past 4096 situations that all differ. The
/// host waits for them, so it stops. On the web it goes on beside the page.
#[test]
fn a_chain_that_hardly_ever_ends_stops_after_a_hundred_rounds() {
    let digit = |it: usize| {
        let lower = (0..it).map(|it| key_equals(&format!("digit{it}"), json!(1)));
        let ripe = lower.chain([
            key_equals("beat", json!(1)),
            key_equals(&format!("digit{it}"), json!(0)),
        ]);
        let mut then: Vec<_> = (0..it).map(|it| set(&format!("digit{it}"), 0)).collect();
        then.extend([set(&format!("digit{it}"), 1), action("counted")]);
        when_state(json!({ "and": ripe.collect::<Vec<_>>() }), then.into())
    };
    let beat = |it: i32| when_state(key_equals("beat", json!(it)), json!([set("beat", 1 - it)]));
    let mut triggers = vec![beat(0), beat(1)];
    triggers.extend((0..12).map(digit));
    let mut start = setter("start", "beat", json!(0));
    let zero = (0..12).map(|it| set(&format!("digit{it}"), 0));
    let zero: Vec<_> = zero.chain([set("beat", 0)]).collect();
    start["event_handlers"] = json!([{ "type": "tap", "outcomes": zero }]);
    let mut stage = with_triggers(start, triggers);
    stage.tap("start");
    assert_eq!(stage.take_actions().len(), 49, "every other round counts");
    stage.wait(1.0);
    assert_eq!(stage.take_actions().len(), 0, "time does not wake it");
}

/// The host waits for all that follows from one tap, so that has one limit,
/// however it is spread over triggers.
#[test]
fn one_tap_leads_to_a_thousand_steps_at_most() {
    let count = |it: i32| {
        let mut then = vec![action("counted"); 400];
        then.push(set("step", it + 1));
        when_state(key_equals("step", json!(it)), then.into())
    };
    let triggers = (0..20).map(count).collect();
    let mut stage = with_triggers(setter("start", "step", json!(0)), triggers);
    stage.tap("start");
    let ran = stage.take_actions().len();
    assert!((900..1000).contains(&ran), "{ran}");
    stage.wait(1.0);
    assert_eq!(stage.take_actions().len(), 0, "time does not wake it");
    stage.tap("start");
    assert!(!stage.take_actions().is_empty(), "the next tap counts anew");
}

#[test]
fn a_trigger_fires_as_often_as_a_chain_comes_past_it() {
    let link = |it: i32| {
        when_state(
            key_equals("step", json!(it)),
            json!([set("side", it % 2), set("step", it + 1)]),
        )
    };
    let mut triggers = vec![when_state(
        key_equals("side", json!(1)),
        json!([action("odd")]),
    )];
    triggers.extend((0..40).map(link));
    let mut stage = with_triggers(setter("start", "step", json!(0)), triggers);
    stage.tap("start");
    assert_eq!(stage.take_actions().len(), 20);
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
        "on_trigger": { "outcomes": [action("share")] },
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

/// The Web SDK takes the scene away at that moment, measured in 2.25.2.
#[test]
fn a_scene_breaks_when_a_label_loses_the_text_or_the_look_it_was_given() {
    for key in ["text", "text_appearance"] {
        for is_lost in [false, true] {
            let mut words = label("Words", json!({}));
            let given =
                json!({ "when_state_matches": key_equals("step", json!(1)), "value": words[key] });
            words["view_overrides"] = json!({ key: [given] });
            if is_lost {
                words[key] = json!(null);
            }
            let set = |step: i64| setter(&format!("step {step}"), "step", json!(step));
            let mut controller = with_state(column(vec![words, set(1), set(2)]));
            controller["initial_state"] = json!({ "step": 1 });

            let mut stage = Stage::new(controller);
            assert!(!stage.scene.is_broken(), "{key}");
            stage.tap("step 2");
            assert_eq!(stage.scene.is_broken(), is_lost, "{key}");
        }
    }
}

/// The Web SDK reads the state actions of a button only in its `event_handlers`.
#[test]
fn state_actions_of_a_button_need_a_handler() {
    let actions = json!([{ "type": "set", "key": "tapped", "value": true }]);
    let layout = |mut extra: Value| {
        extra["type"] = json!("button_layout");
        extra["identifier"] = json!("go");
        extra["view"] = label("Go", json!({}));
        extra
    };
    for (view, expected) in [
        (
            button("go", json!({ "state_actions": actions })),
            Value::Null,
        ),
        (layout(json!({ "state_actions": actions })), Value::Null),
        (
            button(
                "go",
                json!({ "event_handlers": [{ "type": "tap", "state_actions": actions }] }),
            ),
            json!(true),
        ),
        (
            layout(json!({ "event_handlers": [{ "type": "tap", "state_actions": actions }] })),
            json!(true),
        ),
    ] {
        let mut stage = Stage::new(with_state(view.clone()));
        stage.tap("go");
        assert_eq!(stage.state("go")["tapped"], expected, "{view}");
    }
}
