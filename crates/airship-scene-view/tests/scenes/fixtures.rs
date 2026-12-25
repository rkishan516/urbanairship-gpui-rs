//! Every sample layout draws at every size, in both themes and directions.

use std::path::{Path, PathBuf};

use airship_layout::environment::LayoutDirection;
use airship_layout::legacy::DisplayContent;
use airship_layout::model::AirshipLayout;
use gpui::{TestAppContext, px, size};
use serde_json::Value;

use crate::support::{Host, Scene, full, layout};

fn samples(folder: &str) -> Vec<(String, Value)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../airship-layout/tests/fixtures")
        .join(folder);
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    let read = |path: PathBuf| {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        (name, serde_json::from_str(&text).unwrap())
    };
    paths.into_iter().map(read).collect()
}

/// A layout, or an in-app message of the time before layouts.
fn message(value: &Value) -> AirshipLayout {
    let candidates = [&value["display"]["layout"], &value["layout"], value];
    for candidate in candidates {
        if candidate["presentation"].is_object() {
            return layout(candidate);
        }
    }
    let value = value.pointer("/in_app_message/message").unwrap_or(value);
    if value["display"]["layout"].is_object() {
        return layout(&value["display"]["layout"]);
    }
    let kind = value["display_type"].as_str().unwrap();
    let content = DisplayContent::parse(kind, value["display"].clone()).unwrap();
    content.into_layout().unwrap()
}

fn all() -> Vec<(String, AirshipLayout)> {
    let mut all = Vec::new();
    for (name, value) in samples("messages").into_iter().chain(samples("scenes")) {
        all.push((name, message(&value)));
    }
    for (_, views) in samples("views") {
        for view in views.as_array().unwrap() {
            let name = view["type"].as_str().unwrap().to_owned();
            all.push((name, full(view.clone())));
        }
    }
    all
}

fn draw_all(cx: &mut TestAppContext, width: f32, height: f32) {
    let samples = all();
    assert!(samples.len() > 60);
    for (name, layout) in samples {
        for (dark_mode, direction) in [
            (false, LayoutDirection::LeftToRight),
            (true, LayoutDirection::RightToLeft),
        ] {
            eprintln!("{name} at {width}x{height}, dark {dark_mode}, {direction:?}");
            let host = Host {
                provides_web_view: true,
                custom_view: Some("ad_custom_view"),
                ..Host::default()
            };
            let mut scene = Scene::with(cx, layout.clone(), host, move |options| {
                options.environment.dark_mode = dark_mode;
                options.environment.direction = direction;
            });
            scene.cx.simulate_resize(size(px(width), px(height)));
            scene.resize_slot(width, height);
            scene.wait(0.6);
            assert!(scene.has("panel"));
            scene.view.update_in(scene.cx, |view, window, cx| {
                view.dismiss(airship_layout::report::Resolution::TimedOut, window, cx);
            });
            scene.wait(1.5);
            assert!(scene.is_dismissed(), "{name} stays open");
            scene.cx.update(|window, _| window.remove_window());
        }
    }
}

#[gpui::test]
fn every_sample_draws_on_a_phone(cx: &mut TestAppContext) {
    draw_all(cx, 390., 844.);
}

#[gpui::test]
fn every_sample_draws_on_a_desktop(cx: &mut TestAppContext) {
    draw_all(cx, 1440., 900.);
}

#[gpui::test]
fn every_sample_draws_in_a_tiny_window(cx: &mut TestAppContext) {
    draw_all(cx, 120., 90.);
}

#[test]
fn an_app_without_views_of_its_own_is_refused_only_the_samples_that_need_one() {
    let refusal = |(name, layout): (String, AirshipLayout)| {
        let reason = airship_scene_view::can_display(&layout, &Host::default()).err()?;
        Some((name, reason.to_string()))
    };
    let refused: Vec<(String, String)> = all().into_iter().filter_map(refusal).collect();
    let page = "there is no web view to show https://airship.com";
    let custom_view = "the custom view ad_custom_view is not provided";
    let expected = [
        ("html-fullscreen-airship", page),
        ("html-sized-airship", page),
        ("html-sized-too-tall-airship", page),
        ("html-sized-too-wide-airship", page),
        ("custom_view", custom_view),
    ]
    .map(|(name, reason)| (name.to_owned(), reason.to_owned()));
    assert_eq!(refused, expected);
}
