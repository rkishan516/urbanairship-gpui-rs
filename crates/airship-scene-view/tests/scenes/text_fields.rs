//! How large text fields and dropdowns are, and where they draw their text.

use airship_layout::environment::LayoutDirection;
use airship_scene_view::{HostStyle, ScrollbarColors, ScrollbarWidth};
use gpui::{TestAppContext, point, px, rgb};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full, layout};

/// What a field without a width takes in the font of the tests at 16 px: 19 letters of 9.6 px,
/// which count as 10, the 24 px of the widest one and 5 px of padding on each side.
const OWN_WIDTH: f32 = 224.;

fn auto(view: Value) -> Value {
    sized(json!("auto"), json!("auto"), view)
}

fn width(scene: &mut Scene<'_>, field: &'static str) -> f32 {
    scene.at(field).size.width.as_f32()
}

/// Measured with the Web SDK, where such a field has 15 px less for its text.
#[gpui::test]
fn a_full_text_area_has_the_scroll_bar_of_the_app(cx: &mut TestAppContext) {
    let area = || {
        let field = text_input("notes", "text_multiline", json!({}));
        let field = sized(json!(200), json!(60), field);
        full(form(vec![list("vertical", vec![field])]))
    };
    let lines = ["line"; 12].join("\n");
    let mut scene = Scene::settled(cx, area());
    assert!(!scene.has("scrollbar"));
    scene.fill("notes", &lines);
    let field = scene.at("notes");
    let bar = scene.at("scrollbar");
    assert_eq!([bar.right(), bar.top()], [field.right(), field.top()]);
    assert_eq!([bar.size.width, bar.size.height], [px(15.), px(60.)]);

    let look = HostStyle {
        scrollbar_width: ScrollbarWidth::Thin,
        scrollbar_colors: Some(ScrollbarColors {
            thumb: rgb(0x336699).into(),
            track: rgb(0xEEDDCC).into(),
        }),
        ..HostStyle::default()
    };
    scene.host.host_style.set(look);
    scene.view.update(scene.cx, |_, cx| cx.notify());
    scene.wait(0.5);
    assert_eq!(scene.boxes("scrollbar", 0xeeddcc), [[0., 0., 10., 60.]]);

    let mut scene = Scene::with(cx, area(), Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    scene.fill("notes", &lines);
    assert_eq!(scene.at("scrollbar").left(), scene.at("notes").left());
}

/// Measured with the Web SDK, whose fields have the size of an `<input size="20">`.
#[gpui::test]
fn a_field_without_a_width_has_room_for_twenty_letters(cx: &mut TestAppContext) {
    let long = json!({ "place_holder": "Longer than the whole field, which does not matter" });
    let border = json!({ "border": { "stroke_color": hex("#ff0000"), "stroke_width": 3 } });
    let row = list(
        "horizontal",
        vec![
            auto(text_input("beside", "text", json!({}))),
            auto(label("a")),
        ],
    );
    let views = vec![
        auto(text_input("name", "text", json!({}))),
        auto(text_input("age", "number", json!({}))),
        auto(text_input("email", "email", long)),
        auto(text_input("framed", "text", border)),
        auto(row),
        sized(
            json!("auto"),
            json!(40),
            text_input("high", "text", json!({})),
        ),
    ];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    for field in ["name", "age", "email", "beside", "high"] {
        assert_eq!(width(&mut scene, field), OWN_WIDTH, "{field}");
    }
    assert_eq!(width(&mut scene, "framed"), OWN_WIDTH + 6.);
    scene.fill("name", "Longer than the whole field, which does not matter");
    assert_eq!(width(&mut scene, "name"), OWN_WIDTH);
}

#[gpui::test]
fn a_field_without_a_width_shrinks_to_its_container(cx: &mut TestAppContext) {
    let position = json!({ "horizontal": "center", "vertical": "center" });
    let item = merged(
        auto(text_input("name", "text", json!({}))),
        json!({ "position": position }),
    );
    let narrow = json!({ "type": "container", "items": [item] });
    let views = vec![sized(json!(150), json!(60), narrow)];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    assert_eq!(width(&mut scene, "name"), 150.);
}

/// Measured with the Web SDK, whose text areas without any size grow with their text.
#[gpui::test]
fn a_text_area_without_a_size_grows_inside_its_container(cx: &mut TestAppContext) {
    let notes = auto(text_input("notes", "text_multiline", json!({})));
    let column = list("vertical", vec![notes.clone()]);
    let send = sized(json!(20), json!(20), button("send", json!({})));
    let row = list("horizontal", vec![notes, send]);
    for (content, widest) in [(column, 300.), (row, 280.)] {
        let content = sized(json!(300), json!("auto"), content);
        let mut scene = Scene::settled(cx, full(form(vec![list("vertical", vec![content])])));
        assert_eq!(width(&mut scene, "notes"), 11.);
        scene.fill("notes", "one");
        assert!((width(&mut scene, "notes") - 38.8).abs() < 0.26);
        scene.fill("notes", &["word"; 20].join(" "));
        let size = scene.at("notes").size;
        let is_full = widest - 48. < size.width.as_f32() && size.width.as_f32() <= widest + 0.26;
        assert!(is_full, "{size:?} of {widest}");
        assert!(size.height > px(60.), "{size:?}");
        // A word that is wider than the row breaks too.
        scene.fill("notes", &"m".repeat(60));
        let size = scene.at("notes").size;
        assert!(
            size.width.as_f32() <= widest + 0.26 && size.height > px(40.),
            "{size:?}"
        );
    }
}

/// Measured with the Web SDK at 480 points, with the button 40 wide.
#[gpui::test]
fn a_text_area_without_a_size_grows_no_wider_than_the_room_of_automatic_boxes(
    cx: &mut TestAppContext,
) {
    let notes = || auto(text_input("notes", "text_multiline", json!({})));
    let send = || sized(json!(40), json!(20), button("send", json!({})));
    let column = |view| list("vertical", vec![view]);
    let row = || auto(list("horizontal", vec![notes(), send()]));
    let stack = auto(json!({ "type": "container", "items": [
        merged(notes(), json!({ "position": { "horizontal": "center", "vertical": "center" } })),
    ] }));
    let narrow = sized(json!(300), json!("auto"), column(row()));
    for (content, widest) in [
        (row(), 440.),
        (narrow, 260.),
        (auto(column(notes())), 480.),
        (stack, 480.),
    ] {
        let mut scene = Scene::settled(cx, full(form(vec![column(content)])));
        scene.resize_window(480., 640.);
        scene.fill("notes", &["word"; 48].join(" "));
        let size = scene.at("notes").size;
        let is_full = widest - 48. < size.width.as_f32() && size.width.as_f32() <= widest + 0.26;
        assert!(is_full, "{size:?} of {widest}");
        assert!(size.height > px(40.), "{size:?}");
    }
}

/// Measured with the Web SDK, where such a field is a `<textarea cols="20">`: 20 letters and the
/// room for a scroll bar, whatever is in it.
#[gpui::test]
fn a_text_area_with_only_a_height_has_room_for_twenty_letters(cx: &mut TestAppContext) {
    let notes = text_input("notes", "text_multiline", json!({}));
    let notes = sized(json!("auto"), json!(60), notes);
    let area = |notes: &Value| full(form(vec![list("vertical", vec![notes.clone()])]));
    let mut scene = Scene::settled(cx, area(&notes));
    assert_eq!(width(&mut scene, "notes"), 225.);
    scene.fill("notes", &["word"; 60].join(" "));
    assert_eq!(width(&mut scene, "notes"), 225.);
    for (bar, wanted) in [(ScrollbarWidth::Thin, 220.), (ScrollbarWidth::None, 210.)] {
        scene.host.host_style.set(HostStyle {
            scrollbar_width: bar,
            ..HostStyle::default()
        });
        scene.view.update(scene.cx, |_, cx| cx.notify());
        scene.wait(0.5);
        assert_eq!(width(&mut scene, "notes"), wanted, "{bar:?}");
    }
}

/// Measured with the Web SDK on a page in the light and in the dark scheme.
#[gpui::test]
fn selected_text_is_white_on_the_blue_of_a_browser(cx: &mut TestAppContext) {
    let look = json!({ "text_appearance": {
        "font_size": 16, "color": hex("#00FF00"), "styles": ["underlined"],
    } });
    for (kind, dark_mode) in [("text", false), ("text", true), ("text_multiline", false)] {
        let field = text_input("name", kind, look.clone());
        let field = sized(json!(200), json!(40), field);
        let area = full(form(vec![list("vertical", vec![field])]));
        let mut scene = Scene::with(cx, area, Host::default(), move |options| {
            options.environment.dark_mode = dark_mode;
        });
        scene.wait(0.5);
        scene.fill("name", "abcd");
        scene.press("home shift-right shift-right");
        let origin = scene.at("name").origin.x.as_f32() + 5.;
        // The lines under the letters show which of them have which colour.
        let lines = scene.cx.update(|window, _| {
            let scale = window.scale_factor();
            let lines = window.painted_underlines().into_iter().map(|line| {
                let shown = line.bounds.intersect(&line.content_mask.bounds);
                let edges = [shown.left(), shown.right()].map(|x| x.as_f32() / scale - origin);
                (edges.map(f32::round), line.color)
            });
            let lines = lines.filter(|([left, right], _)| left < right);
            lines.collect::<Vec<_>>()
        });
        let green = rgb(0x00FF00).into();
        assert_eq!(
            lines,
            [([19., 39.], green), ([0., 20.], gpui::white())],
            "{kind}"
        );
        let selected = scene.at("name").origin + point(px(10.), px(20.));
        let field = scene.at("name").origin + point(px(100.), px(20.));
        assert_eq!(scene.color_at(field), 0xffffff);
        assert_eq!(scene.color_at(selected), 0x3367d1);
    }
}

/// As a browser does, which cannot tell such options apart afterwards.
#[gpui::test]
fn options_with_one_value_all_show_the_first_of_them(cx: &mut TestAppContext) {
    let options = [
        ("a", "Same"),
        ("b", "Same"),
        ("c", "First"),
        ("c", "Second"),
    ];
    let options = options.map(|(value, label)| json!({ "reporting_value": value, "label": label }));
    let options = json!({ "options": { "type": "default", "options": options } });
    let field = sized(json!(200), json!(40), dropdown(options));
    let mut scene = Scene::settled(cx, full(form(vec![list("vertical", vec![field])])));
    scene.click("size");
    scene.press("escape");
    let shown = ["down"; 5].map(|key| {
        scene.press(key);
        let nodes = scene.spoken();
        let select = nodes.iter().find(|node| node["role"] == "ComboBox");
        select.expect("a dropdown")["value"]
            .as_str()
            .map(str::to_owned)
    });
    let shown = shown.map(Option::unwrap_or_default);
    assert_eq!(shown, ["Same", "Same", "First", "First", "First"]);
}

/// The list has the background of the dropdown on white, as in a browser.
#[gpui::test]
fn the_options_lie_on_the_background_of_the_dropdown(cx: &mut TestAppContext) {
    let look = |color: &str| json!({ "font_size": 16, "color": hex(color) });
    for (text, background, wanted) in [
        ("#000000", Some("#FFEEDD"), 0xffeedd),
        ("#FFFFFF", Some("#CC2200"), 0xcc2200),
        ("#000000", Some("#80FF0000"), 0xff7f7f),
        ("#000000", None, 0xffffff),
        ("#FFFFFF", None, 0x212121),
    ] {
        let mut field = dropdown(json!({ "text_appearance": look(text) }));
        if let Some(color) = background {
            field = merged(field, json!({ "background_color": hex(color) }));
        }
        let field = sized(json!(200), json!(40), field);
        let mut scene = Scene::settled(cx, full(form(vec![list("vertical", vec![field])])));
        scene.click("size");
        let below = scene.at("size").bottom_left() + point(px(100.), px(42.));
        assert_eq!(scene.color_at(below), wanted, "{text} on {background:?}");
    }
}

/// Measured with the Web SDK, for a column and for a row that is too narrow for its fields.
#[gpui::test]
fn fields_without_a_width_shrink_in_a_list(cx: &mut TestAppContext) {
    let views = || {
        let long = json!({ "place_holder": "Longer than what is there for it" });
        let notes = text_input("notes", "text_multiline", json!({}));
        let views = [
            auto(text_input("name", "text", json!({}))),
            sized(json!("auto"), json!(60), notes),
            auto(dropdown(long)),
        ];
        let margin = json!({ "margin": { "start": 4, "end": 4 } });
        views.map(|view| merged(view, margin.clone())).into()
    };
    let mut widths = |direction, space: i32| {
        let narrow = sized(json!(space), json!("auto"), list(direction, views()));
        let mut scene = Scene::settled(cx, full(form(vec![list("vertical", vec![narrow])])));
        ["name", "notes", "size"].map(|field| width(&mut scene, field))
    };
    assert_eq!(widths("vertical", 150), [142.; 3]);
    assert_eq!(widths("horizontal", 300), [92.; 3]);
}

#[gpui::test]
fn a_field_with_a_width_keeps_it(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({}));
    let views = vec![sized(json!(300), json!("auto"), name)];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    assert_eq!(width(&mut scene, "name"), 300.);
}

