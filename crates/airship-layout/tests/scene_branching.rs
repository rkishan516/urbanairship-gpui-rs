//! Pagers whose next page depends on the state.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::scene::SceneEvent;
use serde_json::{Value, json};
use support::form;
use support::stage::{Stage, button, column, key_equals, label, setter, with_state};

fn page(identifier: &str, view: Value, next_pages: Value) -> Value {
    json!({
        "identifier": identifier,
        "view": view,
        "branching": { "next_page": { "selectors": next_pages } },
    })
}

/// A page with nothing but its name.
fn plain(identifier: &str, next_pages: Value) -> Value {
    page(identifier, label(identifier, json!({})), next_pages)
}

fn controller(pages: Vec<Value>, mut views: Vec<Value>) -> Value {
    views.insert(0, json!({ "type": "pager", "items": pages }));
    views.push(button(
        "next",
        json!({ "button_click": ["pager_next"], "enabled": ["pager_next"] }),
    ));
    views.push(button(
        "back",
        json!({ "button_click": ["pager_previous"], "enabled": ["pager_previous"] }),
    ));
    for end in ["start", "end"] {
        let jump = json!({ "type": "pager_jump_navigation", "page": end });
        views.push(button(end, json!({ "outcomes": [jump] })));
    }
    json!({
        "type": "pager_controller",
        "identifier": "tour",
        "branching": { "pager_completions": [] },
        "view": column(views),
    })
}

fn path(stage: &Stage) -> Vec<usize> {
    stage.scene.pager(stage.id("pager")).unwrap().path
}

fn page_of(stage: &Stage) -> usize {
    stage.scene.pager(stage.id("pager")).unwrap().page
}

/// Asks for a pet, shows its page, then ends.
fn branching() -> Value {
    let is = |pet: &str| key_equals("pet", json!(pet));
    let mut end = plain("end", json!([]));
    end["state_actions"] = json!([{ "type": "set", "key": "done", "value": true }]);
    let pages = vec![
        plain(
            "question",
            json!([
                { "when_state_matches": is("cat"), "page_id": "cats" },
                { "when_state_matches": is("dog"), "page_id": "dogs" },
            ]),
        ),
        plain("cats", json!([{ "page_id": "end" }])),
        plain("dogs", json!([{ "page_id": "end" }])),
        end,
    ];
    let pets = ["cat", "dog"].map(|it| setter(it, "pet", json!(it)));
    let mut view = controller(pages, pets.into());
    view["branching"] = json!({ "pager_completions": [{
        "when_state_matches": key_equals("done", json!(true)),
        "state_actions": [{ "type": "set", "key": "thanked", "value": true }],
    }] });
    with_state(view)
}

#[test]
fn a_branching_pager_follows_the_state() {
    let mut stage = Stage::new(branching());
    let node = stage.id("pager");
    assert!(!stage.is_enabled("next"), "no answer, no next page");
    stage.tap("cat");
    assert_eq!(stage.scene.pager(node).unwrap().path, [0, 1, 3]);
    stage.tap("dog");
    assert_eq!(stage.scene.pager(node).unwrap().path, [0, 2, 3]);
    stage.take();
    stage.tap("next");
    assert_eq!(
        stage.take_reports()[1],
        json!(["in_app_page_view", {
            "pager_identifier": "tour", "page_identifier": "dogs", "page_index": 1,
            "page_count": -1, "viewed_count": 1, "completed": false,
            "page_history": [
                { "page_identifier": "question", "page_index": 0, "display_time": "0.000" },
            ],
        }])
    );
    // Pages behind the current one stay, whatever the state now says.
    stage.tap("cat");
    assert_eq!(stage.scene.pager(node).unwrap().path, [0, 2, 3]);
    stage.take();
    stage.tap("next");
    let reports = stage.take_reports();
    assert_eq!(
        reports[1..],
        [
            json!(["in_app_pager_completed", {
                "pager_identifier": "tour", "page_identifier": "end", "page_index": 2,
                "page_count": -1,
            }]),
            json!(["in_app_page_view", {
                "pager_identifier": "tour", "page_identifier": "end", "page_index": 2,
                "page_count": -1, "viewed_count": 1, "completed": true,
                "page_history": [
                    { "page_identifier": "question", "page_index": 0, "display_time": "0.000" },
                    { "page_identifier": "dogs", "page_index": 1, "display_time": "0.000" },
                ],
            }]),
        ]
    );
    assert_eq!(stage.state("next")["thanked"], json!(true));
}

