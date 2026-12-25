//! What a web view of the app learns about the message around it.

use std::{cell::RefCell, rc::Rc};

use airship_gpui::{
    ActionOutcome, SceneExtensions, ShownMessage,
    layout::report::LayoutContext,
    message_of, open_preference_center, over_pages,
    scene_view::{HostNeed, HostPlace, HostView},
};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, Empty, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Styled, TestAppContext, Window, deferred, div, point, px, size,
};
use serde_json::{Map, Value, json};

use crate::support::{App as Running, World, scene_on_screen, way_out};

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

type Place = Rc<RefCell<Option<HostPlace>>>;

/// An embedded page is on screen. The messages come when the user opens their screens.
fn launch_with_page(messages: Vec<Value>, cx: &mut TestAppContext) -> (Running, Place) {
    let page = json!({ "type": "web_view", "url": "https://example.com/page" });
    let mut news = scene_on_screen("news", page);
    news["message"]["display"]["layout"]["presentation"] = json!({
        "type": "embedded",
        "embedded_id": "home_hero",
        "default_placement": { "size": { "width": "100%", "height": "100%" } },
    });
    let world = World::new();
    world.set_messages([vec![news], messages].concat().into());
    let place = Place::default();
    let options = world.options().scene_extensions(Pages(place.clone()));
    let mut app = world.launch_with(options, cx);
    app.open_screen("news");
    app.until("the page", |_| shape(&place));
    assert_eq!(layers(&place), []);
    (app, place)
}

fn shape(place: &Place) -> Option<Bounds<Pixels>> {
    Some(place.borrow().as_ref()?.shape()?.bounds)
}

/// The places over the page that its scene knows nothing of.
fn layers(place: &Place) -> Vec<Bounds<Pixels>> {
    let place = place.borrow();
    let place = place.as_ref().unwrap();
    assert_eq!(place.covers(), place.layers(), "the scene covers its page");
    place.layers().iter().map(|it| it.bounds).collect()
}

fn whole_window(app: &mut Running) -> Bounds<Pixels> {
    let size = app.window.update(|window, _| window.viewport_size());
    Bounds::new(point(px(0.), px(0.)), size)
}

fn until_uncovered(app: &mut Running, place: &Place) {
    app.until("the whole page", |_| layers(place).is_empty().then_some(()));
}

#[gpui::test]
fn a_modal_message_is_above_the_page_of_an_embedded_one(cx: &mut TestAppContext) {
    let offer = scene_on_screen("deals", way_out(json!({})));
    let (mut app, page) = launch_with_page(vec![offer], cx);
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.settle();
    let panel = app.until_seen("panel");
    assert_eq!(layers(&page), [panel]);
    let shades = page.borrow().as_ref().unwrap().shades();
    let shades: Vec<_> = shades.iter().map(|it| it.patch.bounds).collect();
    assert_eq!(shades, [whole_window(&mut app)]);
    app.click("see_deals");
    until_uncovered(&mut app, &page);
    assert_eq!(page.borrow().as_ref().unwrap().shades(), []);
}

#[gpui::test]
fn a_banner_covers_only_its_place_of_a_page(cx: &mut TestAppContext) {
    let mut offer = scene_on_screen("deals", way_out(json!({})));
    offer["message"]["display"]["layout"]["presentation"] = json!({
        "type": "banner",
        "default_placement": {
            "size": { "width": "50%", "height": 100 },
            "position": { "horizontal": "center", "vertical": "top" },
            "border": { "radius": 9 },
        },
    });
    let (mut app, page) = launch_with_page(vec![offer], cx);
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.settle();
    let panel = app.until_seen("panel");
    assert_eq!(layers(&page), [panel]);
    let corners = page.borrow().as_ref().unwrap().layers()[0].corners;
    assert_eq!(corners.top_left, px(9.));
    app.click("see_deals");
    until_uncovered(&mut app, &page);
}

#[gpui::test]
fn a_notification_is_above_a_page(cx: &mut TestAppContext) {
    let (mut app, page) = launch_with_page(Vec::new(), cx);
    app.opt_in();
    app.window.simulate_resize(size(px(500.), px(260.)));
    app.show(crate::notifications::lasting("flight"));
    let card = app.until_seen("airship-notification");
    assert_eq!(layers(&page), [card]);
    app.click("airship-notification-dismiss");
    until_uncovered(&mut app, &page);
}

#[gpui::test]
fn the_preference_center_is_above_a_page(cx: &mut TestAppContext) {
    let (mut app, page) = launch_with_page(Vec::new(), cx);
    app.window
        .update(|_, cx| open_preference_center("tidewater_preferences", cx))
        .unwrap();
    app.settle();
    assert_eq!(layers(&page), [whole_window(&mut app)]);
    app.press("escape");
    until_uncovered(&mut app, &page);
}

/// A menu of the app, open or not.
struct Menu {
    is_open: bool,
}

impl Menu {
    fn turn(&mut self, cx: &mut Context<Self>) {
        self.is_open = !self.is_open;
        cx.notify();
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let list = div()
            .debug_selector(|| "menu".into())
            .absolute()
            .top(px(-90.))
            .left(px(10.))
            .w(px(80.))
            .h(px(50.))
            .rounded(px(6.));
        div().children(self.is_open.then(|| deferred(over_pages("menu", list))))
    }
}

#[gpui::test]
fn the_app_names_its_own_layers_over_a_page(cx: &mut TestAppContext) {
    let (mut app, page) = launch_with_page(Vec::new(), cx);
    let menu = app.add_view(|_, cx| cx.new(|_| Menu { is_open: true }));
    let list = app.until_seen("menu");
    assert_eq!(layers(&page), [list]);
    menu.update(&mut app.window, |menu, cx| menu.turn(cx));
    until_uncovered(&mut app, &page);
}