fn dropdown(extra: Value) -> Value {
    let dropdown = json!({
        "type": "dropdown_input", "identifier": "size",
        "text_appearance": { "font_size": 16, "color": hex("#000000") },
        "options": { "type": "default", "options": [{ "reporting_value": "s", "label": "S" }] },
    });
    merged(dropdown, extra)
}

/// Measured with the Web SDK: a row is as high as the letters of the font reach, 21 px here. The
/// rows of a `<textarea>` and a `<select>` are 1.15 of the font size. The arrow of a dropdown
/// grows with the font of the layout, but not its row.
#[gpui::test]
fn a_field_without_a_height_is_one_row_high(cx: &mut TestAppContext) {
    let border = json!({ "border": { "stroke_color": hex("#ff0000"), "stroke_width": 3 } });
    let look = |size: f64| json!({ "color": hex("#000000"), "font_size": size });
    let mobile = json!({
        "locales": [{ "country_code": "US", "prefix": "+1" }], "text_appearance": look(14.),
    });
    let large = dropdown(json!({ "text_appearance": look(40.) }));
    let views = vec![
        auto(text_input("name", "text", json!({}))),
        auto(text_input("age", "number", border)),
        auto(text_input("notes", "text_multiline", json!({}))),
        auto(dropdown(json!({}))),
        auto(text_input("mobile", "sms", mobile)),
        auto(merged(large, json!({ "identifier": "large" }))),
    ];
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
    let heights = [
        ("name", 31.),
        ("age", 37.),
        ("notes", 28.4),
        ("size", 28.4),
        ("mobile", 28.5),
        ("large", 28.4),
    ];
    for (field, wanted) in heights {
        let height = scene.at(field).size.height.as_f32();
        assert!((height - wanted).abs() < 0.26, "{field}: {height}");
    }
}

