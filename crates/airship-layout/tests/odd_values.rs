//! Values of the wrong kind. What the Web SDK 2.25.2 draws for each of them was measured.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::environment::Environment;
use airship_layout::model::{
    AirshipLayout, ConstrainedSize, Dimension, HorizontalPosition, LayoutColor, Palette, Position,
    Presentation, Rgba, ScoreStyle, StorySource, StoryStyle, SwitchColors, ToggleStyle,
    VerticalPosition, ViewKind, resolve_url,
};
use serde_json::{Value, json};
use support::stage::label;

const RED: Rgba = Rgba::opaque(255, 0, 0);

fn layout(kind: &str, placement: Value, view: Value) -> AirshipLayout {
    AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": { "type": kind, "default_placement": placement },
        "view": view,
    }))
    .unwrap()
}

fn read(view: Value) -> ViewKind {
    let size = json!({ "size": { "width": "100%", "height": "100%" } });
    layout("modal", size, view).view.kind.clone()
}

fn icon_color(color: Value) -> Option<Rgba> {
    let icon = json!({ "type": "icon", "icon": "close", "color": color });
    match read(json!({ "type": "icon_view", "icon": icon })) {
        ViewKind::IconView(it) => match it.icon.color {
            LayoutColor::Themed(color) => Some(color.default),
            LayoutColor::Reference(_) => panic!(),
        },
        _ => None,
    }
}

fn hex(hex: Value, alpha: Value) -> Value {
    json!({ "default": { "type": "hex", "hex": hex, "alpha": alpha } })
}

#[test]
fn a_colour_is_read_however_it_is_written() {
    let half_red = RED.with_opacity(0.5);
    let shine = |alpha: u8| RED.with_opacity(f32::from(alpha) / 255.);
    for (text, color) in [
        ("#FF0000", half_red),
        ("ff0000", half_red),
        (" #FF0000 ", half_red),
        ("##FF0000", half_red),
        ("FF0000#", half_red),
        ("#F00", half_red),
        ("#FF00001", half_red),
        // These say their opacity themselves.
        ("#F008", shine(0x88)),
        ("#80FF0000", shine(0x80)),
        ("80FF0000", shine(0x80)),
        ("#00FF0000", shine(0)),
        // These are no colours.
        ("red", Rgba::BLACK),
        ("rgb(255,0,0)", Rgba::BLACK),
        ("", Rgba::BLACK),
        ("#F", Rgba::BLACK),
        ("#FF", Rgba::BLACK),
        ("#FF000", Rgba::BLACK),
        ("#GG0000", Rgba::BLACK),
        // Up to four characters are digits by themselves. All others between them do not count.
        ("F!00", half_red),
        ("\tF00", half_red),
        ("#F0 0", half_red),
        ("\t#F00", Rgba::BLACK),
        (" F00 ", Rgba::BLACK),
        ("F_00", Rgba::BLACK),
        ("#F00G", Rgba::BLACK),
        // In a longer text only two digits side by side are a part.
        ("\t#FF0000", half_red),
        ("#FF 00 00", half_red),
        ("#FF0000;", half_red),
        ("#éFF0000", half_red),
        ("+F0000", Rgba::BLACK),
        ("F F 0 0 0 0", Rgba::BLACK),
        ("#80;FF0000", shine(0x80)),
        // The second digit of a part may be none.
        ("#FFZ000", Rgba::BLACK),
        ("#FF0Z00", half_red),
        ("1_2_3_", Rgba::opaque(1, 2, 3).with_opacity(0.5)),
        ("0_0_0_", Rgba::BLACK.with_opacity(0.5)),
        ("_1_2_3", Rgba::BLACK),
        // It is `parseInt(part, 16)`, for which `0x` is a prefix without a number.
        ("0x1234", Rgba::BLACK),
        ("120x34", Rgba::BLACK),
        ("12340X", Rgba::BLACK),
        ("0xFF0000", Rgba::BLACK),
        ("FF00000x", Rgba::BLACK),
        ("0x1", Rgba::BLACK),
        // More than four parts have the opacity at the end.
        ("#FF000080FF", shine(0x80)),
        ("#FF00008012345678", shine(0x80)),
    ] {
        assert_eq!(
            icon_color(hex(json!(text), json!(0.5))),
            Some(color),
            "{text}"
        );
    }
    for hex_value in [json!(5), json!(null), json!([]), json!({}), json!(true)] {
        assert_eq!(icon_color(hex(hex_value.clone(), json!(1))), None);
    }
}

