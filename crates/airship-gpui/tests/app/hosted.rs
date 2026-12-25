//! What a web view of the app learns about the message around it.

use std::{cell::RefCell, rc::Rc};

use airship_gpui::{
    ActionOutcome, SceneExtensions, ShownMessage,
    layout::report::LayoutContext,
    message_of,
    scene_view::{HostNeed, HostPlace, HostView},
};
use gpui::{AnyView, App, AppContext, Empty, TestAppContext, Window};
use serde_json::{Map, Value, json};

use crate::support::{App as Running, World, scene_on_screen};

/// Writes down what it is asked for.
#[derive(Clone, Default)]
struct Heard(Rc<RefCell<Vec<String>>>);

impl SceneExtensions for Heard {
    fn provides(&self, _: HostNeed<'_>) -> bool {
        true
    }

    fn prepare(&self, need: HostNeed<'_>, _: &mut App) {
        self.0.borrow_mut().push(format!("prepare {need:?}"));
    }

    fn view(&self, _: HostView, _: &mut Window, _: &mut App) -> Option<AnyView> {
        self.0.borrow_mut().push("view".into());
        None
    }
}

#[gpui::test]
fn a_page_and_a_video_are_announced_before_their_message_shows(cx: &mut TestAppContext) {
    let world = World::new();
    let page = json!({ "type": "web_view", "url": "https://example.com/page" });
    let video = json!({
        "type": "media",
        "media_type": "video",
        "media_fit": "center_inside",
        "url": "https://example.com/clip.mp4",
    });
    let size = json!({ "width": "100%", "height": "50%" });
    let parts = json!({
        "type": "linear_layout",
        "direction": "vertical",
        "items": [{ "size": size, "view": page }, { "size": size, "view": video }],
    });
    world.set_messages(json!([scene_on_screen("news", parts)]));
    let heard = Heard::default();
    let options = world.options().scene_extensions(heard.clone());
    let mut app = world.launch_with(options, cx);

    app.open_screen("news");
    app.until("the views", |_| (heard.0.borrow().len() >= 4).then_some(()));
    let page = r#"prepare WebView { url: "https://example.com/page" }"#;
    assert_eq!(
        *heard.0.borrow(),
        [page, "prepare Video(Video)", "view", "view"]
    );
}

/// Shows nothing, and keeps the place of the page that it should show.
struct Pages(Rc<RefCell<Option<HostPlace>>>);

impl SceneExtensions for Pages {
    fn provides(&self, need: HostNeed<'_>) -> bool {
        matches!(need, HostNeed::WebView { .. })
    }

    fn view(&self, view: HostView, _: &mut Window, cx: &mut App) -> Option<AnyView> {
        if let HostView::Web { place, .. } = view {
            *self.0.borrow_mut() = Some(place);
        }
        Some(cx.new(|_| Empty).into())
    }
}

fn shown(app: &mut Running, place: &Rc<RefCell<Option<HostPlace>>>) -> Option<ShownMessage> {
    let place = place.borrow().clone()?;
    app.window.update(|_, cx| message_of(place.scene(), cx))
}

#[gpui::test]
fn a_page_learns_of_its_message_and_how_its_actions_ended(cx: &mut TestAppContext) {
    let world = World::new();
    let mut message = scene_on_screen("news", Value::Null);
    message["message"] = json!({
        "name": "Autumn offer",
        "display_type": "html",
        "display": { "url": "https://example.com/message" },
        "extra": { "coupon": "X1" },
    });
    world.set_messages(json!([message]));
    let place = Rc::new(RefCell::new(None));
    let options = world.options().scene_extensions(Pages(place.clone()));
    let mut app = world.launch_with(options, cx);

    app.open_screen("news");
    let message = app.until("message of the page", |app| shown(app, &place));
    assert_eq!(message.details.id, "scene-on-news");
    assert_eq!(message.details.name, "Autumn offer");
    assert_eq!(message.details.extras, Some(json!({ "coupon": "X1" })));

    let actions =
        json!({ "add_tags_action": "vip", "no_such_action": 1, "add_custom_event_action": 7 });
    let actions: Map<String, Value> = serde_json::from_value(actions).unwrap();
    let ended = message
        .session
        .run_actions_for_outcomes(&actions, &LayoutContext::default());
    let ended = app.wait_for(ended);
    let outcome = |name: &str| ended.iter().find(|(it, _)| it == name).unwrap().1.clone();
    assert_eq!(outcome("add_tags_action"), ActionOutcome::Done);
    assert_eq!(outcome("no_such_action"), ActionOutcome::Unknown);
    let event = outcome("add_custom_event_action");
    assert!(matches!(event, ActionOutcome::Failed(_)), "{event:?}");

    app.press("escape");
    app.until("end of the message", |app| {
        shown(app, &place).is_none().then_some(())
    });
}