/// On the web the control itself is as high as its view, so a press at the edge is in it, and
/// assistive technology finds it there.
#[gpui::test]
fn a_field_is_as_high_as_its_view(cx: &mut TestAppContext) {
    let locales = json!({ "locales": [{ "country_code": "US", "prefix": "+1" }] });
    let views = [
        text_input("name", "text", json!({ "place_holder": "Name" })),
        text_input("age", "number", json!({ "place_holder": "Age" })),
        text_input("phone", "sms", json!({ "place_holder": "Phone" })),
        dropdown(json!({ "content_description": "Size" })),
        text_input("mobile", "sms", locales),
    ];
    let views = views.map(|view| sized(json!(300), json!(60), view));
    let layout = full(form(vec![list("vertical", views.into())]));
    for (field, name) in [
        ("name", "Name"),
        ("age", "Age"),
        ("phone", "Phone"),
        ("size", "Size"),
        ("mobile", "Country code"),
    ] {
        for from_edge in [3., 57.] {
            let mut cx = cx.clone();
            let mut scene = Scene::open(&mut cx, layout.clone());
            let position = scene.at(field).origin + point(px(12.), px(from_edge));
            scene.click_at(position);
            assert_eq!(scene.focused(), name, "{from_edge} px below the top");
        }
    }
}

