//! One state for the whole message. What each scene shows was measured in the Web SDK 2.25.2.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::ViewKind;
use airship_layout::scene::{AsyncViewPhase, SceneEffect, SceneEvent};
use serde_json::{Value, json};
use support::stage::{Stage, black, button, column, key_equals, label, setter};

/// A state controller with `initial` around `views`.
fn holding(initial: Value, views: Vec<Value>) -> Value {
    json!({ "type": "state_controller", "initial_state": initial, "view": column(views) })
}

/// Without an `initial_state`.
fn bare(views: Vec<Value>) -> Value {
    json!({ "type": "state_controller", "view": column(views) })
}

fn k(value: &str) -> Value {
    json!({ "k": value })
}

fn shown_when(mut view: Value, when: Value) -> Value {
    view["visibility"] = json!({ "default": false, "invert_when_state_matches": when });
    view
}

fn hidden_when(mut view: Value, when: Value) -> Value {
    view["visibility"] = json!({ "default": true, "invert_when_state_matches": when });
    view
}

fn acting(identifier: &str, action: Value) -> Value {
    let handlers = json!([{ "type": "tap", "state_actions": [action] }]);
    button(identifier, json!({ "event_handlers": handlers }))
}

fn pager(identifier: &str, pages: Vec<Value>) -> Value {
    let pages = pages.into_iter().enumerate();
    let pages = pages.map(|(at, view)| json!({ "identifier": format!("page {at}"), "view": view }));
    let turn = format!("{identifier} next");
    json!({
        "type": "pager_controller", "identifier": identifier,
        "view": column(vec![
            json!({ "type": "pager", "items": pages.collect::<Vec<_>>() }),
            button(&turn, json!({ "button_click": ["pager_next"] })),
        ]),
    })
}

fn text_input(identifier: &str) -> Value {
    json!({
        "type": "text_input", "identifier": identifier, "input_type": "text",
        "text_appearance": { "font_size": 14, "color": black(), "alignment": "start" },
    })
}

fn blank() -> Value {
    label("blank", json!({}))
}

/// `views` beside a view that no controller is around, and what that one sees at first.
fn opened(mut views: Vec<Value>) -> (Stage, Value) {
    views.push(label("outside", json!({})));
    let stage = Stage::new(column(views));
    let seen = stage.state("outside")["k"].clone();
    (stage, seen)
}

#[test]
fn the_first_controller_that_is_built_gives_the_state_its_values() {
    let page = |views| pager("t", vec![column(views), blank()]);
    let inner = |value| pager("u", vec![holding(k(value), vec![])]);
    let form = |view: Value| json!({ "type": "form_controller", "identifier": "f", "submit": "submit_event", "view": view });
    for (name, views, sees) in [
        ("one", vec![holding(k("A"), vec![])], json!("A")),
        (
            "beside each other",
            vec![
                holding(k("A"), vec![]),
                holding(k("B"), vec![]),
                holding(k("C"), vec![]),
            ],
            json!("A"),
        ),
        (
            "in each other",
            vec![holding(
                k("A"),
                vec![holding(k("B"), vec![holding(k("C"), vec![])])],
            )],
            json!("C"),
        ),
        (
            "both, the one inside later",
            vec![
                holding(k("C"), vec![]),
                holding(k("A"), vec![holding(k("B"), vec![])]),
            ],
            json!("C"),
        ),
        (
            "both, the one inside sooner",
            vec![
                holding(k("A"), vec![holding(k("B"), vec![])]),
                holding(k("C"), vec![]),
            ],
            json!("B"),
        ),
        (
            "in none",
            vec![bare(vec![]), holding(k("B"), vec![])],
            Value::Null,
        ),
        (
            "in none inside",
            vec![holding(k("A"), vec![bare(vec![])])],
            Value::Null,
        ),
        (
            "an empty one",
            vec![holding(json!({}), vec![]), holding(k("A"), vec![])],
            Value::Null,
        ),
        (
            "another key",
            vec![holding(k("A"), vec![holding(json!({ "m": 1 }), vec![])])],
            Value::Null,
        ),
        (
            "on a page",
            vec![page(vec![holding(k("A"), vec![])])],
            json!("A"),
        ),
        (
            "on a page before another",
            vec![page(vec![holding(k("A"), vec![])]), holding(k("B"), vec![])],
            json!("B"),
        ),
        (
            "on a page of a page",
            vec![page(vec![inner("A"), holding(k("B"), vec![])])],
            json!("B"),
        ),
        (
            "on a page of a page before another page",
            vec![
                page(vec![inner("A")]),
                pager("v", vec![holding(k("B"), vec![])]),
            ],
            json!("B"),
        ),
        (
            "on the next page",
            vec![pager(
                "t",
                vec![blank(), holding(k("B"), vec![]), holding(k("A"), vec![])],
            )],
            json!("B"),
        ),
        (
            "in forms",
            vec![form(holding(k("A"), vec![form(holding(k("B"), vec![]))]))],
            json!("B"),
        ),
        (
            "hidden",
            vec![
                shown_when(holding(k("A"), vec![]), key_equals("s", json!(1))),
                holding(k("B"), vec![]),
            ],
            json!("B"),
        ),
    ] {
        assert_eq!(opened(views).1, sees, "{name}");
    }
}