#[test]
fn an_opacity_is_read_as_in_css() {
    for (alpha, opacity) in [
        (json!(null), 1.),
        (json!(1), 1.),
        (json!(2), 1.),
        (json!(-1), 0.),
        (json!("0.5"), 0.5),
        (json!(" 0.5 "), 0.5),
        (json!("\t\n\r\u{c}0.5\u{c}"), 0.5),
        (json!("50%"), 0.5),
        (json!([0.5]), 0.5),
        (json!("+.5"), 0.5),
        (json!("5e-1"), 0.5),
        (json!(1e40), 1.),
        (json!("1e400"), 1.),
    ] {
        let color = icon_color(hex(json!("#FF0000"), alpha.clone()));
        assert_eq!(color, Some(RED.with_opacity(opacity)), "{alpha}");
    }
    for alpha in [
        json!(""),
        json!("odd"),
        json!([]),
        json!({}),
        json!(true),
        json!(false),
        json!("5."),
        json!("0."),
        json!("1.e0"),
        json!("50 %"),
        json!("0x1"),
        json!("inf"),
        json!("nan"),
        json!("infinity"),
        json!([null]),
        // Unlike JavaScript, CSS takes none of these for a space.
        json!("\u{b}0.5"),
        json!("0.5\u{a0}"),
        json!("\u{2003}0.5"),
        json!("\u{feff}0.5"),
    ] {
        let color = icon_color(hex(json!("#FF0000"), alpha.clone()));
        assert_eq!(color, Some(Rgba::BLACK), "{alpha}");
    }
}

#[test]
fn a_switch_has_the_colours_that_can_be_read() {
    let colors = |colors: Value| -> SwitchColors {
        let style = json!({ "type": "switch", "toggle_colors": colors });
        let toggle = json!({ "type": "toggle", "identifier": "it", "style": style });
        let ViewKind::Toggle(toggle) = read(toggle) else {
            panic!()
        };
        let ToggleStyle::Switch { toggle_colors } = toggle.style else {
            panic!()
        };
        toggle_colors
    };
    let nothing = LayoutColor::from(Rgba::TRANSPARENT);
    let red = hex(json!("#FF0000"), json!(1));
    for value in [json!(5), json!("odd"), json!(true), json!([]), json!({})] {
        let read = colors(value.clone());
        assert_eq!((&read.on, &read.off), (&nothing, &nothing), "{value}");
        let read = colors(json!({ "on": value, "off": red }));
        assert_eq!((read.on, read.off), (nothing.clone(), RED.into()));
    }
    let odd = hex(json!("odd"), json!(1));
    let read = colors(json!({ "on": odd, "off": odd }));
    assert_eq!(read.on, Rgba::BLACK.into());
    assert_eq!(read.off, Rgba::BLACK.into());
}

#[test]
fn a_story_indicator_does_not_draw_what_it_cannot_read() {
    let story = |source: Value, style: Value| {
        let story = json!({ "type": "story_indicator", "source": source, "style": style });
        let ViewKind::StoryIndicator(story) = read(story) else {
            panic!()
        };
        let StoryStyle::LinearProgress {
            progress_color,
            track_color,
            ..
        } = story.style;
        (story.source, progress_color, track_color)
    };
    let nothing = LayoutColor::from(Rgba::TRANSPARENT);
    for value in [json!(5), json!("odd"), json!(true), json!([]), json!({})] {
        let (source, progress, track) = story(value.clone(), value);
        assert_eq!(source, StorySource::CurrentPage);
        assert_eq!((&progress, &track), (&nothing, &nothing));
    }
    let style = json!({
        "type": "linear_progress",
        "progress_color": hex(json!("odd"), json!(1)),
        "track_color": hex(json!("#FF0000"), json!("odd")),
    });
    let (_, progress, track) = story(json!({ "type": "pager" }), style);
    assert_eq!((&progress, &track), (&nothing, &nothing));
}

fn place(horizontal: HorizontalPosition, vertical: VerticalPosition) -> Position {
    Position {
        horizontal,
        vertical,
    }
}

#[test]
fn a_scene_is_as_large_as_its_content_where_it_states_no_size() {
    let size_of = |kind: &str, size: Value| -> ConstrainedSize {
        let placement = json!({ "size": size, "position": {} });
        match layout(kind, placement, label("Hello", json!({}))).presentation {
            Presentation::Banner(it) => it.placements.default.size,
            Presentation::Modal(it) => it.placements.default.size,
            Presentation::Embedded(_) => panic!(),
        }
    };
    for kind in ["banner", "modal"] {
        for odd in [json!(5), json!("odd"), json!(true), json!([]), json!({})] {
            assert_eq!(size_of(kind, odd), ConstrainedSize::default());
        }
        for odd in [json!(null), json!("odd"), json!(true), json!([]), json!({})] {
            let size = size_of(kind, json!({ "width": odd, "height": 40, "min_width": 20 }));
            assert_eq!(size.width, Dimension::Auto);
            assert_eq!(size.height, Dimension::Points(40.));
            assert_eq!(size.min_width, Some(Dimension::Points(20.)));
        }
    }
}