/// The room after the text is 1.2 of the font size of the layout, for the arrow.
#[gpui::test]
fn a_dropdown_without_a_width_has_room_for_its_longest_option(cx: &mut TestAppContext) {
    let options = |labels: &[&str]| {
        let options = labels.iter();
        let options = options.map(|it| json!({ "reporting_value": it, "label": it }));
        json!({ "type": "default", "options": options.collect::<Vec<_>>() })
    };
    let small = json!({ "font_size": 14, "color": hex("#000000") });
    for (extra, wanted) in [
        (
            json!({ "place_holder": "S", "options": options(&["Longer words", "M"]) }),
            116. + 29.2,
        ),
        (
            json!({ "options": options(&["Red", "Blue"]), "text_appearance": small }),
            39. + 26.8,
        ),
        (
            json!({ "place_holder": "Longer words", "options": options(&["M"]) }),
            116. + 29.2,
        ),
    ] {
        let views = vec![auto(dropdown(extra.clone()))];
        let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
        let width = width(&mut scene, "size");
        assert!((width - wanted).abs() < 0.26, "{extra}: {width}");
    }
}

/// How wide the lines under the words in the box `selector` are.
fn lines_in(scene: &mut Scene<'_>, selector: &'static str) -> Vec<f32> {
    let area = scene.at(selector);
    scene.cx.update(|window, _| {
        let scale = window.scale_factor();
        let area = area.scale(scale);
        let lines = window.painted_underlines().into_iter();
        let lines = lines.filter(|line| area.contains(&line.bounds.center()));
        let width = |line: gpui::Underline| line.bounds.size.width.as_f32() / scale;
        lines.map(width).collect()
    })
}

