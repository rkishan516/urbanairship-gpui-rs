//! A scene file: one in-app message, or one layout.

use airship_gpui::layout::{
    environment::Environment,
    legacy::DisplayContent,
    model::{self, AirshipLayout, ButtonContent, StackItem, View, ViewKind},
};
use serde_json::{Value, json};

use crate::tree::TextStyle;

#[derive(Debug)]
pub struct SceneFile {
    pub layout: AirshipLayout,
    pub shape: Shape,
}

/// What a scene file says for the trees.
#[derive(Default)]
pub struct Told {
    pub styles: Vec<TextStyle>,
    /// What the dropdowns show while nothing is chosen.
    pub placeholders: Vec<String>,
    /// The buttons, in the order of the file.
    pub buttons: Vec<ToldButton>,
}

/// How the file holds its scene. The first two are the shapes of the shared format. The other
/// two are files that the layout tests keep, and that are drawn all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// `{"display_type": .., "display": ..}`
    Message,
    /// `{"presentation": .., "view": ..}`
    Layout,
    /// `{"in_app_message": {"message": <message>}}`
    WrappedMessage,
    /// `{"layout": <layout>}`
    WrappedLayout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToldButton {
    /// What the window calls it. Empty if the file says nothing.
    pub name: String,
    /// Whether it paints nothing but the shapes of its picture.
    pub is_picture_only: bool,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Layout => "layout",
            Self::WrappedMessage => "in_app_message.message",
            Self::WrappedLayout => "layout member",
        }
    }
}

/// The words that name a control around `view`, as the scene view collects them.
fn collect_words<'a>(view: &'a View, words: &mut Vec<&'a str>) {
    let common = &view.common;
    let localized = common.localized_content_description.as_ref();
    let described = common.content_description.as_ref();
    if common.accessibility_hidden {
        return;
    }
    if let Some(described) = described.or(localized.map(|it| &it.fallback)) {
        words.push(described);
        return;
    }
    if let ViewKind::Label(label) = &view.kind {
        words.push(&label.text);
    }
    for child in view.children() {
        collect_words(child, words);
    }
}

