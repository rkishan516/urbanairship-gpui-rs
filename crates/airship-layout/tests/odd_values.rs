//! Values of the wrong kind. What the Web SDK 2.25.2 draws for each of them was measured.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::environment::Environment;
use airship_layout::model::{
    AirshipLayout, ConstrainedSize, Dimension, HorizontalPosition, LayoutColor, Position,
    Presentation, Rgba, StorySource, StoryStyle, SwitchColors, ToggleStyle, VerticalPosition,
    ViewKind, resolve_url,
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