#[test]
fn a_banner_is_at_the_top_and_the_start_where_it_does_not_say() {
    use HorizontalPosition::{End, Start};
    use VerticalPosition::{Bottom, Top};
    for (position, expected) in [
        (json!(5), place(Start, Top)),
        (json!("bottom"), place(Start, Top)),
        (json!([]), place(Start, Top)),
        (json!({}), place(Start, Top)),
        (json!({ "vertical": "bottom" }), place(Start, Bottom)),
        (json!({ "horizontal": "end" }), place(End, Top)),
        (
            json!({ "horizontal": "odd", "vertical": 5 }),
            place(Start, Top),
        ),
        (
            json!({ "horizontal": null, "vertical": null }),
            place(Start, Top),
        ),
    ] {
        let placement = json!({ "size": { "width": 200, "height": 40 }, "position": position });
        let layout = layout("banner", placement, label("Hello", json!({})));
        let Presentation::Banner(banner) = layout.presentation else {
            panic!()
        };
        assert_eq!(banner.placements.default.position, expected, "{position}");
    }
}

#[test]
fn a_modal_is_in_the_centre_unless_a_word_for_its_place_is_unknown() {
    use HorizontalPosition::{Center, End, Start};
    use VerticalPosition::{Center as Middle, Top};
    for (position, expected) in [
        (json!(5), place(Center, Middle)),
        (json!("top"), place(Center, Middle)),
        (json!(null), place(Center, Middle)),
        (json!({}), place(Center, Middle)),
        (json!({ "horizontal": "end" }), place(End, Middle)),
        (
            json!({ "horizontal": null, "vertical": "top" }),
            place(Center, Top),
        ),
        (
            json!({ "horizontal": "odd", "vertical": 5 }),
            place(Start, Top),
        ),
    ] {
        let placement = json!({ "size": { "width": 200, "height": 40 }, "position": position });
        let layout = layout("modal", placement, label("Hello", json!({})));
        let Presentation::Modal(modal) = layout.presentation else {
            panic!()
        };
        assert_eq!(modal.placements.default.position, expected, "{position}");
    }
}

#[test]
fn a_form_reports_by_itself_if_its_submit_says_anything() {
    for (submit, is_child) in [
        (json!("submit_event"), false),
        (json!("odd"), false),
        (json!(5), false),
        (json!(true), false),
        (json!([]), false),
        (json!({}), false),
        (json!(null), true),
        (json!(""), true),
        (json!(0), true),
        (json!(false), true),
    ] {
        let form = json!({
            "type": "form_controller", "identifier": "it", "submit": submit,
            "view": label("Hello", json!({})),
        });
        let ViewKind::FormController(form) = read(form) else {
            panic!("{submit}")
        };
        assert_eq!(form.is_child(), is_child, "{submit}");
    }
}

#[test]
fn the_words_of_a_label_can_be_a_list() {
    for (text, expected) in [(json!([]), ""), (json!(["Hello"]), "Hello")] {
        let mut label = label("", json!({}));
        label["text"] = text;
        let ViewKind::Label(label) = read(label) else {
            panic!()
        };
        assert_eq!(label.text, expected);
    }
}

#[test]
fn only_a_score_with_numbers_needs_a_look_for_them() {
    let reads = |start: i64, bindings: Value| {
        let style =
            json!({ "type": "number_range", "start": start, "end": 3, "bindings": bindings });
        let score = read(json!({ "type": "score", "identifier": "it", "style": style }));
        matches!(score, ViewKind::Score(_))
    };
    let look = json!({ "text_appearance": {} });
    let without = json!({ "selected": look, "unselected": {} });
    assert!(reads(0, json!({ "selected": {}, "unselected": look })));
    assert!(!reads(0, without.clone()));
    assert!(reads(4, without));
    assert!(!reads(4, json!({ "selected": look })));
}