impl SceneFile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: Value = serde_json::from_str(text)
            .map_err(|error| format!("the scene file is not JSON: {error}"))?;
        let is_message = |value: &Value| value.get("display_type").is_some();
        let is_layout =
            |value: &Value| value.get("presentation").is_some() && value.get("view").is_some();
        let wrapped_message = file.pointer("/in_app_message/message");
        let wrapped_layout = file.get("layout");

        let (shape, message) = if is_message(&file) {
            (Shape::Message, &file)
        } else if is_layout(&file) {
            (Shape::Layout, &file)
        } else if let Some(message) = wrapped_message.filter(|it| is_message(it)) {
            (Shape::WrappedMessage, message)
        } else if let Some(layout) = wrapped_layout.filter(|it| is_layout(it)) {
            (Shape::WrappedLayout, layout)
        } else {
            return Err(
                "the scene file has neither display_type and display, nor presentation and view"
                    .into(),
            );
        };
        let (kind, display) = match shape {
            Shape::Message | Shape::WrappedMessage => (
                message["display_type"].as_str().unwrap_or_default(),
                message["display"].clone(),
            ),
            Shape::Layout | Shape::WrappedLayout => ("layout", json!({ "layout": message })),
        };
        let layout = DisplayContent::parse(kind, display)
            .map_err(|error| format!("the \"{kind}\" message does not decode: {error}"))?
            .into_layout()
            .ok_or_else(|| format!("a \"{kind}\" message has nothing that a scene view draws"))?;
        Ok(Self { layout, shape })
    }

    /// What the dropdowns show while nothing is chosen, each text once.
    pub fn dropdown_placeholders(&self) -> Vec<String> {
        let mut texts = Vec::new();
        self.layout.view.walk(&mut |view| {
            if let ViewKind::Dropdown(dropdown) = &view.kind {
                let text = dropdown.placeholder.clone().unwrap_or_default();
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
        });
        texts
    }

    /// What the file says that neither the picture nor the accessibility tree tells.
    pub fn told(&self, dark: bool) -> Told {
        Told {
            styles: self.text_styles(dark),
            placeholders: self.dropdown_placeholders(),
            buttons: self.buttons(),
        }
    }

    fn buttons(&self) -> Vec<ToldButton> {
        let mut buttons = Vec::new();
        self.layout.view.walk(&mut |view| {
            let ViewKind::Button(button) = &view.kind else {
                return;
            };
            let is_shape = |it: &StackItem| matches!(it, StackItem::Shape { .. });
            // Nobody draws the background of a stack.
            let is_picture_only = match &button.content {
                ButtonContent::Stack { items, .. } => {
                    view.common.border.is_none() && items.iter().any(is_shape)
                }
                _ => false,
            };
            let mut words = Vec::new();
            collect_words(view, &mut words);
            buttons.push(ToldButton {
                name: words.join(" "),
                is_picture_only,
            });
        });
        buttons
    }

    /// The style of each label, in the order of the file: what the file declares, and where it
    /// declares nothing, what the scene view draws then.
    pub fn text_styles(&self, dark: bool) -> Vec<TextStyle> {
        const BLACK: [u8; 4] = [0, 0, 0, 255];
        let environment = Environment {
            dark_mode: dark,
            ..Environment::default()
        };
        let palette = &self.layout.references.colors;
        let mut styles = Vec::new();
        self.layout.view.walk(&mut |view| {
            let ViewKind::Label(label) = &view.kind else {
                return;
            };
            let declared = &label.text_appearance;
            let color = declared.color.as_ref().map_or(BLACK, |color| {
                let color = palette.resolve(color, &environment);
                let alpha = (color.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                [color.red, color.green, color.blue, alpha]
            });
            let weight = match declared.font_weight {
                Some(weight) => weight.clamp(100.0, 900.0).round() as u32,
                None if declared.has(model::TextStyle::Bold) => 700,
                None => 400,
            };
            styles.push(TextStyle {
                text: label.text.clone(),
                color: Some(color),
                font_family: declared.font_families.first().cloned(),
                font_size: Some(declared.size()),
                font_weight: Some(weight),
                is_italic: declared.has(model::TextStyle::Italic),
                line_height: declared
                    .line_height_multiplier
                    .map(|it| it * declared.size()),
                rows: None,
            });
        });
        styles
    }
}

#[cfg(test)]
mod tests {
    use airship_gpui::layout::model::Presentation;

    use super::*;

    const LAYOUT: &str = r##"{
        "version": 1,
        "presentation": {"type": "modal", "default_placement": {"size": {"width": "80%", "height": "60%"}}},
        "view": {"type": "label", "text": "Welcome", "text_appearance": {"font_size": 20, "color": {"default": {"hex": "#000000"}}}}
    }"##;

    fn texts(file: &SceneFile) -> Vec<String> {
        let mut texts = Vec::new();
        file.layout.view.walk(&mut |view| {
            if let ViewKind::Label(label) = &view.kind {
                texts.push(label.text.clone());
            }
        });
        texts
    }

    #[test]
    fn a_bare_layout_is_drawn_as_it_is() {
        let file = SceneFile::parse(LAYOUT).unwrap();

        assert_eq!(file.shape, Shape::Layout);
        assert!(matches!(file.layout.presentation, Presentation::Modal(_)));
        assert_eq!(texts(&file), ["Welcome"]);
    }

    #[test]
    fn a_message_with_a_layout_gives_that_layout() {
        let message = format!(
            r#"{{"name": "m", "display_type": "layout", "display": {{"layout": {LAYOUT}}}}}"#
        );
        let file = SceneFile::parse(&message).unwrap();

        assert_eq!(file.shape, Shape::Message);
        assert_eq!(texts(&file), ["Welcome"]);
    }

    #[test]
    fn a_message_of_an_older_type_becomes_a_scene() {
        let message = r##"{
            "display_type": "modal",
            "display": {
                "heading": {"text": "Sale"},
                "body": {"text": "Ends on Friday"},
                "buttons": [{"id": "ok", "label": {"text": "Fine"}}]
            }
        }"##;
        let file = SceneFile::parse(message).unwrap();

        assert_eq!(file.shape, Shape::Message);
        assert!(matches!(file.layout.presentation, Presentation::Modal(_)));
        let texts = texts(&file);
        for text in ["Sale", "Ends on Friday", "Fine"] {
            assert!(
                texts.iter().any(|it| it == text),
                "{text} is not in {texts:?}"
            );
        }
    }

    #[test]
    fn the_two_wrappers_of_the_layout_tests_are_read() {
        let wrapped = format!(
            r#"{{"in_app_message": {{"message": {{"display_type": "layout", "display": {{"layout": {LAYOUT}}}}}}}}}"#
        );
        let file = SceneFile::parse(&wrapped).unwrap();
        assert_eq!(file.shape, Shape::WrappedMessage);
        assert_eq!(texts(&file), ["Welcome"]);

        let wrapped = format!(r#"{{"_comment": "c", "layout": {LAYOUT}}}"#);
        let file = SceneFile::parse(&wrapped).unwrap();
        assert_eq!(file.shape, Shape::WrappedLayout);
        assert_eq!(texts(&file), ["Welcome"]);
    }

    #[test]
    fn each_placeholder_of_a_dropdown_is_listed_once() {
        let dropdown = |placeholder: &str| {
            format!(
                r#"{{"size": {{"width": "100%", "height": 40}}, "view": {{
                    "type": "dropdown_input", "identifier": "d", {placeholder}
                    "text_appearance": {{"font_size": 14}},
                    "options": {{"type": "default", "options": [{{"reporting_value": "a", "label": "A"}}]}}}}}}"#
            )
        };
        let [pick, none] = [r#""place_holder": "Pick a pier","#, ""].map(dropdown);
        let layout = format!(
            r#"{{"presentation": {{"type": "modal", "default_placement": {{"size": {{"width": "80%", "height": "60%"}}}}}},
            "view": {{"type": "form_controller", "identifier": "f", "submit": "submit_event", "view": {{
                "type": "linear_layout", "direction": "vertical", "items": [{pick}, {none}, {pick}]}}}}}}"#
        );
        let file = SceneFile::parse(&layout).unwrap();

        assert_eq!(file.dropdown_placeholders(), ["Pick a pier", ""]);
    }

    #[test]
    fn a_button_of_shapes_without_a_box_is_listed_as_a_picture() {
        let button = |name: &str, more: &str, item: &str| {
            format!(
                r##"{{"size": {{"width": 40, "height": 40}}, "view": {{
                    "type": "stack_image_button", "identifier": "b", "button_click": [], {more}
                    {name}, "items": [{item}]}}}}"##
            )
        };
        let shape = r##"{"type": "shape", "shape": {"type": "rectangle", "scale": 1,
            "color": {"default": {"hex": "#22AA66"}}}}"##;
        let icon = r##"{"type": "icon", "icon": {"type": "icon", "icon": "close", "scale": 1,
            "color": {"default": {"hex": "#22AA66"}}}}"##;
        let border = r##""border": {"radius": 4, "stroke_width": 1,
            "stroke_color": {"default": {"hex": "#22AA66"}}},"##;
        let ground = r##""background_color": {"default": {"hex": "#22AA66"}},"##;
        let named = |name: &str| format!(r#""content_description": "{name}""#);
        let items = [
            button(&named("plain"), "", shape),
            button(
                r#""localized_content_description": {"fallback": "localized"}"#,
                "",
                shape,
            ),
            button(&named("icon"), "", icon),
            button(&named("border"), border, shape),
            button(&named("ground"), ground, shape),
        ]
        .join(",");
        let layout = format!(
            r#"{{"presentation": {{"type": "modal", "default_placement": {{"size": {{"width": "80%", "height": "60%"}}}}}},
            "view": {{"type": "linear_layout", "direction": "vertical", "items": [{items}]}}}}"#
        );
        let file = SceneFile::parse(&layout).unwrap();
        let mut buttons = 0;
        file.layout
            .view
            .walk(&mut |view| buttons += usize::from(matches!(view.kind, ViewKind::Button(_))));

        assert_eq!(buttons, 5);
        let buttons = file.buttons().into_iter();
        let pictures: Vec<_> = buttons.filter(|it| it.is_picture_only).collect();
        let names: Vec<_> = pictures.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["plain", "localized", "ground"]);
    }

    #[test]
    fn a_button_without_a_description_has_the_name_of_its_labels() {
        let label = |text: &str| {
            format!(
                r#"{{"size": {{"width": "100%", "height": "auto"}}, "view": {{
                    "type": "label", "text": "{text}", "text_appearance": {{}}}}}}"#
            )
        };
        let (one, two) = (label("Like"), label("it"));
        let layout = format!(
            r#"{{"presentation": {{"type": "modal", "default_placement": {{"size": {{"width": "80%", "height": "60%"}}}}}},
            "view": {{"type": "button_layout", "identifier": "b", "button_click": [], "view": {{
                "type": "linear_layout", "direction": "vertical", "items": [{one}, {two}]}}}}}}"#
        );
        let file = SceneFile::parse(&layout).unwrap();

        let like = ToldButton {
            name: "Like it".into(),
            is_picture_only: false,
        };
        assert_eq!(file.buttons(), [like]);
    }

    #[test]
    fn the_text_styles_are_what_the_file_declares() {
        let layout = r##"{
            "presentation": {"type": "modal", "default_placement": {"size": {"width": "80%", "height": "60%"}}},
            "view": {"type": "linear_layout", "direction": "vertical", "items": [
                {"size": {"width": "100%", "height": "auto"}, "view": {
                    "type": "label", "text": "Title",
                    "text_appearance": {
                        "font_size": 24, "styles": ["bold", "italic"], "line_height_multiplier": 1.5, "font_families": ["Georgia", "serif"],
                        "color": {"default": {"hex": "#102030", "alpha": 0.5},
                                  "selectors": [{"dark_mode": true, "color": {"hex": "#ffffff"}}]}
                    }}},
                {"size": {"width": "100%", "height": "auto"}, "view": {
                    "type": "label", "text": "Body",
                    "text_appearance": {"font_size": 16, "font_weight": 300, "styles": ["bold"]}}}
            ]}
        }"##;
        let file = SceneFile::parse(layout).unwrap();

        let light = file.text_styles(false);
        assert_eq!(
            light,
            [
                TextStyle {
                    text: "Title".into(),
                    color: Some([0x10, 0x20, 0x30, 128]),
                    font_family: Some("Georgia".into()),
                    font_size: Some(24.0),
                    font_weight: Some(700),
                    is_italic: true,
                    line_height: Some(36.0),
                    rows: None,
                },
                TextStyle {
                    text: "Body".into(),
                    color: Some([0, 0, 0, 255]),
                    font_family: None,
                    font_size: Some(16.0),
                    font_weight: Some(300),
                    ..TextStyle::default()
                },
            ]
        );
        let dark = file.text_styles(true);
        assert_eq!(dark[0].color, Some([255, 255, 255, 255]));
    }

    #[test]
    fn what_the_file_leaves_out_is_what_the_scene_view_draws_then() {
        let layout = r##"{
            "presentation": {"type": "modal", "default_placement": {"size": {"width": "80%", "height": "60%"}}},
            "view": {"type": "linear_layout", "direction": "vertical", "items": [
                {"size": {"width": "100%", "height": "auto"}, "view": {"type": "label", "text": "Plain", "text_appearance": {}}},
                {"size": {"width": "100%", "height": "auto"}, "view": {
                    "type": "label", "text": "Heavy", "text_appearance": {"font_weight": 1200}}},
                {"size": {"width": "100%", "height": "auto"}, "view": {
                    "type": "label", "text": "Thin", "text_appearance": {"font_weight": 20}}}
            ]}
        }"##;
        let file = SceneFile::parse(layout).unwrap();

        let styles = file.text_styles(false);

        assert_eq!(
            styles[0],
            TextStyle {
                text: "Plain".into(),
                color: Some([0, 0, 0, 255]),
                font_family: None,
                font_size: Some(16.0),
                font_weight: Some(400),
                ..TextStyle::default()
            },
            "black text of 16 pixels and of normal weight"
        );
        assert_eq!(styles[1].font_weight, Some(900), "no weight above 900");
        assert_eq!(styles[2].font_weight, Some(100), "no weight below 100");
    }

    #[test]
    fn a_file_without_a_scene_says_what_is_wrong() {
        let error = SceneFile::parse("[1, 2").unwrap_err();
        assert!(error.contains("not JSON"), "{error}");

        let error = SceneFile::parse(r#"{"name": "nothing"}"#).unwrap_err();
        assert!(error.contains("display_type"), "{error}");

        let error = SceneFile::parse(r#"{"display_type": "custom", "display": {"custom": {}}}"#)
            .unwrap_err();
        assert!(error.contains("custom"), "{error}");
    }
}