#[test]
fn what_one_controller_sets_all_views_see() {
    let one = holding(k("A"), vec![setter("set one", "one", json!(1))]);
    let ran = json!({ "type": "set", "key": "ran", "value": true });
    let trigger = json!([{
        "identifier": "t", "trigger_when_state_matches": key_equals("one", json!(1)),
        "on_trigger": { "state_actions": [ran] },
    }]);
    let after = json!({ "when_state_matches": key_equals("one", json!(1)), "value": "after" });
    let two = bare(vec![
        shown_when(label("two", json!({})), key_equals("one", json!(1))),
        label("watch", json!({ "state_triggers": trigger })),
        label("before", json!({ "view_overrides": { "text": [after] } })),
    ]);
    let (mut stage, _) = opened(vec![one, two, setter("set none", "k", json!("X"))]);
    let words = |stage: &Stage| {
        let id = stage.id("before");
        let view = stage.scene.view(id).unwrap();
        let ViewKind::Label(label) = &view.kind else {
            panic!("not a label");
        };
        stage.scene.label(id, label).text.to_owned()
    };
    assert_eq!(words(&stage), "before");
    assert!(!stage.is_visible("two"));
    stage.tap("set one");
    assert_eq!(words(&stage), "after");
    assert!(stage.is_visible("two"));
    assert_eq!(stage.state("outside")["ran"], json!(true));
    stage.tap("set none");
    for view in ["outside", "two", "set one"] {
        assert_eq!(stage.state(view)["k"], json!("X"), "{view}");
    }
}

/// `clear`, and what a form holds.
#[test]
fn clear_takes_what_every_controller_set_and_leaves_the_form() {
    let clear = acting("clear", json!({ "type": "clear" }));
    let form = json!({
        "type": "form_controller", "identifier": "f", "submit": "submit_event",
        "view": column(vec![text_input("words"), holding(k("B"), vec![clear])]),
    });
    let (mut stage, seen) = opened(vec![holding(
        k("A"),
        vec![form, setter("set", "m", json!(1))],
    )]);
    assert_eq!(seen, json!("B"));
    stage.tap("set");
    stage.type_text("words", "abc");
    let form = stage.state("clear")["$forms"].clone();
    stage.tap("clear");
    let state = stage.state("outside");
    assert_eq!((&state["k"], &state["m"]), (&Value::Null, &Value::Null));
    assert_eq!(stage.state("clear")["$forms"], form);
}