#[test]
fn a_selector_that_names_a_condition_without_a_value_never_applies() {
    let environment = Environment::default();
    let red = json!({ "hex": "#FF0000", "alpha": 1 });
    let applies = |condition: &Value| {
        let with = |name: &str, value: Value| {
            let mut selector = condition.clone();
            selector[name] = value;
            json!([selector])
        };
        let place = json!({ "size": { "width": 200, "height": 40 } });
        let color =
            json!({ "default": { "hex": "#000000" }, "selectors": with("color", red.clone()) });
        let layout = AirshipLayout::from_value(json!({
            "version": 1,
            "presentation": {
                "type": "modal",
                "default_placement": { "size": { "width": "100%", "height": "100%" } },
                "placement_selectors": with("placement", place),
            },
            "view": {
                "type": "media", "media_type": "image", "media_fit": "center",
                "url": "https://pictures.example/a.png",
                "url_selectors": with("url", json!("https://pictures.example/b.png")),
                "background_color": color,
            },
        }))
        .unwrap();
        let Presentation::Modal(modal) = &layout.presentation else {
            panic!()
        };
        let ViewKind::Media(media) = &layout.view.kind else {
            panic!()
        };
        let Some(LayoutColor::Themed(color)) = &layout.view.common.background_color else {
            panic!()
        };
        let url = resolve_url(&media.url, &media.url_selectors, &environment);
        let places = [
            color.resolve(&environment) == RED,
            url == "https://pictures.example/b.png",
            modal.placements.resolve(&environment).size.width == Dimension::Points(200.),
        ];
        assert!(
            places.iter().all(|it| *it == places[0]),
            "{condition}: {places:?}"
        );
        places[0]
    };
    for name in ["dark_mode", "platform", "window_size", "orientation"] {
        for value in [json!(null), json!("odd"), json!(5), json!([]), json!({})] {
            assert!(!applies(&json!({ name: value })), "{name}: {value}");
        }
    }
    for none in [json!(null), json!(5), json!(true), json!({}), json!([])] {
        assert!(
            applies(&json!({ "environment_conditions": none })),
            "{none}"
        );
    }
    for unknown in [json!("odd"), json!({ "it": null }), json!({ "it": 1 })] {
        assert!(
            !applies(&json!({ "environment_conditions": unknown })),
            "{unknown}"
        );
    }
    assert!(applies(&json!({})));
    assert!(applies(&json!({ "odd": null })));
}

