//! What a person perceives and does, read from the accessibility tree and driven by mouse and keys.

use airship_preference_view::{PreferenceCenterEvent, PreferenceCenterView};
use gpui::{
    Bounds, Entity, Focusable, KeyUpEvent, Keystroke, Modifiers, Pixels, TestAppContext,
    VisualTestContext, px, size,
};
use serde_json::Value;

use crate::fake::Fake;

pub const ICON: &str = "https://example.com/icon.svg";
const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#;

pub struct Screen<'a> {
    pub view: Entity<PreferenceCenterView>,
    pub cx: &'a mut VisualTestContext,
}

/// Opens the center `prefs` and focuses it, as a host would. Loads finish unless `fake` holds them.
pub fn open<'a>(fake: &Fake, cx: &'a mut TestAppContext) -> Screen<'a> {
    let services = std::sync::Arc::new(fake.clone());
    let server = fake.clone();
    let images: airship_ui::ImageLoader = std::sync::Arc::new(move |url| {
        let offline = {
            let mut server = server.server();
            server.icon_loads += 1;
            server.icons_offline
        };
        Box::pin(async move {
            match url.as_str() {
                ICON if !offline => Ok(SVG.to_vec()),
                _ => Err(std::io::Error::other("no such image").into()),
            }
        })
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        PreferenceCenterView::new("prefs", services, images, window, cx)
    });
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(480.), px(640.)));
    cx.update(|window, cx| window.focus(&view.focus_handle(cx), cx));
    cx.run_until_parked();
    Screen { view, cx }
}

impl Screen<'_> {
    fn tree(&mut self) -> Value {
        self.cx.run_until_parked();
        let tree = self.cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.debug_a11y_tree_json()
        });
        serde_json::from_str(&tree.expect("accessibility is on")).unwrap()
    }

    fn nodes(&mut self) -> Vec<Value> {
        let tree = self.tree();
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .cloned()
            .collect()
    }

    /// Everything a screen reader would say, one line for each fact, in no particular order.
    pub fn words(&mut self) -> Vec<String> {
        self.nodes()
            .iter()
            .flat_map(|node| ["label", "value", "description"].map(|key| node["aria"][key].clone()))
            .filter_map(|text| text.as_str().map(str::to_owned))
            .collect()
    }

    pub fn says(&mut self, text: &str) -> bool {
        self.words().iter().any(|words| words == text)
    }

    /// The control with this name.
    pub fn find(&mut self, name: &str) -> Option<Value> {
        let tree = self.tree();
        let nodes = tree["nodes"].as_object().unwrap();
        let is_control = |node: &Value| {
            ["Switch", "CheckBox", "Button"].contains(&node["aria"]["role"].as_str().unwrap())
        };
        nodes
            .values()
            .find(|node| is_control(node) && name_of(node, nodes) == name)
            .cloned()
    }

    pub fn shows_an_image(&mut self) -> bool {
        let nodes = self.nodes();
        nodes.iter().any(|node| node["aria"]["role"] == "Image")
    }

    pub fn is_on(&mut self, name: &str) -> bool {
        let control = self.find(name);
        let control = control.unwrap_or_else(|| panic!("no control is named {name}"));
        control["aria"]["toggled"] == "True"
    }

    pub fn focused(&mut self) -> Option<String> {
        let tree = self.tree();
        let nodes = tree["nodes"].as_object().unwrap();
        let focused = nodes.get(tree["gpui_focus"].as_str()?)?;
        Some(name_of(focused, nodes))
    }

    pub fn bounds(&mut self, name: &str) -> Bounds<Pixels> {
        let control = self.find(name);
        let control = control.unwrap_or_else(|| panic!("no control is named {name}"));
        // Controls are drawn under their id, which the tree shows as `Name("<id>")`.
        let id = control["element_id"].as_str().unwrap();
        let id = id.trim_start_matches("Name(\"").trim_end_matches("\")");
        self.cx
            .debug_bounds(id.to_owned().leak())
            .unwrap_or_else(|| panic!("{id} is not drawn"))
    }

    pub fn window(&mut self) -> Bounds<Pixels> {
        let size = self.cx.update(|window, _| window.viewport_size());
        Bounds::new(Default::default(), size)
    }

    /// Whether the whole control is inside the window.
    pub fn in_view(&mut self, name: &str) -> bool {
        let bounds = self.bounds(name);
        let window = self.window();
        bounds.top() >= window.top()
            && bounds.bottom() <= window.bottom()
            && bounds.left() >= window.left()
            && bounds.right() <= window.right()
    }

    /// Clicks without letting any background work finish first.
    pub fn click_fast(&mut self, name: &str) {
        let bounds = self.bounds(name);
        self.cx.simulate_click(bounds.center(), Modifiers::none());
    }

    pub fn click(&mut self, name: &str) {
        self.click_fast(name);
        self.cx.run_until_parked();
    }

    /// Presses and releases keys. A focused control reacts when enter or space comes up.
    pub fn press(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse(key).unwrap(),
            });
        }
        self.cx.run_until_parked();
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.cx.simulate_resize(size(px(width), px(height)));
        self.cx.run_until_parked();
    }

    pub fn update(
        &mut self,
        update: impl FnOnce(&mut PreferenceCenterView, &mut gpui::Context<PreferenceCenterView>),
    ) {
        self.view.update(self.cx, update);
        self.cx.run_until_parked();
    }

    pub fn events(&mut self) -> futures::channel::mpsc::UnboundedReceiver<PreferenceCenterEvent> {
        self.cx.events(&self.view)
    }
}

/// The name of a control: its label, or else the text inside it.
fn name_of(node: &Value, nodes: &serde_json::Map<String, Value>) -> String {
    if let Some(label) = node["aria"]["label"].as_str() {
        return label.to_owned();
    }
    let children = node["children"].as_array().into_iter().flatten();
    children
        .filter_map(|child| nodes[child.as_str()?]["aria"]["value"].as_str())
        .collect()
}