#[test]
fn a_controller_that_comes_back_or_comes_later_changes_nothing() {
    let set = |name: &str, value| setter(name, "k", value);
    let away = |view| hidden_when(view, key_equals("off", json!(1)));
    let later = shown_when(holding(k("C"), vec![]), key_equals("off", json!(0)));
    let scene = || {
        opened(vec![
            away(holding(k("A"), vec![])),
            later.clone(),
            setter("hide", "off", json!(1)),
            setter("show", "off", json!(0)),
            set("change", json!("X")),
            set("remove", Value::Null),
            acting("clear", json!({ "type": "clear" })),
        ])
        .0
    };
    for (taps, sees) in [
        (["hide", "show"].as_slice(), json!("A")),
        (&["change", "hide", "show"], json!("X")),
        (&["hide", "change", "show"], json!("X")),
        (&["hide", "remove", "show"], Value::Null),
        (&["clear", "hide", "show"], Value::Null),
    ] {
        let mut stage = scene();
        for tap in taps {
            stage.tap(tap);
        }
        assert_eq!(stage.state("outside")["k"], sees, "{taps:?}");
    }
}

/// The state also begins with what a button sets before any controller is there.
#[test]
fn a_controller_on_a_later_page_begins_a_state_that_has_not_begun() {
    let far = || {
        pager(
            "t",
            vec![blank(), blank(), blank(), holding(k("A"), vec![])],
        )
    };
    let clear = || acting("clear", json!({ "type": "clear" }));
    let brief = || {
        let action = json!({ "type": "set", "key": "k", "value": "X", "ttl_seconds": 1 });
        acting("brief", action)
    };
    for (first, tap, sees) in [
        (blank(), None, json!("A")),
        (blank(), Some("clear"), json!("A")),
        (blank(), Some("remove"), Value::Null),
        (blank(), Some("brief"), Value::Null),
        (bare(vec![]), None, Value::Null),
        (holding(k("B"), vec![]), Some("clear"), Value::Null),
    ] {
        let remove = setter("remove", "k", Value::Null);
        let (mut stage, _) = opened(vec![first, far(), clear(), remove, brief()]);
        if let Some(tap) = tap {
            stage.tap(tap);
            stage.wait(1.5);
        }
        let before = stage.state("outside")["k"].clone();
        stage.tap("t next");
        assert_eq!(stage.state("outside")["k"], before, "{tap:?}");
        stage.tap("t next");
        assert_eq!(stage.state("outside")["k"], sees, "{tap:?}");
    }
}

#[test]
fn a_form_can_bring_the_first_controller() {
    let typed = json!({
        "scope": ["$forms", "current", "data", "children", "words"],
        "key": "value", "value": { "equals": "abc" },
    });
    let form = json!({
        "type": "form_controller", "identifier": "f", "submit": "submit_event",
        "view": column(vec![
            text_input("words"),
            shown_when(holding(k("A"), vec![]), typed),
        ]),
    });
    let (mut stage, seen) = opened(vec![form]);
    assert_eq!(seen, Value::Null);
    stage.type_text("words", "abc");
    assert_eq!(stage.state("outside")["k"], json!("A"));
}

#[test]
fn a_trigger_never_sees_the_values_of_the_other_controllers() {
    let watch = |name: &str, value: &str| {
        let ran = json!({ "type": "set", "key": name, "value": true });
        label(
            name,
            json!({ "state_triggers": [{
            "identifier": name, "trigger_when_state_matches": key_equals("k", json!(value)),
            "on_trigger": { "state_actions": [ran] },
        }] }),
        )
    };
    let views = vec![
        watch("saw A", "A"),
        watch("saw B", "B"),
        holding(k("B"), vec![]),
    ];
    let (stage, _) = opened(vec![holding(k("A"), views)]);
    let state = stage.state("outside");
    assert_eq!(
        (&state["saw A"], &state["saw B"]),
        (&Value::Null, &json!(true))
    );
}

/// Fires while there is no `k`, which is so until a controller gives the state its values.
fn at_empty(mut view: Value, outcomes: Value) -> Value {
    let when = json!({ "key": "k", "value": { "is_present": false } });
    view["state_triggers"] = json!([{
        "identifier": "t", "trigger_when_state_matches": when, "on_trigger": outcomes,
    }]);
    view
}