/// Every part of a scene that has a colour, painted with `color`: in a light and in a dark window.
fn painted(color: Value) -> [Vec<(&'static str, Option<Rgba>)>; 2] {
    let shape = json!({
        "type": "rectangle", "color": color, "border": { "stroke_width": 1, "stroke_color": color },
    });
    let bindings = json!({ "selected": { "shapes": [shape] }, "unselected": {} });
    let style = json!({ "type": "checkbox", "bindings": bindings });
    let mut words = label("Hello", json!({}));
    words["text_appearance"] = json!({ "color": color, "place_holder_color": color });
    words["border"] = json!({ "stroke_width": 1, "stroke_color": color });
    words["background_color"] = color.clone();
    words["markdown"] = json!({
        "appearance": { "anchor": { "color": color }, "highlight": { "color": color } },
    });
    let icon = json!({ "type": "icon", "icon": "close", "color": color });
    let story = json!({ "type": "linear_progress", "progress_color": color, "track_color": color });
    let items = [
        words,
        json!({ "type": "toggle", "identifier": "it", "style": style }),
        json!({ "type": "icon_view", "icon": icon }),
        json!({ "type": "story_indicator", "source": { "type": "pager" }, "style": story }),
    ];
    let items: Vec<Value> = items
        .into_iter()
        .map(|view| json!({ "size": { "width": 40, "height": 40 }, "view": view }))
        .collect();
    let scene = json!({ "type": "linear_layout", "direction": "vertical", "items": items });
    let ViewKind::LinearLayout(scene) = read(scene) else {
        panic!()
    };
    [false, true].map(|dark_mode| {
        let environment = Environment {
            dark_mode,
            ..Environment::default()
        };
        let mut parts = Vec::new();
        let mut paint = |part, color: Option<&LayoutColor>| {
            let color = color.map(|it| Palette::default().resolve(it, &environment));
            parts.push((part, color));
        };
        for item in &scene.items {
            let common = &item.view.common;
            match &item.view.kind {
                ViewKind::Label(label) => {
                    let look = &label.text_appearance;
                    let markdown = &label.markdown.appearance;
                    let border = common.border.as_ref().unwrap();
                    paint("text", look.color.as_ref());
                    paint("placeholder", look.place_holder_color.as_ref());
                    paint("border", border.stroke_color.as_ref());
                    paint("background", common.background_color.as_ref());
                    paint("anchor", markdown.anchor.as_ref().unwrap().color.as_ref());
                    paint(
                        "highlight",
                        markdown.highlight.as_ref().unwrap().color.as_ref(),
                    );
                }
                ViewKind::Toggle(toggle) => {
                    let ToggleStyle::Checkbox { bindings } = &toggle.style else {
                        panic!()
                    };
                    let shape = &bindings.selected.shapes[0];
                    paint("shape", shape.color.as_ref());
                    let border = shape.border.as_ref().unwrap();
                    paint("outline", border.stroke_color.as_ref());
                }
                ViewKind::IconView(it) => paint("icon", Some(&it.icon.color)),
                ViewKind::StoryIndicator(story) => {
                    let StoryStyle::LinearProgress { progress_color, .. } = &story.style;
                    paint("bar", Some(progress_color));
                }
                _ => panic!(),
            }
        }
        parts
    })
}

/// What a part looks like whose colour the browser does not know.
const UNKNOWN: [(&str, Rgba); 10] = [
    ("text", Rgba::BLACK),
    ("placeholder", Rgba::opaque(117, 117, 117)),
    ("border", Rgba::BLACK),
    ("background", Rgba::TRANSPARENT),
    ("anchor", Rgba::opaque(0, 0, 238)),
    ("highlight", Rgba::opaque(255, 255, 0)),
    ("shape", Rgba::BLACK),
    ("outline", Rgba::TRANSPARENT),
    ("icon", Rgba::BLACK),
    ("bar", Rgba::TRANSPARENT),
];

#[track_caller]
fn assert_unknown(parts: &[(&str, Option<Rgba>)]) {
    let seen: Vec<_> = parts
        .iter()
        // A part without any colour is not painted.
        .map(|(part, color)| (*part, color.unwrap_or(Rgba::TRANSPARENT)))
        .collect();
    assert_eq!(seen, UNKNOWN);
}

#[track_caller]
fn assert_all(parts: &[(&str, Option<Rgba>)], color: Rgba) {
    assert!(parts.iter().all(|it| it.1 == Some(color)), "{parts:?}");
}

#[test]
fn a_colour_with_one_part_that_cannot_be_read_has_the_others() {
    let red = json!({ "hex": "#FF0000", "alpha": 1 });
    let green = json!({ "hex": "#00FF00", "alpha": 1 });
    let of = |default: &Value, selectors: Value| {
        painted(json!({ "default": default, "selectors": selectors }))
    };
    for odd in [
        json!({ "hex": "odd" }),
        json!({ "hex": "#FF0000", "alpha": "odd" }),
    ] {
        let [light, dark] = of(&odd, json!([{ "dark_mode": true, "color": green }]));
        assert_unknown(&light);
        assert_all(&dark, Rgba::opaque(0, 255, 0));

        // The selector applies all the same, and the ones after it do not.
        let selectors = json!([
            { "dark_mode": true, "color": odd },
            { "dark_mode": true, "color": green },
        ]);
        let [light, dark] = of(&red, selectors);
        assert_all(&light, RED);
        assert_unknown(&dark);

        let [light, dark] = of(&odd, json!([]));
        assert_unknown(&light);
        assert_unknown(&dark);
    }
}

#[test]
fn a_selector_without_a_colour_keeps_the_default() {
    let red = json!({ "hex": "#FF0000", "alpha": 1 });
    let green = json!({ "hex": "#00FF00", "alpha": 1 });
    for first in [
        json!({ "dark_mode": true }),
        json!({ "dark_mode": true, "color": null }),
        json!(5),
    ] {
        let selectors = json!([first, { "dark_mode": true, "color": green }]);
        let color = json!({ "default": red, "selectors": selectors });
        let [light, dark] = painted(color);
        assert_all(&light, RED);
        assert_all(&dark, RED);
    }
}

#[test]
fn a_colour_with_a_type_is_a_name() {
    let blue = json!({ "hex": "#0000FF", "alpha": 1 });
    let named = |color: Value| {
        let mut view = label("Hello", json!({}));
        view["background_color"] = color;
        layout("modal", json!({ "size": {} }), view)
            .view
            .common
            .background_color
            .clone()
    };
    let name = |it: &str| Some(LayoutColor::Reference(it.into()));
    assert_eq!(
        named(json!({ "type": "reference", "name": "it", "default": blue })),
        name("it")
    );
    assert_eq!(named(json!({ "type": "odd", "name": "it" })), name("it"));
    // No colour has that name, so that it is black.
    assert_eq!(named(json!({ "type": "reference" })), name(""));
    assert_eq!(named(json!({ "type": "reference", "name": 5 })), name(""));
}

#[test]
fn a_gradient_with_a_colour_that_cannot_be_read_is_not_drawn() {
    let stops = |last: Value| {
        let stops = json!([
            { "color": { "default": { "hex": "#FF0000" } }, "position": 0 },
            { "color": last, "position": 1 },
        ]);
        let fill = json!({ "type": "gradient", "gradient": { "type": "linear", "stops": stops } });
        let ViewKind::Container(view) =
            read(json!({ "type": "container", "items": [], "backgrounds": [fill] }))
        else {
            panic!()
        };
        view.backgrounds.len()
    };
    let odd = json!({ "hex": "odd" });
    let green = json!({ "platform": "web", "color": { "hex": "#00FF00" } });
    assert_eq!(stops(json!({ "default": { "hex": "#0000FF" } })), 1);
    assert_eq!(stops(json!({ "default": odd, "selectors": [green] })), 1);
    assert_eq!(stops(json!({ "default": odd })), 0);
    assert_eq!(stops(json!({ "default": { "hex": "1_2_3_" } })), 1);
    assert_eq!(stops(json!({ "default": { "hex": "0x1234" } })), 0);
}

#[test]
fn a_shadow_with_an_unknown_colour_is_still_the_one_that_applies() {
    let shadow = |hex: &str| {
        let color = json!({ "default": { "hex": hex } });
        json!({ "platform": "web", "shadow": { "box_shadow": { "color": color } } })
    };
    let mut view = label("Hello", json!({}));
    view["shadow"] = json!({ "selectors": [shadow("odd"), shadow("#FF0000")] });
    let layout = layout("modal", json!({ "size": {} }), view);
    let shadow = layout.view.common.shadow.clone().unwrap();
    let applied = shadow.resolve(&Environment::default()).unwrap();
    assert_eq!(applied.color, Rgba::TRANSPARENT.into());
}

fn score(start: Option<Value>, end: Option<Value>) -> ViewKind {
    let look = json!({ "text_appearance": {} });
    let mut style = json!({
        "type": "number_range", "bindings": { "selected": look, "unselected": look },
    });
    for (key, value) in [("start", start), ("end", end)] {
        if let Some(value) = value {
            style[key] = value;
        }
    }
    read(json!({ "type": "score", "identifier": "it", "style": style }))
}

fn numbers(start: Option<Value>, end: Option<Value>) -> Vec<f64> {
    let ViewKind::Score(score) = score(start, end) else {
        panic!()
    };
    score.style.numbers().into_iter().flatten().collect()
}

#[test]
fn the_ends_of_a_score_are_read_however_they_are_written() {
    for (start, end, expected) in [
        (json!(0), json!(3), vec![0, 1, 2, 3]),
        (json!(1.0), json!(3.0), vec![1, 2, 3]),
        (json!("0"), json!(3), vec![0, 1, 2, 3]),
        (json!(8), json!("10"), vec![8, 9, 10]),
        (json!("1"), json!("3"), vec![1, 2, 3]),
        (json!(" 1"), json!(" 3 "), vec![1, 2, 3]),
        (json!("\u{feff}1"), json!(3), vec![1, 2, 3]),
        (json!(1), json!("\u{a0}3\u{2028}\u{feff}"), vec![1, 2, 3]),
        (json!("\u{85}1"), json!(3), vec![]),
        (json!("\u{200b}1"), json!(3), vec![]),
        (json!("+1"), json!(3), vec![1, 2, 3]),
        (json!("0x1"), json!(3), vec![1, 2, 3]),
        (json!(0), json!(2.5), vec![0, 1, 2]),
        (json!(-1), json!(null), vec![-1, 0]),
        (json!(null), json!(2), vec![0, 1, 2]),
        (json!(""), json!(1), vec![0, 1]),
        (json!(true), json!(3), vec![1, 2, 3]),
        (json!(0), json!(true), vec![0, 1]),
        (json!([1]), json!([3]), vec![1, 2, 3]),
        // Two texts are compared as texts, once.
        (json!("1"), json!("10"), (1..=10).collect()),
        (json!("10"), json!("3"), vec![10]),
        (json!("2"), json!("10"), vec![]),
        (json!(10), json!("3"), vec![]),
        (json!("odd"), json!(3), vec![]),
        (json!(0), json!("odd"), vec![]),
        (json!([1, 2]), json!(3), vec![]),
        (json!({}), json!(3), vec![]),
        (json!(0), json!(300), (0..=300).collect()),
    ] {
        let found = numbers(Some(start.clone()), Some(end.clone()));
        let expected: Vec<_> = expected.into_iter().map(f64::from).collect();
        assert_eq!(found, expected, "{start} {end}");
    }
    assert!(numbers(None, Some(json!(3))).is_empty());
    assert!(numbers(Some(json!(0)), None).is_empty());
}

#[test]
fn a_score_counts_in_ones_from_wherever_it_starts() {
    for (start, end, expected) in [
        (json!(0.5), json!(3), "0.5 1.5 2.5"),
        (json!(0.5), json!(3.5), "0.5 1.5 2.5 3.5"),
        (json!("0.5"), json!("3"), "0.5 1.5 2.5"),
        (json!(-1.5), json!(1), "-1.5 -0.5 0.5"),
        (json!(-0.5), json!(0.4), "-0.5"),
        (json!(-0.0), json!(1), "0 1"),
        (json!(1e-7), json!(2), "1e-7 1.0000001"),
        (
            json!(-0.9999999),
            json!(1),
            "-0.9999999 9.999999994736442e-8",
        ),
        (
            json!(0.001),
            json!(5),
            "0.001 1.001 2.001 3.001 4.0009999999999994",
        ),
        (
            json!(-0.001),
            json!(4.999),
            "-0.001 0.999 1.999 2.999 3.999",
        ),
        (json!(2.5), json!(0.5), ""),
        (json!(0.5), json!(0.2), ""),
    ] {
        let found = numbers(Some(start.clone()), Some(end.clone()));
        let found: Vec<_> = found.into_iter().map(ScoreStyle::text_of).collect();
        assert_eq!(found.join(" "), expected, "{start} {end}");
    }
}

#[test]
fn a_score_with_more_numbers_than_the_web_can_count_stops_the_scene() {
    let last = 9_007_199_254_740_992_i64;
    for (start, end) in [
        (json!(0), json!(last)),
        (json!(0), json!(1e21)),
        (json!(1e21), json!(1e21)),
        (json!(last - 2), json!(last)),
        (json!("0"), json!("Infinity")),
    ] {
        let score = score(Some(start.clone()), Some(end.clone()));
        assert!(matches!(score, ViewKind::Unsupported(_)), "{start} {end}");
    }
    for (start, end) in [(json!(1e21), json!(0)), (json!(0), json!(-1e21))] {
        let score = score(Some(start), Some(end));
        assert!(matches!(score, ViewKind::Score(_)));
    }
}

#[test]
fn a_page_shows_whatever_its_identifier_is() {
    let page = |identifier: Option<Value>| {
        let mut page = json!({ "view": label("Page", json!({})) });
        if let Some(it) = identifier {
            page["identifier"] = it;
        }
        page
    };
    let first = |identifier: Option<Value>| {
        let items = [page(identifier), page(Some(json!("two")))];
        let ViewKind::Pager(pager) = read(json!({ "type": "pager", "items": items })) else {
            panic!()
        };
        assert_eq!(pager.items.len(), 2);
        pager.items[0].identifier.clone()
    };
    for (identifier, expected) in [
        (json!("one"), "one"),
        (json!(""), ""),
        (json!(null), "null"),
        (json!(5), "5"),
        (json!(1.5), "1.5"),
        (json!(false), "false"),
        (json!({}), "{}"),
        (json!(["a"]), "[\"a\"]"),
    ] {
        assert_eq!(first(Some(identifier.clone())), expected, "{identifier}");
    }
    assert_eq!(first(None), "undefined");
}

/// Every length that a view can state, as this one.
fn of_length(length: f64) -> AirshipLayout {
    let red = json!({ "default": { "hex": "#FF0000", "alpha": 1 } });
    let size = json!({ "width": length.abs(), "height": length.abs() });
    let margin = json!({ "top": length, "bottom": length, "start": length, "end": length });
    let corners = json!({
        "top_left": length, "top_right": length, "bottom_left": length, "bottom_right": length,
    });
    let shadow = json!({
        "color": red, "radius": length, "blur_radius": length, "offset_x": length,
        "offset_y": length,
    });
    let icon = json!({
        "type": "floating", "space": length,
        "icon": { "type": "icon", "icon": "close", "color": red },
    });
    let mut words = label("Words", json!({}));
    words["border"] = json!({ "radius": length, "stroke_width": length, "corner_radius": corners });
    words["shadow"] = json!({ "selectors": [{ "shadow": { "box_shadow": shadow } }] });
    words["icon_start"] = icon;
    words["markdown"] = json!({ "appearance": { "highlight": { "corner_radius": length } } });
    let marks = json!({ "shapes": [], "text_appearance": {} });
    let marks = json!({ "selected": marks, "unselected": marks });
    let score = json!({
        "type": "score", "identifier": "it",
        "style": {
            "type": "number_range", "start": 0, "end": 3, "spacing": length, "bindings": marks,
            "wrapping": { "line_spacing": length },
        },
    });
    let progress = json!({
        "type": "linear_progress", "spacing": length, "progress_color": red, "track_color": red,
    });
    let grid = |columns: Value, spacing: Value| {
        json!({
            "type": "grid_layout", "items": [],
            "config": { "columns": columns, "column_spacing": spacing, "row_spacing": spacing },
        })
    };
    let views = [
        words,
        score,
        json!({ "type": "pager_indicator", "spacing": length, "bindings": marks }),
        json!({ "type": "story_indicator", "source": { "type": "pager" }, "style": progress }),
        grid(
            json!({ "type": "fit", "min_width": { "type": "fixed", "size": length } }),
            json!({ "type": "fixed", "space": length }),
        ),
        grid(
            json!({ "type": "fit", "min_width": { "type": "text_scaled", "size": length } }),
            json!({ "type": "spread", "min_space": length, "max_space": length }),
        ),
    ];
    let items = views.map(|view| json!({ "size": size, "margin": margin, "view": view }));
    let view = json!({
        "type": "linear_layout", "direction": "vertical", "spacing": length, "items": items,
    });
    layout("modal", json!({ "size": size }), view)
}

#[test]
fn a_length_without_measure_is_the_longest_one_of_edge() {
    for (length, longest) in [
        (33_554_429., 33_554_428.),
        (1e39, 33_554_428.),
        (1e300, 33_554_428.),
        (-1e39, -33_554_428.),
    ] {
        let read = of_length(length);
        assert_eq!(read.unsupported_views(), Vec::<&_>::new(), "{length}");
        assert_eq!(read.view, of_length(longest).view, "{length}");
    }
    assert_ne!(of_length(33_554_427.).view, of_length(33_554_428.).view);
}

#[test]
fn a_length_has_the_spaces_around_it_that_the_web_forgives() {
    let width = |text: &str| {
        let size = json!({ "width": text, "height": 10 });
        let placement = json!({ "size": size });
        match layout("modal", placement, label("Words", json!({}))).presentation {
            Presentation::Modal(it) => it.placements.default.size.width,
            _ => panic!(),
        }
    };
    for after in [
        " ", "\t", "\n", "\u{a0}", "\u{2003}", "\u{2028}", "\u{feff}",
    ] {
        assert_eq!(
            width(&format!(" 50%{after}")),
            Dimension::Percent(50.0),
            "{after:?}"
        );
        assert_eq!(
            width(&format!(" 40px{after}")),
            Dimension::Points(40.0),
            "{after:?}"
        );
    }
    assert_eq!(width("40px\u{85}"), Dimension::Auto);
    for before in ["\u{a0}", "\u{2003}", "\u{feff}"] {
        assert_eq!(
            width(&format!("{before}40px")),
            Dimension::Auto,
            "{before:?}"
        );
    }
}

#[test]
fn a_page_leads_to_the_one_with_the_same_identifier_of_the_same_type() {
    let pager = |page_id: Option<Value>, identifier: Option<Value>| {
        let mut selector = json!({});
        if let Some(it) = page_id {
            selector["page_id"] = it;
        }
        let first = json!({
            "identifier": "first", "view": label("Page", json!({})),
            "branching": { "next_page": { "selectors": [selector] } },
        });
        let mut second = json!({ "view": label("Page", json!({})) });
        if let Some(it) = identifier {
            second["identifier"] = it;
        }
        match read(json!({ "type": "pager", "items": [first, second] })) {
            ViewKind::Pager(pager) => pager,
            other => panic!("{other:?}"),
        }
    };
    let leads = |page_id: Option<Value>, identifier: Option<Value>| {
        let pager = pager(page_id, identifier);
        pager.items[0].next_page[0].leads_to(&pager.items[1])
    };
    for same in [
        json!("two"),
        json!("undefined"),
        json!(5),
        json!(-1.5),
        json!(true),
        json!(9_007_199_254_740_992_u64),
    ] {
        assert!(leads(Some(same.clone()), Some(same.clone())), "{same}");
    }
    assert!(leads(Some(json!(3)), Some(json!(3.0))));
    for (page_id, identifier) in [
        (json!(5), json!("5")),
        (json!("5"), json!(5)),
        (json!("true"), json!(true)),
        (json!("null"), json!(null)),
        (json!("[1]"), json!([1])),
    ] {
        let found = leads(Some(page_id.clone()), Some(identifier.clone()));
        assert!(!found, "{page_id} {identifier}");
    }
    // JavaScript takes none of these for a value, or never two of them for the same.
    for never in [
        json!(""),
        json!(0),
        json!(false),
        json!(null),
        json!([1]),
        json!({}),
    ] {
        assert!(!leads(Some(never.clone()), Some(never.clone())), "{never}");
    }
    assert!(!leads(None, None));
    assert_eq!(
        pager(Some(json!(5)), None).items[0].next_page[0].page_id,
        "5"
    );
}
