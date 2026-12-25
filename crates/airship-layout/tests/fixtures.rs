//! Real layouts decode completely.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::model::{AirshipLayout, View, ViewKind};
use serde_json::Value;
use support::{fixture_paths, read};

/// Every layout document in the fixtures, with its file name.
fn layouts() -> Vec<(String, Value)> {
    let mut found = Vec::new();
    for directory in ["messages", "scenes"] {
        for path in fixture_paths(directory) {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let document = read(&path);
            let layout = [
                &document["display"]["layout"],
                &document["layout"],
                &document,
            ]
            .into_iter()
            .find(|it| it["presentation"].is_object());
            if let Some(layout) = layout {
                found.push((name, layout.clone()));
            }
        }
    }
    found
}

/// Counts the views in the raw document, by the fields that hold them.
fn raw_views(value: &Value) -> usize {
    match value {
        Value::Object(object) => object
            .iter()
            .map(|(key, value)| {
                let is_view = match key.as_str() {
                    "view" | "placeholder" => value["type"].is_string(),
                    "label" => value.is_object(),
                    _ => false,
                };
                usize::from(is_view) + raw_views(value)
            })
            .sum(),
        Value::Array(items) => items.iter().map(raw_views).sum(),
        _ => 0,
    }
}

#[test]
fn every_view_of_every_layout_decodes() {
    let layouts = layouts();
    assert!(layouts.len() == 16, "found {} layouts", layouts.len());
    for (name, document) in layouts {
        let layout = AirshipLayout::from_value(document.clone())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        // Two of the layouts leave out the type of the labels of buttons, which are then empty.
        let mut unsupported = layout.unsupported_views();
        unsupported.retain(|it| !it.view_type.is_empty());
        assert_eq!(unsupported, Vec::<&_>::new(), "{name}");
        let mut decoded = 0;
        layout.view.walk(&mut |_| decoded += 1);
        assert_eq!(decoded, raw_views(&document), "{name}");
    }
}

#[test]
fn every_single_view_sample_decodes() {
    let samples = support::fixture("views/view_types.json");
    for sample in samples.as_array().unwrap() {
        let view: View = serde_json::from_value(sample.clone()).unwrap();
        let mut decoded = 0;
        view.walk(&mut |view| {
            assert!(
                !matches!(view.kind, ViewKind::Unsupported(_)),
                "{:?}",
                view.kind
            );
            decoded += 1;
        });
        assert_eq!(decoded, 1 + raw_views(sample), "{}", sample["type"]);
    }
}