fn setting(key: &str, value: Value) -> Value {
    json!({ "state_actions": [{ "type": "set", "key": key, "value": value }] })
}

#[test]
fn a_trigger_looks_at_the_state_before_a_controller_gives_it_values() {
    let watch = || at_empty(blank(), setting("ran", json!(true)));
    let mut hidden = watch();
    hidden["visibility"] = json!({ "default": false });
    for (name, views, sees) in [
        (
            "before",
            vec![watch(), holding(k("A"), vec![])],
            Value::Null,
        ),
        ("inside", vec![holding(k("A"), vec![watch()])], Value::Null),
        ("hidden", vec![holding(k("A"), vec![hidden])], Value::Null),
        ("after", vec![holding(k("A"), vec![]), watch()], json!("A")),
        (
            "around",
            vec![at_empty(
                column(vec![holding(k("A"), vec![])]),
                setting("ran", json!(true)),
            )],
            json!("A"),
        ),
        (
            "after the inner one",
            vec![holding(k("A"), vec![holding(k("B"), vec![]), watch()])],
            json!("B"),
        ),
        (
            "in the first of two",
            vec![holding(k("A"), vec![watch()]), holding(k("B"), vec![])],
            Value::Null,
        ),
        (
            "in the second of two",
            vec![holding(k("B"), vec![]), holding(k("A"), vec![watch()])],
            json!("B"),
        ),
        (
            "with it on a page",
            vec![pager("t", vec![holding(k("A"), vec![watch()]), blank()])],
            Value::Null,
        ),
        (
            "before the pager with it",
            vec![watch(), pager("t", vec![holding(k("A"), vec![]), blank()])],
            Value::Null,
        ),
    ] {
        let (stage, seen) = opened(views);
        assert_eq!(seen, sees, "{name}");
        assert_eq!(stage.state("outside")["ran"], json!(true), "{name}");
    }
}

#[test]
fn only_a_set_of_a_trigger_keeps_the_values_of_the_controller_away() {
    for (outcomes, sees) in [
        (setting("m", Value::Null), Value::Null),
        (
            json!({ "state_actions": [{ "type": "clear" }] }),
            json!("A"),
        ),
        (json!({ "behaviors": ["pager_next"] }), json!("A")),
    ] {
        let name = outcomes.to_string();
        let trigger = at_empty(blank(), outcomes);
        let (_, seen) = opened(vec![holding(k("A"), vec![trigger])]);
        assert_eq!(seen, sees, "{name}");
    }
}

/// The placeholder counts as the first, and content that comes when there was none does too.
#[test]
fn content_that_loads_late_joins_the_state() {
    for (placeholder, sees) in [(blank(), "A"), (holding(k("B"), vec![]), "B")] {
        let (mut stage, _) = opened(vec![json!({
            "type": "async_view_controller", "identifier": "late",
            "request": { "type": "content", "url": "https://example.com/late" },
            "placeholder": placeholder,
        })]);
        let controller = stage.id("late");
        stage.send(SceneEvent::AsyncViewLoaded {
            controller,
            content: json!({ "type": "async_response", "view": holding(k("A"), vec![]) }),
        });
        assert_eq!(stage.state("outside")["k"], json!(sees));
    }
}

/// `view` with a trigger that sets `key` to `value` once `when` matches.
fn once(mut view: Value, when: Value, key: &str, value: Value) -> Value {
    view["state_triggers"] = json!([{
        "identifier": key, "trigger_when_state_matches": when, "on_trigger": setting(key, value),
    }]);
    view
}

fn absent(key: &str) -> Value {
    json!({ "key": key, "value": { "is_present": false } })
}