/// The web draws the flag of the country alone, and an SMS field in the size of the layout. In the
/// font of the tests a flag is two characters of 16.8 px and a letter has 8.4 px.
#[gpui::test]
fn a_phone_number_shows_the_country_without_its_prefix(cx: &mut TestAppContext) {
    let look = json!({ "color": hex("#000000"), "font_size": 14, "styles": ["underlined"] });
    let phone = json!({
        "place_holder": "Phone", "text_appearance": look,
        "locales": [{ "country_code": "us", "prefix": "+1" }],
    });
    let phone = auto(text_input("phone", "sms", phone));
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", vec![phone])])));
    let lines = lines_in(&mut scene, "phone");
    assert_eq!(lines.len(), 2, "{lines:?}");
    for (line, wanted) in lines.into_iter().zip([33.6, 42.]) {
        assert!((line - wanted).abs() < 0.51, "{line} instead of {wanted}");
    }
    let height = scene.at("phone").size.height.as_f32();
    assert!((height - 28.5).abs() < 0.26, "{height}");
    assert_eq!(scene.named("Country code")["value"], "us +1");
}

/// How far the caret is from the top left corner of the text in a field.
fn caret(scene: &mut Scene<'_>, field: &'static str) -> [f32; 2] {
    let corner = scene.at(field).origin + point(px(5.), px(5.));
    let carets = scene.cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        let is_caret = |quad: &gpui::Quad| quad.bounds.size.width.as_f32() == 2. * scale;
        let place = |quad: gpui::Quad| {
            let place = quad.bounds.origin;
            [
                place.x.as_f32() / scale - corner.x.as_f32(),
                place.y.as_f32() / scale - corner.y.as_f32(),
            ]
        };
        quads.filter(is_caret).map(place).collect::<Vec<_>>()
    });
    assert_eq!(carets.len(), 1, "{carets:?}");
    carets[0]
}

