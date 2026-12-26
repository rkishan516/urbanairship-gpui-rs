//! Where the focus goes in an app that shows more than one scene.

use std::rc::Rc;
use std::time::Duration;

use airship_layout::report::Resolution;
use airship_scene_view::{SceneOptions, SceneView};
use airship_ui::{Button, Modal};
use gpui::{
    Context, Entity, FocusHandle, IntoElement, Modifiers, MouseButton, Render, Role,
    TestAppContext, VisualTestContext, Window, div, point, prelude::*, px,
};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, focused_name, layout};

/// Buttons of an app around some scenes.
struct App {
    has_field: bool,
    /// Shows a field that the app has the handle of.
    has_extra: bool,
    extra: FocusHandle,
    /// Shows a dialog of the app over everything.
    has_sheet: bool,
    scenes: Vec<Entity<SceneView>>,
    /// A scene of another window that this one tells about.
    watched: Option<Entity<SceneView>>,
}

impl Render for App {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(scene) = &self.watched {
            scene.read(cx);
        }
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
            .children(self.has_extra.then(|| {
                let field = div().id("Extra").role(Role::Button).aria_label("Extra");
                field.track_focus(&self.extra).w(px(80.)).h(px(30.))
            }))
            .children(slots.map(|scene| div().w(px(400.)).h(px(100.)).child(scene)))
            .child(own("Last"))
            .children((self.has_sheet).then(|| Modal::new("sheet").child(own("Sheet"))))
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
        let (app, cx) = cx.add_window_view(|window, cx| {
            window.activate_window();
            App {
                has_field: true,
                has_extra: false,
                extra: cx.focus_handle(),
                has_sheet: false,
                scenes: vec![],
                watched: None,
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

    /// The app closes these in one go, without a frame in between.
    fn dismiss(&mut self, scenes: &[Entity<SceneView>]) {
        self.cx.update(|window, cx| {
            for scene in scenes {
                scene.update(cx, |scene, cx| {
                    scene.dismiss(Resolution::UserDismissed, window, cx);
                });
            }
        });
        self.cx.run_until_parked();
    }

    fn change(&mut self, change: impl FnOnce(&mut App)) {
        self.app.update(self.cx, |app, cx| {
            change(app);
            cx.notify();
        });
        self.wait();
    }

    fn blur(&mut self) {
        self.cx.update(|window, cx| window.blur(cx));
        self.wait();
    }

    /// The user goes on from stop to stop, to the button of this name.
    fn tab_to(&mut self, name: &str) {
        let mut stops = Vec::new();
        for _ in 0..12 {
            stops.push(self.stop());
            if stops.last().unwrap() == name {
                return;
            }
            self.cx.update(|window, cx| window.focus_next(cx));
            self.wait();
        }
        panic!("no way to {name}: {stops:?}");
    }

    /// The app takes all scenes away at once.
    fn remove_all(&mut self) {
        self.app.update(self.cx, |app, cx| {
            app.scenes.clear();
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

const KINDS: [(&str, Present); 3] = [("story", slot), ("dialog", dialog), ("banner", low)];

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

/// The app gets the focus back when the scene closes, not again when it drops the view.
#[gpui::test]
fn a_scene_that_has_closed_moves_the_focus_no_more(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        for moves_on in [false, true] {
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let scene = desk.open(&present(story("a")));
            desk.dismiss(std::slice::from_ref(&scene));
            desk.wait();
            assert_eq!(desk.stop(), "Field", "{kind}");
            drop(scene);
            desk.app.clone().update_in(desk.cx, |app, window, cx| {
                window.blur(cx);
                if moves_on {
                    app.has_extra = true;
                    window.focus(&app.extra, cx);
                }
                app.scenes.clear();
                cx.notify();
            });
            desk.wait();
            let expected = if moves_on { "Extra" } else { "null" };
            assert_eq!(desk.stop(), expected, "{kind}");
        }
    }
}

/// The user is in the app, which drops the scene and moves on to a new field in one go.
#[gpui::test]
fn a_scene_that_goes_leaves_a_new_field_the_focus(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (kind, present) in [KINDS[0], KINDS[2]] {
        for (when, closes, is_kept) in [
            ("open", false, false),
            ("closed", true, false),
            ("closed and kept for a while", true, true),
        ] {
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let mut scene = Some(desk.open(&present(story("a"))));
            desk.click("Home");
            if closes {
                desk.dismiss(&[scene.clone().unwrap()]);
                desk.wait();
            }
            if is_kept {
                desk.remove_all();
            } else {
                scene = None;
            }
            desk.app.clone().update_in(desk.cx, |app, window, cx| {
                app.has_extra = true;
                window.focus(&app.extra, cx);
                app.scenes.clear();
                drop(scene);
                cx.notify();
            });
            desk.wait();
            let stop = desk.stop();
            if stop != "Extra" {
                wrong.push(format!("{kind}, {when}: {stop}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The user has left the field while a story was open, and another scene comes and goes.
#[gpui::test]
fn a_scene_forgets_the_place_that_the_user_has_left(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (kind, present) in KINDS {
        for (goes_to, expected) in [(None, "null"), (Some("Home"), "Home")] {
            for closes_story_first in [false, true] {
                let (mut cx, mut other) = (cx.clone(), cx.clone());
                let mut desk = Desk::new(&mut cx);
                // The same in another window, where the user stays in the field.
                let mut calm = Desk::new(&mut other);
                let calm_story = calm.open(&slot(story("c")));
                let story_a = desk.open(&slot(story("a")));
                (0..4).for_each(|_| desk.wait());
                desk.click("Home");
                if goes_to.is_none() {
                    desk.blur();
                }
                let scene = desk.open(&present(story("b")));
                let mut scenes = [scene, story_a];
                if closes_story_first {
                    scenes.reverse();
                }
                for scene in scenes {
                    desk.close(scene);
                }
                calm.close(calm_story);
                let stops = (desk.stop(), calm.stop());
                if stops != (expected.to_owned(), "Field".to_owned()) {
                    wrong.push(format!(
                        "{kind}, to {goes_to:?}, story first: {closes_story_first}: {stops:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[gpui::test]
fn a_dialog_of_the_app_between_two_scenes_keeps_the_place_of_the_first(cx: &mut TestAppContext) {
    for (kind, first) in [KINDS[0], KINDS[2]] {
        let mut cx = cx.clone();
        let mut desk = Desk::new(&mut cx);
        let below = desk.open(&first(story("a")));
        desk.change(|app| app.has_sheet = true);
        let sheet = desk.stop();
        let above = desk.open(&dialog(story("b")));
        assert_ne!(desk.stop(), sheet, "{kind}");
        desk.close(above);
        assert_eq!(desk.stop(), sheet, "{kind}");
        desk.change(|app| app.has_sheet = false);
        desk.close(below);
        assert_eq!(desk.stop(), "Field", "{kind}");
    }
}

/// The user was in a field that has gone since, and not in the one from before.
#[gpui::test]
fn the_place_from_before_the_last_one_is_no_replacement(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        let mut cx = cx.clone();
        let mut desk = Desk::new(&mut cx);
        let _below = desk.open(&slot(story("a")));
        desk.change(|app| app.has_extra = true);
        desk.app
            .clone()
            .update_in(desk.cx, |app, window, cx| window.focus(&app.extra, cx));
        let above = desk.open(&present(story("b")));
        desk.change(|app| app.has_extra = false);
        desk.close(above);
        let stop = desk.stop();
        assert!(!["Field", "null"].contains(&&*stop), "{kind}: {stop}");
    }
}

/// The app keeps the view.
#[gpui::test]
fn a_scene_that_is_not_drawn_any_more_gives_the_focus_back(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        let mut cx = cx.clone();
        let mut desk = Desk::new(&mut cx);
        let kept = desk.open(&present(story("a")));
        desk.remove_all();
        assert_eq!(desk.stop(), "Field", "{kind}");
        desk.blur();
        drop(kept);
        desk.wait();
        assert_eq!(desk.stop(), "null", "{kind}, dropped");
    }
}

/// A button that a tap hides, and one that stays.
fn hiding() -> Value {
    let action = json!({ "type": "set", "key": "gone", "value": true });
    let handlers = json!([{ "type": "tap", "state_actions": [action] }]);
    let hides = button("hides", json!({ "event_handlers": handlers }));
    let is_gone = json!({ "key": "gone", "value": { "equals": true } });
    let visibility = json!({ "default": true, "invert_when_state_matches": is_gone });
    let hides = merged(hides, json!({ "visibility": visibility }));
    with_state(column(vec![hides, button("stays", json!({}))]))
}

/// What had the focus hides itself, and the app ends the scene after that.
#[gpui::test]
fn a_scene_gives_the_focus_back_that_went_with_its_view(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (kind, present) in KINDS {
        for by_key in [false, true] {
            for is_away in [false, true] {
                for is_removed in [false, true] {
                    let mut cx = cx.clone();
                    let mut desk = Desk::new(&mut cx);
                    let scene = desk.open(&present(hiding()));
                    desk.tab_to("hides label");
                    if by_key {
                        desk.cx.simulate_keystrokes("enter");
                        desk.wait();
                    } else {
                        desk.click("hides");
                    }
                    if is_away {
                        desk.cx.deactivate_window();
                        desk.wait();
                    }
                    assert!(desk.cx.debug_bounds("hides").is_none());
                    if is_removed {
                        desk.remove(scene);
                    } else {
                        desk.close(scene);
                    }
                    desk.cx.update(|window, _| window.activate_window());
                    desk.wait();
                    let stop = desk.stop();
                    if stop != "Field" {
                        wrong.push(format!(
                            "{kind}, by key: {by_key}, away: {is_away}, removed: {is_removed}: \
                             {stop}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The view goes while the user is in another app.
#[gpui::test]
fn a_scene_gives_the_focus_back_that_went_while_the_window_was_left(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        for ends_away in [false, true] {
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let scene = desk.open(&present(hiding()));
            desk.tab_to("hides label");
            desk.cx.deactivate_window();
            desk.click("hides");
            assert!(desk.cx.debug_bounds("hides").is_none());
            if ends_away {
                desk.remove(scene);
                desk.cx.update(|window, _| window.activate_window());
                desk.wait();
            } else {
                desk.cx.update(|window, _| window.activate_window());
                desk.wait();
                desk.remove(scene);
            }
            assert_eq!(desk.stop(), "Field", "{kind}, ends away: {ends_away}");
        }
    }
}

/// The focus of the scene is gone, and the user or the app has moved on before the scene ends.
#[gpui::test]
fn a_scene_whose_view_has_gone_leaves_the_user_where_they_are(cx: &mut TestAppContext) {
    for (kind, present) in [KINDS[0], KINDS[2]] {
        for (moves_on, expected) in [
            ("to a button", "Home"),
            ("to a button and away", "null"),
            ("to a new field", "Extra"),
        ] {
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let scene = desk.open(&present(hiding()));
            desk.click("hides");
            assert_eq!(desk.stop(), "null");
            if moves_on == "to a new field" {
                desk.app.clone().update_in(desk.cx, |app, window, cx| {
                    app.has_extra = true;
                    window.focus(&app.extra, cx);
                    cx.notify();
                    scene.update(cx, |scene, cx| {
                        scene.dismiss(Resolution::UserDismissed, window, cx);
                    });
                });
                desk.wait();
            } else {
                desk.click("Home");
                if expected == "null" {
                    desk.blur();
                }
            }
            desk.close(scene);
            assert_eq!(desk.stop(), expected, "{kind}, {moves_on}");
        }
    }
}

/// The user has left the scene for nothing else, while its view is still there.
#[gpui::test]
fn a_scene_that_the_user_has_left_gives_no_focus_back(cx: &mut TestAppContext) {
    for (kind, present) in [KINDS[0], KINDS[2]] {
        let mut cx = cx.clone();
        let mut desk = Desk::new(&mut cx);
        let scene = desk.open(&present(hiding()));
        desk.tab_to("hides label");
        desk.blur();
        desk.close(scene);
        assert_eq!(desk.stop(), "null", "{kind}");
    }
}

/// The user is in another app while this one takes the scene away.
#[gpui::test]
fn the_app_has_the_focus_when_its_window_is_active_again(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        for closes in [false, true] {
            for moves_on in [false, true] {
                let what = format!("{kind}, closes: {closes}, moves on: {moves_on}");
                let mut cx = cx.clone();
                let mut desk = Desk::new(&mut cx);
                let ok = button("ok", json!({}));
                let kept = desk.open(&present(tour(
                    json!({}),
                    vec![json!({ "identifier": "a1", "view": ok })],
                    vec![],
                )));
                desk.tab_to("ok label");
                desk.cx.deactivate_window();
                desk.remove_all();
                if closes {
                    desk.dismiss(std::slice::from_ref(&kept));
                    desk.wait();
                }
                if moves_on {
                    desk.app.clone().update_in(desk.cx, |app, window, cx| {
                        app.has_extra = true;
                        window.focus(&app.extra, cx);
                        cx.notify();
                    });
                    desk.wait();
                }
                desk.cx.update(|window, _| window.activate_window());
                desk.wait();
                let expected = if moves_on { "Extra" } else { "Field" };
                assert_eq!(desk.stop(), expected, "{what}");
            }
        }
    }
}

/// The user types in a scene and goes to another app. This one ends the scene meanwhile.
#[gpui::test]
fn the_app_has_the_focus_when_a_field_went_with_its_scene_in_an_inactive_window(
    cx: &mut TestAppContext,
) {
    let mut wrong = Vec::new();
    for (kind, present) in KINDS {
        for way in [
            "dismisses",
            "drops",
            "dismisses and drops at once",
            "only dismisses",
        ] {
            // A window that is covered draws nothing until it is back.
            for (draws, field_goes) in [(true, false), (false, false), (true, true), (false, true)]
            {
                let what = format!(
                    "{kind}, the app {way} it, draws: {draws}, own field goes: {field_goes}"
                );
                let mut cx = cx.clone();
                let mut desk = Desk::new(&mut cx);
                let field = sized(
                    json!("100%"),
                    json!("auto"),
                    text_input("name", "text", json!({})),
                );
                let scene = desk.open(&present(list("vertical", vec![field])));
                desk.tab_to(r#""Name(\"input\")""#);
                desk.cx.deactivate_window();
                if field_goes {
                    desk.app.update(desk.cx, |app, cx| {
                        app.has_field = false;
                        cx.notify();
                    });
                }
                desk.cx.run_until_parked();
                let kept = (way == "only dismisses").then(|| scene.clone());
                if way != "drops" {
                    desk.dismiss(std::slice::from_ref(&scene));
                }
                if draws && way != "dismisses and drops at once" {
                    desk.wait();
                }
                if way != "only dismisses" {
                    drop(scene);
                    desk.app.update(desk.cx, |app, cx| {
                        app.scenes.clear();
                        cx.notify();
                    });
                }
                if draws {
                    desk.wait();
                }
                desk.cx.update(|window, _| window.activate_window());
                desk.wait();
                let first = desk.stop();
                drop(kept);
                desk.wait();
                let later = desk.stop();
                let near: &[_] = if field_goes {
                    &["Home", "Send", "Last"]
                } else {
                    &["Field"]
                };
                if first != later || !near.contains(&&*first) {
                    wrong.push(format!("{what}: {first}, later {later}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The app has tabs and keeps the scene in one of them. The user leaves that tab three times.
#[gpui::test]
fn a_scene_that_is_drawn_again_gives_the_focus_back_again(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        for page_turns in [true, false] {
            let what = format!("{kind}, a page turns: {page_turns}");
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let ok = json!({ "identifier": "a2", "view": button("ok", json!({})) });
            let pages = vec![page("a1", lasts(2.)), ok];
            let kept = desk.open(&present(tour(json!({}), pages, vec![])));
            for round in 1..=3 {
                desk.remove_all();
                assert_eq!(desk.stop(), "Field", "{what}, round {round}");
                desk.change(|app| app.scenes.push(kept.clone()));
                if round == 1 {
                    (0..4).for_each(|_| desk.wait());
                }
                if !page_turns || round > 1 {
                    desk.tab_to("ok label");
                }
                assert_ne!(desk.stop(), "Field", "{what}, round {round}");
            }
            desk.close(kept);
            assert_eq!(desk.stop(), "Field", "{what}, closed");
        }
    }
}

/// A dialog gives the focus back to the scene below, even if that was away before.
#[gpui::test]
fn a_dialog_over_a_scene_that_is_drawn_again_gives_it_the_focus_back(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        for was_away in [false, true] {
            let what = format!("{kind}, was away: {was_away}");
            let mut cx = cx.clone();
            let mut desk = Desk::new(&mut cx);
            let below = desk.open(&present(button("ok", json!({}))));
            desk.tab_to("ok label");
            if was_away {
                desk.remove_all();
                desk.change(|app| app.scenes.push(below.clone()));
                desk.tab_to("ok label");
            }
            let above = desk.open(&dialog(story("b")));
            assert_ne!(desk.stop(), "ok label", "{what}");
            desk.close(above);
            assert_eq!(desk.stop(), "ok label", "{what}");
            desk.close(below);
            assert_eq!(desk.stop(), "Field", "{what}");
        }
    }
}

#[gpui::test]
fn a_scene_that_moves_leaves_the_focus_to_the_window_it_was_in(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        let (mut first, mut second) = (cx.clone(), cx.clone());
        let mut one = Desk::new(&mut first);
        let mut two = Desk::new(&mut second);
        let scene = one.open(&present(story("a")));
        one.app.update(one.cx, |app, cx| {
            app.scenes.clear();
            cx.notify();
        });
        two.change(|app| app.scenes.push(scene.clone()));
        one.wait();
        assert_eq!(one.stop(), "Field", "{kind}");
        two.close(scene);
        assert_eq!(
            (one.stop(), two.stop()),
            ("Field".into(), "Field".into()),
            "{kind}"
        );
    }
}

#[gpui::test]
fn two_windows_that_drop_their_scenes_at_once_have_the_focus_back(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        let (mut first, mut second) = (cx.clone(), cx.clone());
        let mut one = Desk::new(&mut first);
        let mut two = Desk::new(&mut second);
        // The test keeps the scenes, so only that nothing draws them is their end.
        let _kept = [
            one.open(&present(story("a"))),
            two.open(&present(story("b"))),
        ];
        let apps = [one.app.clone(), two.app.clone()];
        cx.update(|cx| {
            for app in apps {
                app.update(cx, |app, cx| {
                    app.scenes.clear();
                    cx.notify();
                });
            }
        });
        one.wait();
        two.wait();
        assert_eq!(
            (one.stop(), two.stop()),
            ("Field".into(), "Field".into()),
            "{kind}"
        );
    }
}

/// The app closes all scenes in one go, or takes them away.
fn close_at_once(first: usize, cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let (a, first) = KINDS[first];
    for (b, second) in KINDS {
        for (c, third) in KINDS {
            for has_field in [true, false] {
                for order in orders.map(Some).into_iter().chain([None]) {
                    let mut cx = cx.clone();
                    let mut desk = Desk::new(&mut cx);
                    let scenes = [first(story("a")), second(story("b")), third(story("c"))]
                        .map(|it| desk.open(&it));
                    if !has_field {
                        desk.app.update(desk.cx, |app, cx| {
                            app.has_field = false;
                            cx.notify();
                        });
                        desk.wait();
                    }
                    if let Some(order) = order {
                        desk.dismiss(&order.map(|it| scenes[it].clone()));
                        desk.wait();
                    }
                    drop(scenes);
                    desk.remove_all();
                    let stop = desk.stop();
                    let is_right = match has_field {
                        true => stop == "Field",
                        false => ["Home", "Send", "Last"].contains(&stop.as_str()),
                    };
                    if !is_right {
                        wrong.push(format!("{a}, {b}, {c}, {order:?}, {has_field}: {stop}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[gpui::test]
fn the_app_has_the_focus_when_a_story_and_others_go_at_once(cx: &mut TestAppContext) {
    close_at_once(0, cx);
}

#[gpui::test]
fn the_app_has_the_focus_when_a_dialog_and_others_go_at_once(cx: &mut TestAppContext) {
    close_at_once(1, cx);
}

#[gpui::test]
fn the_app_has_the_focus_when_a_banner_and_others_go_at_once(cx: &mut TestAppContext) {
    close_at_once(2, cx);
}

#[gpui::test]
fn the_app_has_the_focus_when_a_scene_closes_while_another_leaves(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (what, first, second) in PAIRS {
        for closes_first in [0, 1] {
            for gap in [50, 150, 250, 450] {
                let mut cx = cx.clone();
                let mut desk = Desk::new(&mut cx);
                let mut scenes = [first(story("a")), second(story("b"))].map(|it| desk.open(&it));
                scenes.rotate_left(closes_first);
                for scene in scenes {
                    desk.dismiss(&[scene]);
                    desk.cx.executor().advance_clock(Duration::from_millis(gap));
                    desk.cx.update(|window, cx| window.simulate_next_frame(cx));
                    desk.cx.run_until_parked();
                }
                desk.remove_all();
                let stop = desk.stop();
                if stop != "Field" {
                    wrong.push(format!("{what}, {closes_first} first, {gap} ms: {stop}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The scene closes itself, by its clock or by a hold, while the user is in another window.
#[gpui::test]
fn a_scene_stays_with_its_window(cx: &mut TestAppContext) {
    let dismiss = json!({ "behaviors": ["dismiss"] });
    let holds = json!([{ "type": "hold", "identifier": "hold", "press_behavior": dismiss }]);
    let ending = tour(json!({}), vec![page("a", lasts(3.))], vec![]);
    let held = tour(
        json!({ "gestures": holds }),
        vec![page("a", json!({}))],
        vec![],
    );
    for (what, view) in [("clock", ending), ("hold", held)] {
        for is_watched in [false, true] {
            let (mut first, mut second) = (cx.clone(), cx.clone());
            let mut one = Desk::new(&mut first);
            let mut two = Desk::new(&mut second);
            let scene = one.open(&slot(view.clone()));
            if what == "hold" {
                let at = one.cx.debug_bounds("Last").unwrap().center() - point(px(0.), px(60.));
                let (left, none) = (MouseButton::Left, Modifiers::none());
                one.cx.simulate_mouse_down(at, left, none);
            }
            if is_watched {
                two.app.update(two.cx, |app, cx| {
                    app.watched = Some(scene.clone());
                    cx.notify();
                });
                two.cx.run_until_parked();
            } else {
                two.open(&slot(story("b")));
            }
            for _ in 0..40 {
                one.cx.executor().advance_clock(Duration::from_millis(100));
                one.cx.run_until_parked();
            }
            two.app.update(two.cx, |app, _| app.watched = None);
            drop(scene);
            one.remove_all();
            assert_eq!(one.stop(), "Field", "{what}, watched: {is_watched}");
        }
    }
}
