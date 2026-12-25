//! What a screen reader is told about lists.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

/// Gives a layout or an item its part in a list.
fn acting(view: Value, role: &str) -> Value {
    merged(view, json!({ "accessibility_role": { "type": role } }))
}

fn wide(view: Value) -> Value {
    sized(json!("100%"), json!("auto"), view)
}

fn item(text: &str) -> Value {
    acting(wide(label(text)), "list_item")
}

fn todo(items: Vec<Value>) -> Value {
    acting(list("vertical", items), "list_view")
}

fn grid(cells: &[&str], extra: Value) -> Value {
    let cells: Vec<Value> = cells
        .iter()
        .map(|it| json!({ "view": label(it) }))
        .collect();
    let grid = json!({
        "type": "grid_layout", "identifier": "cards", "items": cells,
        "config": { "columns": { "type": "fixed", "count": 2 } },
    });
    merged(grid, extra)
}

#[gpui::test]
fn a_list_says_how_many_items_it_has(cx: &mut TestAppContext) {
    let hidden = visible_when(label("Read"), "all", json!(true));
    let hidden = acting(wide(hidden), "list_item");
    let items = vec![wide(label("To do")), item("Eat"), hidden, item("Sleep")];
    let views = vec![todo(items), setter("more", "all", json!(true))];
    let mut scene = Scene::open(cx, full(with_state(column(views))));
    let short = [
        "List",
        "  Label To do",
        "  ListItem, 1 of 2",
        "    Label Eat",
        "  ListItem, 2 of 2",
        "    Label Sleep",
    ];
    assert_eq!(scene.outline("List"), short);

    scene.click("more");
    let long = [
        "List",
        "  Label To do",
        "  ListItem, 1 of 3",
        "    Label Eat",
        "  ListItem, 2 of 3",
        "    Label Read",
        "  ListItem, 3 of 3",
        "    Label Sleep",
    ];
    assert_eq!(scene.outline("List"), long);
}

#[gpui::test]
fn the_cells_of_a_grid_are_the_items_of_its_list(cx: &mut TestAppContext) {
    let around = json!({ "header": wide(label("Top")), "footer": wide(label("End")) });
    let cards = acting(grid(&["One", "Two"], around), "list_view");
    let mut scene = Scene::open(cx, full(column(vec![cards])));
    let heard = [
        "List",
        "  Label Top",
        "  ListItem, 1 of 2",
        "    Label One",
        "  ListItem, 2 of 2",
        "    Label Two",
        "  Label End",
    ];
    assert_eq!(scene.outline("List"), heard);
}

#[gpui::test]
fn a_list_in_an_item_counts_for_itself(cx: &mut TestAppContext) {
    let inner = acting(wide(todo(vec![item("Bread"), item("Milk")])), "list_item");
    let mut scene = Scene::open(cx, full(todo(vec![inner, item("Sleep")])));
    let heard = [
        "List",
        "  ListItem, 1 of 2",
        "    List",
        "      ListItem, 1 of 2",
        "        Label Bread",
        "      ListItem, 2 of 2",
        "        Label Milk",
        "  ListItem, 2 of 2",
        "    Label Sleep",
    ];
    assert_eq!(scene.outline("List"), heard);
}

#[gpui::test]
fn the_items_of_a_list_are_counted_as_they_show(cx: &mut TestAppContext) {
    let ordered =
        |text: &str, order: i32| merged(item(text), json!({ "config": { "order": order } }));
    let items = vec![
        ordered("Third", 3),
        ordered("First", 1),
        ordered("Second", 2),
    ];
    let mut scene = Scene::open(cx, full(todo(items)));
    let heard = [
        "List",
        "  ListItem, 1 of 3",
        "    Label First",
        "  ListItem, 2 of 3",
        "    Label Second",
        "  ListItem, 3 of 3",
        "    Label Third",
    ];
    assert_eq!(scene.outline("List"), heard);
}

/// As in the Web SDK: only a list knows how many items there are.
#[gpui::test]
fn an_item_outside_of_a_list_has_no_number(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(list("vertical", vec![item("Alone")])));
    assert_eq!(scene.outline("ListItem"), ["ListItem", "  Label Alone"]);
    assert_eq!(scene.outline("List"), [] as [&str; 0]);
}

#[gpui::test]
fn a_list_that_can_be_tapped_stays_a_list(cx: &mut TestAppContext) {
    let set = json!({ "type": "set", "key": "all", "value": true });
    let tap = json!({ "event_handlers": [{ "type": "tap", "state_actions": [set] }] });
    let hidden = visible_when(label("Read"), "all", json!(true));
    let views = vec![merged(todo(vec![item("Eat")]), tap), hidden];
    let mut scene = Scene::open(cx, full(with_state(column(views))));
    let heard = ["List", "  ListItem, 1 of 1", "    Label Eat"];
    assert_eq!(scene.outline("List"), heard);
    assert!(!scene.has("Read"));
    scene.click("Eat");
    assert!(scene.has("Read"));
}

#[gpui::test]
fn a_list_looks_like_the_same_layout_that_is_none(cx: &mut TestAppContext) {
    let mut places = |role: fn(Value, &str) -> Value| {
        let margin = json!({ "margin": { "top": 5, "start": 20, "end": 10, "bottom": 5 } });
        let items = vec![
            sized(json!("50%"), json!("auto"), label("half")),
            merged(wide(label("apart")), margin),
            sized(json!(80), json!("100%"), label("rest")),
        ];
        let items = items.into_iter().map(|it| role(it, "list_item"));
        let views = role(list("vertical", items.collect()), "list_view");
        let mut scene = Scene::open(cx, full(views));
        ["half", "apart", "rest"].map(|name| scene.at(name))
    };
    assert_eq!(places(acting), places(|view, _| view));
}