/// Opens a full text area in a scroll layout whose content is `more` pixels too long. Gives how
/// far each notch of `wheel` moves the page and the text in the field.
fn after_wheel(
    cx: &mut TestAppContext,
    direction: &str,
    more: i32,
    wheel: &[f32],
) -> Vec<[f32; 2]> {
    let is_vertical = direction == "vertical";
    let whole = if is_vertical { 293 } else { 432 };
    let taken = if is_vertical { 60 } else { 200 };
    let rest = json!(whole - taken + more);
    let (width, height) = if is_vertical {
        (json!(200), rest)
    } else {
        (rest, json!(60))
    };
    let content = vec![
        sized(
            json!(200),
            json!(60),
            text_input("notes", "text_multiline", json!({})),
        ),
        sized(width, height, empty("#00FF00")),
    ];
    let content = list(direction, content);
    let area = json!({ "type": "scroll_layout", "direction": direction, "view": content });
    let mut scene = Scene::settled(
        cx,
        layout(&json!({
            "version": 1,
            "presentation": {
                "type": "modal",
                "default_placement": { "size": { "width": 432, "height": 293 } },
            },
            "view": form(vec![list("vertical", vec![sized(json!(432), json!(293), area)])]),
        })),
    );
    scene.fill("notes", &["line"; 12].join("\n"));
    scene.press("ctrl-home");
    let places = |scene: &mut Scene<'_>| {
        let page = scene.at("notes").top().as_f32();
        [page, caret(scene, "notes")[1]]
    };
    let mut before = places(&mut scene);
    let steps = wheel.iter().map(|by| {
        let middle = scene.at("notes").center();
        scene.wheel(middle, point(px(0.), px(*by)));
        let after = places(&mut scene);
        let moved = [after[0] - before[0], after[1] - before[1]];
        before = after;
        moved
    });
    steps.collect()
}

/// Measured with the Web SDK, whose scroll views take the wheel before the browser does.
#[gpui::test]
fn the_wheel_over_a_text_area_moves_the_page_until_its_end(cx: &mut TestAppContext) {
    let steps = after_wheel(cx, "vertical", 3, &[-2., -1., -4., 2.]);
    assert_eq!(steps, [[-2., 0.], [-1., 0.], [0., -4.], [2., 0.]]);
}

#[gpui::test]
fn the_wheel_moves_the_text_when_the_page_cannot_go_down(cx: &mut TestAppContext) {
    assert_eq!(after_wheel(cx, "vertical", 0, &[-8.]), [[0., -8.]]);
    assert_eq!(after_wheel(cx, "horizontal", 100, &[-8.]), [[0., -8.]]);
}

/// How far below the top of the box `selector` the line under the first words in it is.
fn line_in(scene: &mut Scene<'_>, selector: &'static str) -> f32 {
    let area = scene.at(selector);
    let (lines, scale) = scene
        .cx
        .update(|window, _| (window.painted_underlines(), window.scale_factor()));
    let area = area.scale(scale);
    let mut lines = lines.iter();
    let line = lines.find(|line| area.contains(&line.bounds.center()));
    let line = line.expect("the words have a line").bounds.top();
    (line - area.top()).as_f32() / scale
}