#[test]
fn a_trigger_takes_nothing_from_a_controller_on_a_page() {
    let watch = || once(blank(), absent("other"), "q", json!(1));
    let first = || holding(k("A"), vec![]);
    let hidden = || shown_when(column(vec![watch()]), key_equals("s", json!(1)));
    for (name, views, q) in [
        (
            "after it on its page",
            vec![pager("t", vec![column(vec![first(), watch()]), blank()])],
            json!(1),
        ),
        (
            "on the next page",
            vec![pager("t", vec![first(), watch()])],
            json!(1),
        ),
        (
            "on a far page",
            vec![pager("t", vec![first(), blank(), blank(), watch()])],
            Value::Null,
        ),
        (
            "in something hidden",
            vec![pager("t", vec![first(), blank()]), hidden()],
            Value::Null,
        ),
    ] {
        let (stage, seen) = opened(views);
        assert_eq!(seen, json!("A"), "{name}");
        assert_eq!(stage.state("outside")["q"], q, "{name}");
    }
}

#[test]
fn a_trigger_waits_until_its_view_is_built() {
    let watch = || once(blank(), absent("other"), "q", json!(1));
    let pages = vec![blank(), blank(), blank(), watch()];
    let (mut stage, _) = opened(vec![holding(k("A"), vec![pager("t", pages)])]);
    stage.tap("t next");
    assert_eq!(stage.state("outside")["q"], Value::Null);
    stage.tap("t next");
    assert_eq!(stage.state("outside")["q"], json!(1));

    let parent = shown_when(column(vec![watch()]), key_equals("s", json!(1)));
    let (mut stage, _) = opened(vec![
        parent,
        setter("show", "s", json!(1)),
        setter("hide", "s", json!(0)),
        setter("change", "q", json!(2)),
    ]);
    for (tap, q) in [
        ("change", json!(2)),
        ("show", json!(1)),
        ("change", json!(2)),
        ("hide", json!(2)),
        // It is a new one now.
        ("show", json!(1)),
    ] {
        stage.tap(tap);
        assert_eq!(stage.state("outside")["q"], q, "{tap}");
    }
}

/// The last one that sets the key wins.
#[test]
fn of_triggers_that_fire_together_the_one_inside_comes_first() {
    let nested = |when: &dyn Fn() -> Value| {
        let inner = once(blank(), when(), "q", json!("in"));
        once(column(vec![inner]), when(), "q", json!("around"))
    };
    let on_a = || key_equals("k", json!("A"));
    let (stage, _) = opened(vec![holding(k("A"), vec![nested(&on_a)])]);
    assert_eq!(stage.state("outside")["q"], json!("around"));

    let on_x = || key_equals("k", json!("X"));
    let (mut stage, _) = opened(vec![nested(&on_x), setter("set", "k", json!("X"))]);
    stage.tap("set");
    assert_eq!(stage.state("outside")["q"], json!("around"));
}

#[test]
fn a_trigger_on_a_page_looks_after_those_around_the_pager() {
    let views = |when: &dyn Fn() -> Value| {
        let on_page = once(blank(), when(), "q", json!("page"));
        let around = once(blank(), when(), "q", json!("around"));
        column(vec![pager("t", vec![on_page, blank()]), around])
    };
    let none = || absent("k");
    let (stage, _) = opened(vec![views(&none)]);
    assert_eq!(stage.state("outside")["q"], json!("page"));

    let later = shown_when(views(&none), key_equals("s", json!(1)));
    let (mut stage, _) = opened(vec![later, setter("show", "s", json!(1))]);
    stage.tap("show");
    assert_eq!(stage.state("outside")["q"], json!("page"));

    // The values of a controller come to all of them at once.
    let on_a = || key_equals("k", json!("A"));
    let (stage, _) = opened(vec![holding(k("A"), vec![views(&on_a)])]);
    assert_eq!(stage.state("outside")["q"], json!("around"));
}

#[test]
fn setting_the_environment_begins_the_state_and_changes_nothing() {
    let far = vec![blank(), blank(), blank(), holding(k("A"), vec![])];
    let set = setter("set", "$environment", json!("mine"));
    let (mut stage, _) = opened(vec![pager("t", far), set]);
    let environment = stage.state("outside")["$environment"].clone();
    for tap in ["set", "t next", "t next"] {
        stage.tap(tap);
    }
    assert_eq!(stage.state("outside")["k"], Value::Null);
    assert_eq!(stage.state("outside")["$environment"], environment);
}

