//! Where a grid puts its items. The places are those at which the Web SDK 2.25.2
//! shows the same layouts, except where a test says otherwise.

use airship_layout::environment::LayoutDirection;
use airship_layout::model::AirshipLayout;
use gpui::{Pixels, Point, TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::{column, empty, hex, label, list, merged, sized, visible_when};
use crate::support::{Host, Scene, full};

/// The left, the top, the width and the height of an item in its grid.
type Place = (&'static str, [f32; 4]);

/// An item as wide as its cell and 30 high, unless `place` says otherwise.
fn item(name: &str, place: Value) -> Value {
    merged(sized(json!("100%"), json!(30), label(name)), place)
}

fn items(names: &[&str]) -> Vec<Value> {
    names.iter().map(|name| item(name, json!({}))).collect()
}

fn as_high(height: impl Into<Value>) -> Value {
    json!({ "size": { "width": "100%", "height": height.into() } })
}

/// An item that takes a part of the height, with content this high.
fn part(name: &str, height: &str, content: f64) -> Value {
    let content = sized(json!("100%"), json!(content), empty("#DDDDDD"));
    let view = merged(
        list("vertical", vec![content]),
        json!({ "identifier": name }),
    );
    sized(json!("100%"), json!(height), view)
}

fn grid(config: Value, items: Vec<Value>) -> Value {
    json!({ "type": "grid_layout", "identifier": "cards", "config": config, "items": items })
}

fn columns(count: u32) -> Value {
    json!({ "type": "fixed", "count": count })
}

/// As many columns as fit, up to `max`, each from `least` to `most` wide.
fn fitting(max: u32, least: f64, most: Option<f64>) -> Value {
    let points = |size: f64| json!({ "type": "fixed", "size": size });
    json!({
        "type": "fit", "max": max, "min_width": points(least), "max_width": most.map(points),
    })
}

fn fixed(space: f64) -> Value {
    json!({ "type": "fixed", "space": space })
}

fn spread(least: f64, most: Option<f64>) -> Value {
    json!({ "type": "spread", "min_space": least, "max_space": most })
}

/// `grid` at the top of a scene, 300 wide.
fn sheet(grid: Value, height: Value) -> AirshipLayout {
    let item = json!({
        "position": { "horizontal": "center", "vertical": "top" },
        "size": { "width": 300, "height": height },
        "view": grid,
    });
    full(json!({ "type": "container", "items": [item] }))
}

fn compare(scene: &mut Scene<'_>, places: &[Place]) {
    let origin = scene.at("cards").origin;
    let found = places.iter().map(|(name, _)| {
        let at = scene.at(name) - origin;
        let place = [at.left(), at.top(), at.size.width, at.size.height];
        (*name, place.map(f32::from))
    });
    let found: Vec<Place> = found.collect();
    let is_near = |(found, wanted): (&Place, &Place)| {
        let mut sides = found.1.iter().zip(wanted.1);
        sides.all(|(found, wanted)| (found - wanted).abs() < 0.6)
    };
    assert!(
        found.iter().zip(places).all(is_near),
        "\n found {found:.1?}\nwanted {places:.1?}"
    );
}

/// Shows `grid` 300 wide and 300 high.
fn expect_places(cx: &mut TestAppContext, grid: Value, places: &[Place]) {
    compare(&mut Scene::open(cx, sheet(grid, json!(300))), places);
}

#[gpui::test]
fn items_take_the_columns_that_they_name(cx: &mut TestAppContext) {
    let start = |column: u32| json!({ "config": { "column_start": column } });
    let span = |columns: u32| json!({ "config": { "column_span": columns } });
    let items = vec![
        item("a", start(1)),
        item("b", start(0)),
        item("c", json!({})),
        item("d", start(2)),
        item("e", span(2)),
        item("f", span(5)),
        item("g", start(3)),
    ];
    let config = json!({
        "columns": columns(3), "column_spacing": fixed(6.), "row_spacing": fixed(10.),
    });
    let places = [
        ("a", [102., 0., 96., 30.]),
        ("b", [0., 40., 96., 30.]),
        ("c", [102., 40., 96., 30.]),
        ("d", [204., 40., 96., 30.]),
        ("e", [0., 80., 198., 30.]),
        ("f", [0., 120., 300., 30.]),
        ("g", [204., 160., 96., 30.]),
    ];
    expect_places(cx, grid(config, items), &places);
}

/// A row in which an item names its column stays as it is.
#[gpui::test]
fn an_item_of_an_unknown_type_keeps_its_cell(cx: &mut TestAppContext) {
    let mut items = items(&["a", "b", "c"]);
    let unknown = json!({ "type": "hologram" });
    items.insert(1, sized(json!("100%"), json!(30), unknown));
    expect_places(
        cx,
        grid(json!({ "columns": columns(3) }), items),
        &[
            ("a", [0., 0., 100., 30.]),
            ("b", [200., 0., 100., 30.]),
            ("c", [0., 30., 100., 30.]),
        ],
    );
}

#[gpui::test]
fn every_row_that_is_not_full_goes_where_the_grid_says(cx: &mut TestAppContext) {
    let config = |position: &str| {
        json!({
            "columns": columns(3), "column_spacing": fixed(6.), "partial_row_position": position,
        })
    };
    let start = |column: u32| json!({ "config": { "column_start": column } });
    let span = |columns: u32| json!({ "config": { "column_span": columns } });
    let items = vec![
        item("a", json!({})),
        item("b", json!({})),
        item("c", span(2)),
        item("d", span(2)),
        item("e", json!({})),
        item("f", json!({})),
        item("g", start(1)),
    ];
    let places = [
        ("a", [51., 0., 96., 30.]),
        ("b", [153., 0., 96., 30.]),
        ("c", [51., 30., 198., 30.]),
        ("d", [0., 60., 198., 30.]),
        ("e", [204., 60., 96., 30.]),
        ("f", [0., 90., 96., 30.]),
        ("g", [102., 90., 96., 30.]),
    ];
    expect_places(cx, grid(config("center"), items), &places);
    let items = vec![
        item("a", json!({})),
        item("b", span(3)),
        item("c", json!({})),
        item("d", start(1)),
        item("e", span(2)),
    ];
    let places = [
        ("a", [204., 0., 96., 30.]),
        ("b", [0., 30., 300., 30.]),
        ("c", [0., 60., 96., 30.]),
        ("d", [102., 60., 96., 30.]),
        ("e", [102., 90., 198., 30.]),
    ];
    expect_places(cx, grid(config("end"), items), &places);
}

#[gpui::test]
fn gaps_take_the_space_that_the_cells_leave(cx: &mut TestAppContext) {
    let config = json!({
        "columns": fitting(3, 60., Some(80.)),
        "column_spacing": spread(8., None), "row_spacing": spread(4., Some(30.)),
    });
    let places = [
        ("a", [0., 0., 80., 30.]),
        ("b", [110., 0., 80., 30.]),
        ("c", [220., 0., 80., 30.]),
        ("d", [0., 60., 80., 30.]),
        ("e", [110., 60., 80., 30.]),
    ];
    expect_places(cx, grid(config, items(&["a", "b", "c", "d", "e"])), &places);
}

#[gpui::test]
fn a_header_and_a_footer_keep_the_least_gap_to_the_cells(cx: &mut TestAppContext) {
    let config = json!({
        "columns": fitting(2, 60., Some(80.)),
        "column_spacing": spread(6., Some(50.)), "row_spacing": spread(10., Some(200.)),
        "content_position": { "horizontal": "end", "vertical": "bottom" },
    });
    let edges = json!({
        "header": sized(json!("100%"), json!(20), label("head")),
        "footer": sized(json!("100%"), json!(24), label("foot")),
    });
    let places = [
        ("head", [90., 0., 210., 20.]),
        ("a", [90., 30., 80., 30.]),
        ("b", [220., 30., 80., 30.]),
        ("c", [90., 236., 80., 30.]),
        ("foot", [90., 276., 210., 24.]),
    ];
    let cards = grid(config, items(&["a", "b", "c"]));
    expect_places(cx, merged(cards, edges), &places);

    let config = json!({
        "columns": columns(2),
        "column_spacing": spread(12., None), "row_spacing": spread(10., None),
    });
    let margin = json!({ "margin": { "top": 5, "start": 7 } });
    let edges = json!({
        "header": sized(json!("50%"), json!(20), label("head")),
        "footer": merged(sized(json!(40), json!(24), label("foot")), margin),
    });
    let places = [
        ("head", [75., 0., 150., 20.]),
        ("a", [0., 30., 144., 30.]),
        ("b", [156., 30., 144., 30.]),
        ("c", [0., 231., 144., 30.]),
        ("foot", [133.5, 276., 40., 24.]),
    ];
    let cards = grid(config, items(&["a", "b", "c"]));
    expect_places(cx, merged(cards, edges), &places);
}

#[gpui::test]
fn a_header_and_a_footer_go_where_they_say(cx: &mut TestAppContext) {
    let config = json!({
        "columns": columns(2), "column_spacing": fixed(12.), "row_spacing": fixed(10.),
    });
    let at = |horizontal: &str| json!({ "position": { "horizontal": horizontal } });
    let foot = merged(
        sized(json!(40), json!(24), label("foot")),
        json!({ "margin": { "end": 7 } }),
    );
    let edges = json!({
        "header": merged(sized(json!("50%"), json!(20), label("head")), at("start")),
        "footer": merged(foot, at("end")),
    });
    let places = [
        ("head", [0., 0., 150., 20.]),
        ("a", [0., 30., 144., 30.]),
        ("c", [0., 70., 144., 30.]),
        ("foot", [253., 110., 40., 24.]),
    ];
    let cards = grid(config, items(&["a", "b", "c"]));
    expect_places(cx, merged(cards, edges), &places);
}

/// GPUI clips to rectangles, so what reaches into a round corner is round itself.
#[gpui::test]
fn a_header_and_a_footer_are_as_round_as_the_edge_that_they_reach(cx: &mut TestAppContext) {
    let mut corners = |columns: Value, vertical: &str| {
        let position = json!({ "horizontal": "center", "vertical": vertical });
        let config = json!({ "columns": columns, "content_position": position });
        let red = |name: &str| {
            let view = merged(list("vertical", vec![]), json!({ "identifier": name }));
            let view = merged(view, json!({ "background_color": hex("#FF0000") }));
            sized(json!("100%"), json!(30), view)
        };
        let edges = json!({
            "border": { "radius": 20 }, "header": red("head"), "footer": red("foot"),
        });
        let cards = merged(grid(config, items(&["a"])), edges);
        let mut scene = Scene::open(cx, sheet(cards, json!(300)));
        scene.wait(0.5);
        ["head", "foot"].map(|name| {
            let place = scene.at(name);
            let (near, far) = (place.origin, place.bottom_right());
            // The arc of 20 points passes 5.9 points from the corner.
            let mut is_round = |corner: Point<Pixels>, across: f32, down: f32| {
                let at = corner + point(px(across), px(down));
                !scene.colors_at(at).contains(&0xFF0000)
            };
            [
                [is_round(near, 5., 5.), is_round(place.top_right(), -5., 5.)],
                [
                    is_round(place.bottom_left(), 5., -5.),
                    is_round(far, -5., -5.),
                ],
            ]
        })
    };
    let [square, round] = [[false; 2], [true; 2]];
    let head_is_round = [[round, square], [square, square]];
    let foot_is_round = [[square, square], [square, round]];
    assert_eq!(corners(columns(1), "top"), head_is_round);
    assert_eq!(corners(columns(1), "bottom"), foot_is_round);
    let narrow = fitting(1, 60., Some(80.));
    assert_eq!(corners(narrow, "top"), [[square; 2]; 2]);
}

#[gpui::test]
fn the_cells_go_where_the_grid_says(cx: &mut TestAppContext) {
    let config = json!({
        "columns": fitting(3, 60., Some(80.)), "partial_row_position": "center",
        "content_position": { "horizontal": "center", "vertical": "bottom" },
    });
    let places = [
        ("a", [30., 240., 80., 30.]),
        ("b", [110., 240., 80., 30.]),
        ("c", [190., 240., 80., 30.]),
        ("d", [70., 270., 80., 30.]),
        ("e", [150., 270., 80., 30.]),
    ];
    expect_places(cx, grid(config, items(&["a", "b", "c", "d", "e"])), &places);

    let config = json!({
        "columns": fitting(2, 60., Some(80.)),
        "column_spacing": fixed(6.), "row_spacing": fixed(10.),
        "content_position": { "horizontal": "end", "vertical": "center" },
    });
    let edges = json!({
        "header": sized(json!("100%"), json!(20), label("head")),
        "footer": sized(json!("100%"), json!(24), label("foot")),
    });
    let places = [
        ("head", [134., 83., 166., 20.]),
        ("a", [134., 113., 80., 30.]),
        ("b", [220., 113., 80., 30.]),
        ("c", [134., 153., 80., 30.]),
        ("foot", [134., 193., 166., 24.]),
    ];
    let cards = grid(config, items(&["a", "b", "c"]));
    expect_places(cx, merged(cards, edges), &places);

    let config = json!({
        "columns": fitting(3, 60., Some(80.)), "content_position": { "horizontal": "center" },
    });
    let places = [
        ("a", [30., 135., 80., 30.]),
        ("b", [110., 135., 80., 30.]),
        ("c", [190., 135., 80., 30.]),
    ];
    expect_places(cx, grid(config, items(&["a", "b", "c"])), &places);
}

#[gpui::test]
fn cells_that_do_not_fit_reach_out_at_the_other_side(cx: &mut TestAppContext) {
    let config = json!({
        "columns": columns(1), "row_spacing": fixed(80.),
        "content_position": { "horizontal": "start", "vertical": "bottom" },
    });
    let places = [
        ("a", [0., -60., 300., 30.]),
        ("b", [0., 50., 300., 30.]),
        ("c", [0., 160., 300., 30.]),
        ("d", [0., 270., 300., 30.]),
    ];
    expect_places(cx, grid(config, items(&["a", "b", "c", "d"])), &places);
}

#[gpui::test]
fn a_grid_without_a_height_is_as_high_as_its_rows(cx: &mut TestAppContext) {
    let config = json!({
        "columns": columns(2),
        "column_spacing": fixed(12.), "row_spacing": spread(10., None),
        "content_position": { "horizontal": "center", "vertical": "center" },
    });
    let hidden = visible_when(label("head"), "is_open", json!(true));
    let header = json!({ "header": sized(json!("100%"), json!(20), hidden) });
    let cards = merged(grid(config, items(&["a", "b", "c"])), header);
    let view = column(vec![cards, label("after")]);
    let mut scene = Scene::open(cx, sheet(view, json!("auto")));
    let places = [
        ("cards", [0., 0., 300., 70.]),
        ("a", [0., 0., 144., 30.]),
        ("b", [156., 0., 144., 30.]),
        ("c", [0., 40., 144., 30.]),
    ];
    compare(&mut scene, &places);
    assert_eq!(scene.at("after").top(), scene.at("cards").bottom());
}

#[gpui::test]
fn a_grid_has_as_many_columns_as_fit(cx: &mut TestAppContext) {
    let config = json!({ "columns": fitting(3, 60., Some(20.)) });
    let places = [
        ("a", [0., 0., 60., 30.]),
        ("b", [60., 0., 60., 30.]),
        ("c", [120., 0., 60., 30.]),
    ];
    expect_places(cx, grid(config, items(&["a", "b", "c"])), &places);
    let config = json!({ "columns": fitting(5, 100.1, None) });
    let places = [
        ("a", [0., 0., 100., 30.]),
        ("b", [100., 0., 100., 30.]),
        ("c", [200., 0., 100., 30.]),
        ("d", [0., 30., 100., 30.]),
    ];
    expect_places(cx, grid(config, items(&["a", "b", "c", "d"])), &places);
}

#[gpui::test]
fn cells_can_have_the_shape_that_the_grid_names(cx: &mut TestAppContext) {
    let config = json!({
        "columns": columns(2), "cell_aspect_ratio": 2,
        "column_spacing": fixed(20.), "row_spacing": fixed(10.),
    });
    let corner = json!({
        "size": { "width": 40, "height": 30 },
        "position": { "horizontal": "end", "vertical": "bottom" },
    });
    let items = vec![
        item("a", json!({})),
        item("b", json!({ "config": { "column_span": 2 } })),
        item("c", corner),
    ];
    let header = json!({ "header": sized(json!("100%"), json!(20), label("head")) });
    let places = [
        ("head", [0., 0., 300., 20.]),
        ("a", [0., 50., 140., 30.]),
        ("b", [0., 130., 300., 30.]),
        ("c", [100., 230., 40., 30.]),
    ];
    expect_places(cx, merged(grid(config, items), header), &places);

    let config = json!({
        "columns": columns(2), "cell_aspect_ratio": 3, "percent_height_basis": "tallest_row",
    });
    let items = vec![
        item("a", as_high(70)),
        item("b", json!({})),
        item("c", as_high("50%")),
        item("d", as_high(40)),
        part("e", "50%", 60.),
    ];
    let places = [
        ("a", [0., -10., 150., 70.]),
        ("b", [150., 10., 150., 30.]),
        ("c", [0., 62.5, 150., 25.]),
        ("d", [150., 55., 150., 40.]),
        ("e", [0., 100., 150., 50.]),
    ];
    expect_places(cx, grid(config, items), &places);
}

#[gpui::test]
fn a_part_of_the_height_is_a_part_of_the_row(cx: &mut TestAppContext) {
    let config = json!({ "columns": columns(2), "row_spacing": fixed(10.) });
    let items = vec![
        item("a", as_high("100%")),
        item("b", json!({})),
        item("c", as_high("50%")),
        item("d", as_high(90)),
    ];
    let places = [
        ("a", [0., 0., 150., 30.]),
        ("b", [150., 0., 150., 30.]),
        ("c", [0., 62.5, 150., 45.]),
        ("d", [150., 40., 150., 90.]),
    ];
    expect_places(cx, grid(config.clone(), items), &places);

    let beside = json!({
        "size": { "width": "50%", "height": "50%" },
        "position": { "horizontal": "end", "vertical": "top" },
        "margin": { "top": 4, "bottom": 6, "start": 10 },
    });
    let margin = json!({ "margin": { "top": 5, "bottom": 15 } });
    let items = vec![
        item("a", beside),
        item("b", merged(as_high(80), margin)),
        item("c", as_high("100%")),
        part("d", "100%", 60.),
    ];
    let places = [
        ("a", [85., 4., 65., 50.]),
        ("b", [150., 5., 150., 80.]),
        ("c", [0., 110., 150., 60.]),
        ("d", [150., 110., 150., 60.]),
    ];
    expect_places(cx, grid(config, items), &places);
}

/// Also when the part is smaller than that, and when nothing else in the row says
/// how high the row is.
#[gpui::test]
fn a_part_of_the_height_has_room_for_its_content(cx: &mut TestAppContext) {
    let config = json!({ "columns": columns(2), "row_spacing": fixed(10.) });
    let items = vec![
        part("a", "50%", 60.),
        item("b", json!({})),
        part("c", "50%", 16.8),
        part("d", "100%", 60.),
        part("e", "50%", 60.),
    ];
    let places = [
        ("a", [0., 0., 150., 60.]),
        ("b", [150., 15., 150., 30.]),
        ("c", [0., 91.6, 150., 16.8]),
        ("d", [150., 70., 150., 60.]),
        ("e", [0., 140., 150., 60.]),
    ];
    expect_places(cx, grid(config, items), &places);
}

#[gpui::test]
fn rows_with_a_part_of_the_height_can_be_as_high_as_the_tallest(cx: &mut TestAppContext) {
    let config = json!({
        "columns": columns(2), "row_spacing": fixed(10.), "percent_height_basis": "tallest_row",
    });
    let items = vec![
        item("a", as_high("100%")),
        item("b", json!({})),
        item("c", as_high("100%")),
        item("d", as_high(90)),
        item("e", json!({})),
        item("f", json!({})),
    ];
    let places = [
        ("a", [0., 0., 150., 90.]),
        ("b", [150., 30., 150., 30.]),
        ("c", [0., 100., 150., 90.]),
        ("d", [150., 100., 150., 90.]),
        ("e", [0., 200., 150., 30.]),
        ("f", [150., 200., 150., 30.]),
    ];
    expect_places(cx, grid(config.clone(), items), &places);

    let items = vec![
        part("a", "50%", 60.),
        item("b", json!({})),
        item("c", as_high("50%")),
        item("d", as_high("100%")),
        item("e", as_high(90)),
        item("f", as_high("50%")),
    ];
    let places = [
        ("a", [0., 15., 150., 60.]),
        ("b", [150., 30., 150., 30.]),
        ("c", [0., 122.5, 150., 45.]),
        ("d", [150., 100., 150., 90.]),
        ("e", [0., 200., 150., 90.]),
        ("f", [150., 222.5, 150., 45.]),
    ];
    expect_places(cx, grid(config, items), &places);
}

#[gpui::test]
fn rows_without_a_part_of_the_height_keep_their_own(cx: &mut TestAppContext) {
    let config = json!({
        "columns": columns(2), "row_spacing": spread(4., Some(12.)),
        "percent_height_basis": "tallest_row",
        "content_position": { "horizontal": "start", "vertical": "bottom" },
    });
    let margin = json!({ "margin": { "top": 3, "bottom": 5 } });
    let items = vec![
        item("a", as_high(70)),
        item("b", json!({})),
        item("c", as_high("50%")),
        item("d", as_high(40)),
        item("e", merged(as_high("100%"), margin)),
        item("f", json!({})),
    ];
    let header = json!({ "header": part("head", "100%", 16.8) });
    let places = [
        ("head", [0., 105.2, 300., 16.8]),
        ("a", [0., 126., 150., 70.]),
        ("b", [150., 146., 150., 30.]),
        ("c", [0., 218., 150., 20.]),
        ("d", [150., 208., 150., 40.]),
        ("e", [0., 263., 150., 32.]),
        ("f", [150., 265., 150., 30.]),
    ];
    expect_places(cx, merged(grid(config, items), header), &places);
}

#[gpui::test]
fn a_grid_begins_where_the_text_does(cx: &mut TestAppContext) {
    let config = json!({
        "columns": fitting(3, 60., Some(80.)), "column_spacing": fixed(6.),
        "partial_row_position": "end",
    });
    let mut items = items(&["a", "b", "c", "d"]);
    items.push(item("e", json!({ "config": { "column_span": 2 } })));
    items.push(item("f", json!({ "config": { "column_start": 1 } })));
    let layout = sheet(grid(config, items), json!(300));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    let places = [
        ("a", [220., 0., 80., 30.]),
        ("b", [134., 0., 80., 30.]),
        ("c", [48., 0., 80., 30.]),
        ("d", [220., 30., 80., 30.]),
        ("e", [48., 30., 166., 30.]),
        ("f", [134., 60., 80., 30.]),
    ];
    compare(&mut scene, &places);
}

/// The Web SDK shows nothing of an item outside of its cell. The margins are in the cell.
#[gpui::test]
fn a_cell_cuts_off_what_is_drawn_around_its_item(cx: &mut TestAppContext) {
    let shadow = json!({ "shadow": { "selectors": [{ "shadow": { "box_shadow": {
        "color": hex("#0000FF"), "radius": 10, "blur_radius": 0, "offset_x": 0, "offset_y": 0,
    } } }] } });
    let item = |margin: i32| {
        let view = merged(empty("#FF0000"), shadow.clone());
        let place = json!({ "margin": { "top": margin, "bottom": margin } });
        merged(sized(json!(40), json!(30), view), place)
    };
    let config = json!({ "columns": columns(1), "row_spacing": fixed(20.) });
    let ends = json!({ "header": item(0), "footer": item(0) });
    let view = merged(grid(config, vec![item(0), item(4)]), ends);
    let mut scene = Scene::settled(cx, full(view));
    let corner = scene.at("cards").origin;
    let middle = scene.at("cards").size.width / 2.;
    // From the top: 0 to 30, 50 to 80, 100 to 138 with margins of 4, and 158 to 188.
    let shows = |down: f32| scene.shadows_at(corner + point(middle, px(down))) > 0;
    let seen = [32., 48., 82., 98., 102., 136., 140., 156., 190.].map(shows);
    assert_eq!(
        seen,
        [false, false, false, false, true, true, false, false, false]
    );
}

/// The same goes for a grid without anything that only the rest of the layouts has.
#[gpui::test]
fn a_cell_of_a_plain_grid_cuts_off_what_is_drawn_around_its_item(cx: &mut TestAppContext) {
    let item = merged(
        empty("#FF0000"),
        json!({ "shadow": { "selectors": [{ "shadow": { "box_shadow": {
            "color": hex("#0000FF"), "radius": 10, "blur_radius": 0, "offset_x": 0, "offset_y": 0,
        } } }] } }),
    );
    let item = |margin: i32| {
        let place = json!({ "margin": { "top": margin, "bottom": margin } });
        merged(sized(json!(40), json!(30), item.clone()), place)
    };
    let config = json!({ "columns": columns(1), "row_spacing": fixed(20.) });
    let mut scene = Scene::settled(cx, full(grid(config, vec![item(0), item(4)])));
    let corner = scene.at("cards").origin;
    let middle = scene.at("cards").size.width / 2.;
    // From the top: 0 to 30, and 50 to 88 with margins of 4.
    let shows = |down: f32| scene.shadows_at(corner + point(middle, px(down))) > 0;
    let seen = [32., 48., 52., 86., 90.].map(shows);
    assert_eq!(seen, [false, false, true, true, false]);
}

#[gpui::test]
fn rows_that_do_not_fit_are_cut_at_the_grid(cx: &mut TestAppContext) {
    let high = sized(json!("100%"), json!(60), empty("#00FF00"));
    let grid = grid(json!({ "columns": columns(1) }), vec![high]);
    let button = json!({ "type": "button_layout", "identifier": "go", "view": grid });
    for (view, height, seen) in [
        (&grid, json!(44), 44.),
        (&button, json!(44), 44.),
        (&grid, json!("auto"), 60.),
    ] {
        let mut scene = Scene::settled(cx, sheet(view.clone(), height));
        let bounds = [0., 0., 300., seen];
        assert_eq!(scene.boxes("cards", 0x00FF00), [bounds], "{view}");
    }
}