/// The baseline of a browser is at a whole pixel: on this screen the letters reach 45 px up and
/// 12 px down, and 4 px over the row of 50.6 px. The line is 0.618 of the descent away from it,
/// and above it, as the font of the tests has a negative descent.
#[gpui::test]
fn words_in_a_field_stand_on_the_baseline_of_a_browser(cx: &mut TestAppContext) {
    let look = json!({ "color": hex("#000000"), "styles": ["underlined"] });
    let notes = json!({ "place_holder": "Words", "text_appearance": look });
    let notes = text_input("notes", "text_multiline", notes);
    let view = form(vec![list(
        "vertical",
        vec![sized(json!(300), json!(100), notes)],
    )]);
    let mut scene = Scene::with(cx, full(view), Host::default(), |options| {
        options.environment.text_scale = 1.375;
    });
    let baseline = line_in(&mut scene, "notes") - 5. + 0.618 * 6.05;
    // The line itself is at a whole pixel of the screen, which is half a pixel here.
    assert!((baseline - 20.5).abs() < 0.26, "{baseline}");
}

/// Letters are 9.6 px wide at this size in the font of the tests.
fn kerned(kerning: f32) -> Value {
    json!({ "text_appearance": {
        "color": hex("#000000"), "font_size": 16, "kerning": kerning,
    } })
}

#[gpui::test]
fn letters_in_a_field_are_apart_by_the_kerning(cx: &mut TestAppContext) {
    for (kind, kerning, wanted) in [
        ("text", 0., 48.),
        ("text", 3., 63.),
        ("text", -1., 43.),
        ("text_multiline", 3., 63.),
    ] {
        let name = text_input("name", kind, kerned(kerning));
        let views = vec![sized(json!(300), json!(60), name)];
        let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
        scene.wait(0.5);
        scene.fill("name", "Words");
        let [x, _] = caret(&mut scene, "name");
        assert!((x - wanted).abs() < 0.51, "{kind} {kerning}: {x}");
        // The end of the second letter.
        let second = scene.at("name").origin + point(px(5. + wanted * 0.4), px(12.));
        if kind == "text_multiline" {
            scene.click_at(second);
            let [x, _] = caret(&mut scene, "name");
            assert!((x - wanted * 0.4).abs() < 0.51, "{kind} {kerning}: {x}");
        }
    }
}

/// A row has room for 11 letters of 12.6 px.
#[gpui::test]
fn rows_of_a_field_break_by_the_width_with_the_kerning(cx: &mut TestAppContext) {
    for (text, wanted) in [
        ("Eleven okay", [138.6, 0.]),
        ("Eleven words", [63., 18.4]),
        ("Two to one word", [50.4, 18.4]),
        ("Abcdefghijklm", [25.2, 18.4]),
        ("One\nEleven words", [63., 36.8]),
    ] {
        let name = text_input("name", "text_multiline", kerned(3.));
        let views = vec![sized(json!(150), json!(100), name)];
        let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
        scene.wait(0.5);
        scene.fill("name", text);
        let place = caret(&mut scene, "name");
        let is_near = |ix: usize| (place[ix] - wanted[ix]).abs() < 1.;
        assert!(is_near(0) && is_near(1), "{text}: {place:?}");
    }
}

/// Beside the letters and their kerning are 10 px of padding and 19.2 px for the arrow.
#[gpui::test]
fn a_dropdown_without_a_width_has_room_for_its_kerning(cx: &mut TestAppContext) {
    for (kerning, wanted) in [(0., 48.), (3., 63.), (-1., 43.)] {
        let size = json!({
            "type": "dropdown_input", "identifier": "size", "place_holder": "Words",
            "options": { "type": "default", "options": [{ "reporting_value": "s", "label": "S" }] },
        });
        let views = vec![auto(merged(size, kerned(kerning)))];
        let mut scene = Scene::open(cx, full(form(vec![list("vertical", views)])));
        let text = width(&mut scene, "size") - 29.2;
        assert!((text - wanted).abs() < 0.51, "{kerning}: {text}");
    }
}

/// What the Web SDK draws 157.17 px wide in this font. Without pair kerning it is wider.
#[cfg(windows)]
const PAIRS: &str = "Ta Te VA To Ty AVATAR";