/// A pager inside the first page of another one, with a trigger in each and one around both.
fn nested_pagers(when: &dyn Fn() -> Value) -> Value {
    let inner = pager(
        "u",
        vec![once(blank(), when(), "q", json!("inner")), blank()],
    );
    let page = column(vec![inner, once(blank(), when(), "q", json!("page"))]);
    let around = once(blank(), when(), "q", json!("around"));
    column(vec![pager("t", vec![page, blank()]), around])
}

#[test]
fn triggers_on_new_pages_look_a_step_after_those_around_the_pager() {
    let on_a = || key_equals("k", json!("A"));
    let none = || absent("k");
    let (stage, _) = opened(vec![holding(k("A"), vec![nested_pagers(&on_a)])]);
    assert_eq!(stage.state("outside")["q"], json!("inner"));
    let (stage, _) = opened(vec![nested_pagers(&none)]);
    assert_eq!(stage.state("outside")["q"], json!("inner"));

    // A page that a turn builds is there at once, but a pager on it is a new one.
    let paged = |first: Value| {
        let inner = pager(
            "u",
            vec![once(blank(), on_a(), "q", json!("inner")), blank()],
        );
        let around = once(blank(), on_a(), "q", json!("around"));
        let page = column(vec![inner, around]);
        vec![
            blank(),
            blank(),
            if first.is_null() {
                page
            } else {
                holding(first, vec![page])
            },
        ]
    };
    let turned = |stage: &mut Stage| {
        stage.tap("t next");
        stage.state("outside")["q"].clone()
    };
    let (mut stage, _) = opened(vec![holding(k("A"), vec![pager("t", paged(Value::Null))])]);
    assert_eq!(turned(&mut stage), json!("inner"));
    // The controller comes with that page, and its values reach both at once.
    let (mut stage, _) = opened(vec![pager("t", paged(k("A")))]);
    assert_eq!(turned(&mut stage), json!("around"));
}

#[test]
fn a_page_that_comes_with_a_change_of_the_state_is_no_later_than_the_rest() {
    let on_x = || key_equals("k", json!("X"));
    let turning = |pages: Vec<Value>| {
        let mut view = pager("t", pages);
        let button = &mut view["view"]["items"][1]["view"];
        button["event_handlers"] = json!([{
            "type": "tap", "state_actions": [{ "type": "set", "key": "k", "value": "X" }],
        }]);
        view
    };
    let on_page = || once(blank(), on_x(), "q", json!("page"));
    let around = || once(blank(), on_x(), "q", json!("around"));
    for (name, views, q) in [
        (
            "before it",
            vec![turning(vec![blank(), blank(), on_page()]), around()],
            "around",
        ),
        (
            "after it",
            vec![around(), turning(vec![blank(), blank(), on_page()])],
            "page",
        ),
        (
            "with a controller on the page",
            vec![
                turning(vec![blank(), blank(), holding(k("A"), vec![on_page()])]),
                around(),
            ],
            "around",
        ),
    ] {
        let (mut stage, _) = opened(views);
        stage.tap("t next");
        assert_eq!(stage.state("outside")["q"], json!(q), "{name}");
    }
}

#[test]
fn a_controller_on_a_page_is_there_before_the_pages_of_a_pager_beside_or_in_it() {
    let watch = |when: Value| pager("u", vec![once(blank(), when, "q", json!(1)), blank()]);
    let on_a = || key_equals("k", json!("A"));
    for (when, q) in [(absent("k"), Value::Null), (on_a(), json!(1))] {
        for views in [
            vec![pager(
                "t",
                vec![holding(k("A"), vec![]), watch(when.clone())],
            )],
            vec![pager(
                "t",
                vec![holding(k("A"), vec![watch(when.clone())]), blank()],
            )],
        ] {
            let (stage, seen) = opened(views);
            assert_eq!(seen, json!("A"), "{when}");
            assert_eq!(stage.state("outside")["q"], q, "{when}");
        }
    }
}

