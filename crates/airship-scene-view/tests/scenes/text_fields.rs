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
        dropdown(json!({ "place_holder": "Size" })),
        text_input("mobile", "sms", locales),
    ];
    let views = views.map(|view| sized(json!(300), json!(60), view));
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", views.into())])));
    for (field, name) in [
        ("name", "Name"),
        ("age", "Age"),
        ("phone", "Phone"),
        ("size", "Size"),
        ("mobile", "Country code"),
    ] {
        for from_edge in [3., 57.] {
            let position = scene.at(field).origin + point(px(12.), px(from_edge));
            scene.click_at(position);
            assert_eq!(scene.focused(), name, "{from_edge} px below the top");
            scene.press("escape");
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