/// A scene whose text is shaped with DirectWrite, in Segoe UI at 16 px.
#[cfg(windows)]
fn in_real_fonts(view: Value, check: impl FnOnce(&mut Scene<'_>)) {
    let fonts = gpui_platform::current_platform(false).text_system();
    let dispatcher = gpui::TestDispatcher::new(0);
    let mut cx = TestAppContext::build_with_text_system(dispatcher, None, fonts);
    check(&mut Scene::open(
        &mut cx,
        full(form(vec![list("vertical", vec![view])])),
    ));
    cx.quit();
}

#[cfg(windows)]
#[test]
fn pairs_of_letters_in_a_field_are_as_close_as_in_a_browser() {
    for kind in ["text", "text_multiline"] {
        let field = sized(
            json!(400),
            json!("auto"),
            text_input("name", kind, kerned(0.)),
        );
        in_real_fonts(field, |scene| {
            scene.wait(0.5);
            scene.fill("name", PAIRS);
            let [end, _] = caret(scene, "name");
            assert!((end - 157.17).abs() < 0.6, "{kind}: {end}");
        });
    }
}

#[cfg(windows)]
#[test]
fn pairs_of_letters_in_a_dropdown_are_as_close_as_in_a_browser() {
    let dropdown = json!({
        "type": "dropdown_input", "identifier": "size", "place_holder": PAIRS,
        "text_appearance": { "color": hex("#000000") },
        "options": { "type": "default", "options": [{ "reporting_value": "s", "label": "S" }] },
    });
    in_real_fonts(auto(dropdown), |scene| {
        let text = width(scene, "size") - 29.2;
        assert!((text - 157.17).abs() < 1.1, "{text}");
    });
}

/// Measured with the Web SDK in Edge 159. These fonts come with every Windows, and none of the
/// first names is a family to DirectWrite.
#[cfg(windows)]
#[test]
fn a_name_with_a_weight_draws_that_weight_of_the_family() {
    let words = "Boats leave at noon";
    for (family, style, text, wanted) in [
        ("Segoe UI Light", json!({}), words, 165.),
        ("segoe ui semibold", json!({}), words, 178.4),
        (
            "Segoe UI Semibold",
            json!({ "styles": ["bold"] }),
            words,
            178.4,
        ),
        (
            "Segoe UI Black",
            json!({}),
            "Boats **leave** at noon",
            193.9,
        ),
        ("ARIAL BLACK", json!({}), words, 216.3),
        ("No Such, Courier New", json!({}), words, 228.1),
        // These are the same in both.
        ("Segoe UI", json!({}), words, 173.6),
        ("Segoe UI Semilight", json!({}), words, 157.2),
    ] {
        let look = json!({
            "font_size": 20, "color": hex("#000000"), "font_families": [family],
        });
        let label = json!({
            "type": "label", "text": text, "markdown": {}, "text_appearance": merged(look, style),
        });
        let button = auto(button("go", json!({ "label": label })));
        in_real_fonts(button, |scene| {
            let text = width(scene, "go") - 24.;
            assert!((text - wanted).abs() < 1.1, "{family}, {text}: {wanted}");
        });
    }
}

/// GPUI knows no family of the names with a weight, and draws the font of the system instead.
#[cfg(windows)]
#[test]
fn a_field_is_as_high_as_the_font_that_is_drawn_wants() {
    let field = auto(text_input("name", "text", json!({})));
    in_real_fonts(field, |scene| {
        let mut height = |font| {
            scene.page.update(scene.cx, |page, cx| {
                page.font = Some(font);
                cx.notify();
            });
            scene.wait(0.5);
            scene.at("name").size.height.as_f32()
        };
        let drawn_instead = height("No Such Font");
        for font in ["Bahnschrift Light", "Sitka Small Semibold"] {
            assert_eq!(height(font), drawn_instead, "{font}");
        }
        // 12.5 px above the baseline, 3.5 below it, 3 between two rows and 10 around them.
        assert_eq!(height("Bahnschrift"), 29.);
    });
}