#[test]
fn a_swipe_needs_a_page_to_go_to() {
    let mut stage = Stage::new(branching());
    let node = stage.id("pager");
    assert!(!stage.scene.can_swipe(node), "no answer, no next page");
    stage.tap("cat");
    assert!(stage.scene.can_swipe(node));
}

/// The page sets `done`, which completes the pager, or something else.
fn first_page_sets(key: &str) -> Vec<String> {
    let mut first = plain("one", json!([{ "page_id": "two" }]));
    first["state_actions"] = json!([{ "type": "set", "key": key, "value": true }]);
    first["automated_actions"] = json!([{ "identifier": "greet", "delay": 0 }]);
    let mut view = controller(vec![first, plain("two", json!([]))], vec![]);
    view["branching"] = json!({ "pager_completions": [{
        "when_state_matches": key_equals("done", json!(true)),
    }] });
    let views = vec![with_state(view), form::toggle("news", false)];
    let mut stage = Stage::waiting(form::form("on_demand", views));
    stage.send(SceneEvent::Displayed);
    stage.take_report_types()
}

#[test]
fn the_view_of_a_page_that_completes_the_pager_comes_last() {
    assert_eq!(
        first_page_sets("done"),
        [
            "in_app_pager_completed",
            "in_app_page_action",
            "in_app_form_display",
            "in_app_display",
            "in_app_page_view",
        ]
    );
    assert_eq!(
        first_page_sets("greeted"),
        [
            "in_app_page_view",
            "in_app_page_action",
            "in_app_form_display",
            "in_app_display",
        ]
    );
}