/// The page after the current one is built already, and one further on is not.
#[test]
fn content_on_a_page_is_asked_for_once_the_page_is_built() {
    let late = || {
        json!({
            "type": "async_view_controller", "identifier": "late",
            "request": { "type": "content", "url": "https://example.com/late" },
            "placeholder": blank(),
        })
    };
    let phase = |stage: &Stage| stage.scene.async_view(stage.id("late"));
    let (stage, _) = opened(vec![pager("t", vec![blank(), late()])]);
    assert_eq!(phase(&stage), Some(AsyncViewPhase::Loading));
    let (mut stage, _) = opened(vec![pager("t", vec![blank(), blank(), late()])]);
    assert_eq!(phase(&stage), Some(AsyncViewPhase::Idle));
    stage.tap("t next");
    assert_eq!(phase(&stage), Some(AsyncViewPhase::Loading));
}

/// A page's trigger waits for what a trigger beside the pager sets, so the later step tells them
/// apart.
#[test]
fn only_the_first_time_that_a_pager_is_built_its_pages_are_late() {
    let key = |key: &str, value: Value| json!({ "type": "set", "key": key, "value": value });
    let views = vec![
        acting("show", key("shown", json!(true))),
        acting("hide", key("shown", json!(false))),
        acting("clear q", key("q", Value::Null)),
        acting("clear r", key("r", Value::Null)),
        shown_when(
            column(vec![
                pager(
                    "t",
                    vec![once(blank(), absent("q"), "r", json!(1)), blank()],
                ),
                once(blank(), absent("never"), "q", json!(1)),
            ]),
            key_equals("shown", json!(true)),
        ),
    ];
    let (mut stage, _) = opened(vec![holding(k("A"), views)]);
    for (showing, r) in [Value::Null, json!(1), json!(1)].into_iter().enumerate() {
        stage.tap("show");
        assert_eq!(stage.state("outside")["q"], json!(1), "{showing}");
        assert_eq!(stage.state("outside")["r"], r, "{showing}");
        for button in ["hide", "clear q", "clear r"] {
            stage.tap(button);
        }
    }
}

#[test]
fn triggers_in_content_that_loads_late_fire_in_the_order_of_the_message() {
    let on_x = || key_equals("k", json!("X"));
    let late = |identifier: &str| {
        json!({
            "type": "async_view_controller", "identifier": identifier,
            "request": { "type": "content", "url": "https://example.com/late" },
            "placeholder": blank(),
        })
    };
    let around = || once(blank(), on_x(), "q", json!("around"));
    for (views, q) in [
        (vec![late("late"), around()], "around"),
        (vec![around(), late("late")], "inner"),
    ] {
        let (mut stage, _) = opened(
            [
                vec![acting(
                    "x",
                    json!({ "type": "set", "key": "k", "value": "X" }),
                )],
                views,
            ]
            .concat(),
        );
        let controller = stage.id("late");
        stage.send(SceneEvent::AsyncViewLoaded {
            controller,
            content: once(late("inner"), on_x(), "q", json!("inner")),
        });
        stage.tap("x");
        assert_eq!(stage.state("outside")["q"], json!(q));
    }
}

/// Such as one that a host kept while its message was off the screen.
#[test]
fn a_copy_that_is_displayed_asks_for_the_content_that_was_loading() {
    let (mut stage, _) = opened(vec![json!({
        "type": "async_view_controller", "identifier": "late",
        "request": { "type": "content", "url": "https://example.com/late" },
        "placeholder": blank(),
    })]);
    stage.scene = stage.scene.clone();
    stage.take();
    stage.send(SceneEvent::Displayed);
    let asks = stage.take();
    let asks = asks
        .iter()
        .filter(|it| matches!(it, SceneEffect::LoadAsyncView { .. }));
    assert_eq!(asks.count(), 1);
}
