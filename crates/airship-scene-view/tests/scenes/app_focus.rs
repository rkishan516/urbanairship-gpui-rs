//! Where the focus goes in an app that shows more than one scene.

use std::rc::Rc;
use std::time::Duration;

use airship_layout::report::Resolution;
use airship_scene_view::{SceneOptions, SceneView};
use airship_ui::Button;
use gpui::{
    Context, Entity, IntoElement, Modifiers, Render, TestAppContext, VisualTestContext, Window,
    div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, focused_name, layout};

/// Buttons of an app around some scenes.
struct App {
    has_field: bool,
    scenes: Vec<Entity<SceneView>>,
}

impl Render for App {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let own = |name: &'static str| {
            Button::new(name)
                .aria_label(name)
                .debug_selector(move || name.into())
                .w(px(80.))
                .h(px(30.))
        };
        let slots = self.scenes.iter().cloned();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(own("Home"))
            .children(self.has_field.then(|| own("Field")))
            .child(own("Send"))
            .children(slots.map(|scene| div().w(px(400.)).h(px(100.)).child(scene)))
            .child(own("Last"))
    }
}

/// An app whose user is in its field.
struct Desk<'a> {
    app: Entity<App>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Desk<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        cx.update(airship_scene_view::init);
        let (app, cx) = cx.add_window_view(|window, _| {
            window.activate_window();
            App {
                has_field: true,
                scenes: vec![],
            }
        });
        let mut desk = Self { app, cx };
        desk.wait();
        desk.click("Field");
        assert_eq!(desk.stop(), "Field");
        desk
    }

    fn open(&mut self, scene: &Value) -> Entity<SceneView> {
        let layout = layout(scene).into();
        let view = self.cx.update(|window, cx| {
            let options = SceneOptions::new("seed", window);
            let host = Rc::new(Host::default());
            cx.new(|cx| SceneView::new(layout, options, host, window, cx))
        });
        self.app.update(self.cx, |app, cx| {
            app.scenes.push(view.clone());
            cx.notify();
        });
        self.wait();
        view
    }

    /// The scene closes by itself, and the app takes it away after that.
    fn close(&mut self, scene: Entity<SceneView>) {
        scene.update_in(self.cx, |scene, window, cx| {
            scene.dismiss(Resolution::UserDismissed, window, cx);
        });
        self.wait();
        self.remove(scene);
    }

    /// Nothing keeps the scene after this.
    fn remove(&mut self, scene: Entity<SceneView>) {
        let id = scene.entity_id();
        drop(scene);
        self.app.update(self.cx, |app, cx| {
            app.scenes.retain(|it| it.entity_id() != id);
            cx.notify();
        });
        self.wait();
    }

    /// Long enough for every motion.
    fn wait(&mut self) {
        for _ in 0..7 {
            self.cx.executor().advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
            self.cx.update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
        }
    }

    fn click(&mut self, name: &'static str) {
        let at = self.cx.debug_bounds(name).unwrap().center();
        self.cx.simulate_click(at, Modifiers::none());
        self.wait();
    }

    fn stop(&mut self) -> String {
        focused_name(self.cx)
    }
}

/// Two pages. The second one comes after two seconds.
fn story(name: &str) -> Value {
    let [first, second] = ["1", "2"].map(|it| format!("{name}{it}"));
    let pages = vec![page(&first, lasts(2.)), page(&second, json!({}))];
    tour(json!({}), pages, vec![])
}

fn slot(view: Value) -> Value {
    embedded(json!({ "width": "100%", "height": "100%" }), view)
}

fn dialog(view: Value) -> Value {
    let size = json!({ "size": { "width": 400, "height": 300 } });
    modal(size, json!({}), view)
}

fn low(view: Value) -> Value {
    banner("bottom", json!({}), view)
}

type Present = fn(Value) -> Value;

const PAIRS: [(&str, Present, Present); 7] = [
    ("two stories", slot, slot),
    ("a dialog over a story", slot, dialog),
    ("a story after a dialog", dialog, slot),
    ("a banner after a story", slot, low),
    ("a story after a banner", low, slot),
    ("a banner after a dialog", dialog, low),
    ("a dialog after a banner", low, dialog),
];

/// Where a scene that closes gives the focus to in the end.
#[gpui::test]
fn the_app_has_the_focus_when_all_scenes_are_gone(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (what, first, second) in PAIRS {
        for closes_first in [0, 1] {
            // Each page that comes takes the focus from the other scene.
            for pages_turn in [false, true] {
                for is_removed in [false, true] {
                    let mut cx = cx.clone();
                    let mut desk = Desk::new(&mut cx);
                    let mut scenes =
                        [first(story("a")), second(story("b"))].map(|it| desk.open(&it));
                    if pages_turn {
                        (0..4).for_each(|_| desk.wait());
                    }
                    scenes.rotate_left(closes_first);
                    for scene in scenes {
                        if is_removed {
                            desk.remove(scene);
                        } else {
                            desk.close(scene);
                        }
                    }
                    let stop = desk.stop();
                    if stop != "Field" {
                        wrong.push(format!(
                            "{what}, {closes_first} goes first, pages turn: {pages_turn}, \
                             removed: {is_removed}: {stop}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The stop before the place of the scene is as near as it gets.
#[gpui::test]
fn without_its_field_the_app_has_the_focus_on_a_button(cx: &mut TestAppContext) {
    for (what, first, second) in PAIRS {
        for closes_first in [0, 1] {
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let mut scenes = [first(story("a")), second(story("b"))].map(|it| desk.open(&it));
            desk.app.update(desk.cx, |app, cx| {
                app.has_field = false;
                cx.notify();
            });
            desk.wait();
            scenes.rotate_left(closes_first);
            for scene in scenes {
                desk.close(scene);
            }
            let stop = desk.stop();
            let own = ["Home", "Send", "Last"];
            assert!(
                own.contains(&stop.as_str()),
                "{what}, {closes_first} goes first: {stop}"
            );
        }
    }
}

/// The focus is only given back by the scene that has it.
#[gpui::test]
fn a_scene_that_closes_leaves_the_user_where_they_are(cx: &mut TestAppContext) {
    for (what, first, second) in [PAIRS[0], PAIRS[3], PAIRS[4]] {
        let mut cx = cx.clone();
        let mut desk = Desk::new(&mut cx);
        let scenes = [first(story("a")), second(story("b"))].map(|it| desk.open(&it));
        (0..4).for_each(|_| desk.wait());
        desk.click("Home");
        for scene in scenes {
            desk.close(scene);
            assert_eq!(desk.stop(), "Home", "{what}");
        }
    }
}