/// Two pages that lead to each other.
/// Played on Web SDK 2.25.2.
#[test]
fn a_pager_is_complete_on_the_page_where_its_turn_ends() {
    let done = json!({
        "type": "state_action", "action": { "type": "set", "key": "done", "value": true },
    });
    let step = |to: &str| {
        json!({
            "type": "pager_step_navigation", "direction": to, "boundary_behavior": "ignore",
        })
    };
    let act = json!({ "type": "airship_action", "actions": { "noted": true } });
    for (outcomes, page) in [
        (vec![done.clone(), step("next")], "two"),
        (vec![done.clone(), act.clone(), step("next")], "two"),
        (vec![step("next"), done.clone()], "two"),
        (vec![step("next"), done.clone(), step("next")], "three"),
        (vec![done.clone(), step("previous")], "one"),
        (vec![done.clone(), act], "one"),
    ] {
        let pages = vec![
            plain("one", json!([{ "page_id": "two" }])),
            plain("two", json!([{ "page_id": "three" }])),
            plain("three", json!([])),
        ];
        let what = format!("{outcomes:?}");
        let go = button("go", json!({ "outcomes": outcomes }));
        let mut view = controller(pages, vec![go]);
        view["branching"] = json!({ "pager_completions": [{
            "when_state_matches": key_equals("done", json!(true)),
        }] });
        let mut stage = Stage::new(with_state(view));
        stage.tap("go");
        let reports = stage.take_reports();
        let of = |name: &str| {
            let pages = reports.iter().filter(|it| it[0] == name);
            pages
                .map(|it| it[1]["page_identifier"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(of("in_app_pager_completed"), [page], "{what}");
        let viewed = if page == "one" { vec![] } else { vec![page] };
        assert_eq!(of("in_app_page_view"), viewed, "{what}");
    }
}

fn circle() -> Vec<Value> {
    vec![
        plain("one", json!([{ "page_id": "two" }])),
        plain("two", json!([{ "page_id": "one" }])),
    ]
}

#[test]
fn a_branch_can_lead_back_to_a_page_already_seen() {
    let mut stage = Stage::new(controller(circle(), vec![]));
    assert_eq!(path(&stage), [0, 1], "the path has an end");
    stage.tap("next");
    assert_eq!((page_of(&stage), path(&stage)), (1, vec![1, 0]));
    assert!(!stage.is_enabled("back"), "the page before lies ahead now");
    stage.take();
    stage.tap("next");
    assert_eq!((page_of(&stage), path(&stage)), (0, vec![0, 1]));
    assert_eq!(
        stage.take_report_types(),
        ["in_app_button_tap", "in_app_page_view"]
    );
}

#[test]
fn a_page_that_leads_to_itself_is_the_last_one() {
    let pages = vec![plain("one", json!([{ "page_id": "one" }]))];
    let stage = Stage::new(controller(pages, vec![]));
    assert_eq!(path(&stage), [0]);
    assert!(!stage.is_enabled("next"));
}

/// A menu whose pages lead back to it.
fn menu() -> Value {
    let topic =
        |it: &str| json!({ "when_state_matches": key_equals("topic", json!(it)), "page_id": it });
    let pages = vec![
        plain("menu", json!([topic("cats"), topic("dogs")])),
        plain("cats", json!([{ "page_id": "menu" }])),
        plain("dogs", json!([])),
    ];
    let topics = ["cats", "dogs"].map(|it| setter(&format!("to {it}"), "topic", json!(it)));
    with_state(controller(pages, topics.into()))
}

#[test]
fn a_page_seen_twice_is_on_the_path_once() {
    let mut stage = Stage::new(menu());
    stage.tap("to cats");
    stage.tap("next");
    stage.tap("next");
    assert_eq!(page_of(&stage), 0);
    stage.tap("to dogs");
    stage.tap("next");
    assert_eq!((page_of(&stage), path(&stage)), (2, vec![0, 2]));
    stage.tap("back");
    assert_eq!(page_of(&stage), 0);
}

#[test]
fn a_jump_leaves_out_the_pages_in_between() {
    let pages = vec![
        plain("one", json!([{ "page_id": "two" }])),
        plain("two", json!([{ "page_id": "three" }])),
        plain("three", json!([])),
    ];
    let mut stage = Stage::new(controller(pages, vec![]));
    stage.tap("end");
    assert_eq!((page_of(&stage), path(&stage)), (2, vec![0, 2]));
    stage.tap("back");
    assert_eq!(page_of(&stage), 0);
    stage.tap("next");
    stage.tap("next");
    stage.tap("start");
    assert_eq!((page_of(&stage), path(&stage)), (0, vec![0, 1, 2]));
}

#[test]
fn answers_count_on_every_page_the_user_came_past() {
    let pages = vec![
        page(
            "one",
            form::text("name", "text", false),
            json!([{ "page_id": "two" }]),
        ),
        page(
            "two",
            form::text("pet", "text", false),
            json!([{ "page_id": "one" }]),
        ),
    ];
    let mut stage = Stage::new(form::form(
        "on_demand",
        vec![controller(pages, vec![]), form::submit()],
    ));
    stage.type_text("name", "Ada");
    stage.tap("next");
    stage.type_text("pet", "cat");
    stage.take();
    stage.tap_and_validate("send");
    let result = form::form_result(&mut stage);
    let answers = &result["forms"]["survey"]["children"];
    assert_eq!(answers["name"]["value"], "Ada");
    assert_eq!(answers["pet"]["value"], "cat");
}

#[test]
fn answers_on_a_page_that_a_jump_left_out_do_not_count() {
    let field = |it: &str, next| page(it, form::text(it, "text", false), next);
    let pages = vec![
        field("one", json!([{ "page_id": "two" }])),
        field("two", json!([{ "page_id": "three" }])),
        field("three", json!([])),
    ];
    let mut stage = Stage::new(form::form(
        "on_demand",
        vec![controller(pages, vec![]), form::submit()],
    ));
    for page in ["one", "two", "three"] {
        stage.type_text(page, page);
        stage.tap("next");
    }
    stage.tap("start");
    stage.tap("end");
    assert_eq!(path(&stage), [0, 2]);
    stage.take();
    stage.tap_and_validate("send");
    let result = form::form_result(&mut stage);
    let answers = result["forms"]["survey"]["children"].as_object().unwrap();
    assert_eq!(answers.keys().collect::<Vec<_>>(), ["one", "three"]);
}

#[test]
fn a_branch_leads_only_to_an_identifier_of_the_same_type() {
    for (page_id, identifier, expected) in [
        (json!("two"), json!("two"), vec![0, 1]),
        (json!(5), json!(5), vec![0, 1]),
        (json!(5), json!("5"), vec![0]),
        (json!("5"), json!(5), vec![0]),
        (json!(""), json!(""), vec![0]),
        (json!(null), json!(null), vec![0]),
    ] {
        let first = plain("one", json!([{ "page_id": page_id }]));
        let mut second = plain("two", json!([]));
        second["identifier"] = identifier.clone();
        let stage = Stage::new(controller(vec![first, second], vec![]));
        assert_eq!(path(&stage), expected, "{page_id} {identifier}");
    }
}
