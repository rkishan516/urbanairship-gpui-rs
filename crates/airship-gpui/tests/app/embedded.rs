use std::time::{Duration, Instant};

use airship_gpui::{EmbeddedView, MessageDetails};
use gpui::{AppContext, TestAppContext};
use serde_json::{Value, json};

use crate::support::{App, World, scene_on_screen, way_out};

const OFFER: &str = "see_deals";

/// An offer for the place with this embedded id, which comes when the user opens `deals`.
fn offer_for(embedded_id: &str) -> Value {
    let mut offer = scene_on_screen("deals", way_out(json!({})));
    offer["message"]["display"]["layout"]["presentation"] = json!({
        "type": "embedded",
        "embedded_id": embedded_id,
        "default_placement": { "size": { "width": "100%", "height": 80 } },
    });
    offer
}

fn world() -> World {
    let world = World::new();
    world.set_messages(json!([offer_for("home_hero")]));
    world
}

/// The user opens `deals`, and the SDK has a message for the place with this embedded id.
/// GPUI stands still meanwhile, so no view has heard of it.
fn open_deals_behind_gpui(app: &App, embedded_id: &str) {
    futures::executor::block_on(app.airship.track_screen("deals")).unwrap();
    let waiting = app.airship.embedded().messages(embedded_id);
    let start = Instant::now();
    while waiting.borrow().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20), "no message");
        std::thread::sleep(Duration::from_millis(1));
        app.clock.advance(Duration::from_millis(100));
    }
}

fn name_of(message: Option<&MessageDetails>) -> Option<String> {
    message.map(|it| it.name.clone())
}

#[gpui::test]
fn an_embedded_message_takes_the_place_of_the_placeholder(cx: &mut TestAppContext) {
    let mut app = world().launch(cx);
    assert!(app.sees("nothing-new") && !app.sees(OFFER));
    app.open_screen("deals");
    app.until_seen(OFFER);
    assert!(!app.sees("nothing-new"));
    app.until_events("in_app_display", 1);

    app.click(OFFER);
    assert!(app.sees("nothing-new") && !app.sees(OFFER));
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolutions[0]["data"]["resolution"]["type"], "button_click");

    app.open_screen("home");
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.assert_no_violations();
}

#[gpui::test]
fn a_message_that_the_server_takes_back_leaves_the_page(cx: &mut TestAppContext) {
    let world = world();
    let mut app = world.launch(cx);
    app.open_screen("deals");
    app.until_seen(OFFER);
    let privacy = app.airship.privacy();
    privacy
        .disable([airship_gpui::Feature::InAppAutomation])
        .unwrap();
    app.until_seen("nothing-new");
    assert!(!app.sees(OFFER));
}

#[gpui::test]
fn a_view_made_while_a_message_waits_has_it_from_the_start(cx: &mut TestAppContext) {
    let world = World::new();
    world.set_messages(json!([offer_for("side_note")]));
    let mut app = world.launch(cx);
    open_deals_behind_gpui(&app, "side_note");
    let mut at_the_start = None;
    app.add_view(|window, cx| {
        let view = cx.new(|cx| EmbeddedView::new("side_note", window, cx));
        at_the_start = name_of(view.read(cx).message());
        view
    });
    assert_eq!(at_the_start.as_deref(), Some("deals"));
    app.until_seen(OFFER);
    app.until_events("in_app_display", 1);
}

#[gpui::test]
fn a_view_draws_what_waits_for_it_as_soon_as_it_is_asked(cx: &mut TestAppContext) {
    let mut app = world().launch(cx);
    let hero = app.page.read_with(&app.window, |page, _| page.hero.clone());
    let draw = |app: &mut App| {
        hero.update_in(&mut app.window, |hero, window, cx| {
            name_of(hero.render_now(window, cx))
        })
    };
    assert_eq!(draw(&mut app), None);
    assert!(app.sees("nothing-new"));

    open_deals_behind_gpui(&app, "home_hero");
    let before = hero.read_with(&app.window, |hero, _| name_of(hero.message()));
    assert_eq!(before, None);
    assert_eq!(draw(&mut app).as_deref(), Some("deals"));
    app.until_seen(OFFER);
    app.until_events("in_app_display", 1);

    // The message that shows is not drawn anew.
    assert_eq!(draw(&mut app).as_deref(), Some("deals"));
    app.settle();
    assert!(app.sees(OFFER));
    assert_eq!(app.server.events_of_type("in_app_display").len(), 1);
}

/// Custom views, which the app draws inside a message.
mod custom_views {
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    use airship_gpui::{
        CustomViewDelegate, Options, SceneExtensions,
        scene_view::{HostNeed, HostView},
        set_custom_view_delegate,
    };
    use gpui::{
        AnyView, App, AppContext, Context, IntoElement, Render, Styled, TestAppContext, WeakEntity,
        Window, div, prelude::*, px,
    };
    use serde_json::{Value, json};

    use super::OFFER;
    use crate::support::{World, scene_on_screen, way_out};

    const MAP: &str = "store-map";

    /// A dialog that opens on `screen`, with these custom views above the button that closes it.
    fn dialog(screen: &str, custom_views: &[(&str, Value)]) -> Value {
        let part = |height: Value, view: Value| json!({ "size": { "width": "100%", "height": height }, "view": view });
        let mut items: Vec<_> = custom_views
            .iter()
            .map(|(name, properties)| {
                let view = json!({ "type": "custom_view", "name": name, "properties": properties });
                part(json!(120), view)
            })
            .collect();
        items.push(part(json!("auto"), way_out(json!({}))));
        let view = json!({ "type": "linear_layout", "direction": "vertical", "items": items });
        scene_on_screen(screen, view)
    }

    /// A map of the stores is in the dialog that opens on the screen `stores`.
    fn world(properties: Value) -> World {
        let world = World::new();
        world.set_messages(json!([dialog("stores", &[("store_map", properties)])]));
        world
    }

    struct Map(&'static str);

    impl Render for Map {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let name = self.0;
            div().size_full().debug_selector(move || name.into())
        }
    }

    type Asked = Vec<(String, HashMap<String, String>)>;

    /// Draws the map of the stores, and remembers what it was asked for.
    struct Maps {
        selector: &'static str,
        asked: Rc<RefCell<Asked>>,
        drawn: Rc<RefCell<Vec<WeakEntity<Map>>>>,
    }

    impl Maps {
        fn new(selector: &'static str) -> Self {
            Self {
                selector,
                asked: Rc::default(),
                drawn: Rc::default(),
            }
        }
    }

    impl CustomViewDelegate for Maps {
        fn custom_view_shown(
            &self,
            name: &str,
            properties: &HashMap<String, String>,
            _: &mut Window,
            cx: &mut App,
        ) -> Option<AnyView> {
            let asked = (name.to_owned(), properties.clone());
            self.asked.borrow_mut().push(asked);
            if name != "store_map" {
                return None;
            }
            let map = cx.new(|_| Map(self.selector));
            self.drawn.borrow_mut().push(map.downgrade());
            Some(map.into())
        }
    }

    fn set_delegate(app: &mut crate::support::App, delegate: Option<Maps>) {
        let delegate = delegate.map(|it| Rc::new(it) as Rc<dyn CustomViewDelegate>);
        app.window
            .update(|_, cx| set_custom_view_delegate(delegate, cx));
    }

    #[gpui::test]
    fn a_custom_view_that_nobody_draws_is_an_empty_place(cx: &mut TestAppContext) {
        let mut app = world(json!({})).launch(cx);
        app.open_screen("stores");
        app.until_seen(OFFER);
        app.until_events("in_app_display", 1);
        assert!(!app.sees(MAP));
        app.assert_no_violations();
    }

    #[gpui::test]
    fn a_delegate_set_while_the_app_runs_draws_the_custom_view(cx: &mut TestAppContext) {
        let mut app = world(json!({ "city": "Lisbon", "zoom": "3" })).launch(cx);
        let maps = Maps::new(MAP);
        let asked = maps.asked.clone();
        set_delegate(&mut app, Some(maps));
        app.open_screen("stores");
        let map = app.until_seen(MAP);
        let panel = app.until_seen("panel");
        assert_eq!(
            (map.size.width, map.size.height),
            (panel.size.width, px(120.))
        );
        let properties = [("city", "Lisbon"), ("zoom", "3")];
        let properties = properties.map(|(key, value)| (key.to_owned(), value.to_owned()));
        let expected: Asked = vec![("store_map".into(), HashMap::from(properties))];
        assert_eq!(*asked.borrow(), expected);
    }

    #[gpui::test]
    fn a_property_that_is_no_text_comes_as_its_json(cx: &mut TestAppContext) {
        let properties = json!({ "zoom": 3, "is_open": true, "center": { "lat": 38.7 } });
        let mut app = world(properties).launch(cx);
        let maps = Maps::new(MAP);
        let asked = maps.asked.clone();
        set_delegate(&mut app, Some(maps));
        app.open_screen("stores");
        app.until_seen(MAP);
        let asked = asked.borrow();
        let (_, properties) = &asked[0];
        assert_eq!(properties["zoom"], "3");
        assert_eq!(properties["is_open"], "true");
        assert_eq!(properties["center"], r#"{"lat":38.7}"#);
    }

    #[gpui::test]
    fn the_delegate_that_was_set_last_is_the_one(cx: &mut TestAppContext) {
        let mut app = world(json!({})).launch(cx);
        let first = Maps::new(MAP);
        let asked_first = first.asked.clone();
        set_delegate(&mut app, Some(first));
        set_delegate(&mut app, Some(Maps::new("city-map")));
        app.open_screen("stores");
        app.until_seen("city-map");
        assert!(!app.sees(MAP) && asked_first.borrow().is_empty());
        app.click(OFFER);
        app.until_gone(OFFER);

        set_delegate(&mut app, None);
        app.open_screen("home");
        app.open_screen("stores");
        app.until_seen(OFFER);
        app.settle();
        assert!(!app.sees("city-map"));
    }

    #[gpui::test]
    fn a_custom_view_is_dropped_when_its_message_closes(cx: &mut TestAppContext) {
        let mut app = world(json!({})).launch(cx);
        let maps = Maps::new(MAP);
        let drawn = maps.drawn.clone();
        set_delegate(&mut app, Some(maps));
        app.open_screen("stores");
        app.until_seen(MAP);
        let map = drawn.borrow()[0].clone();
        assert!(map.upgrade().is_some());

        app.click(OFFER);
        app.until("end of the map", |_| map.upgrade().is_none().then_some(()));
        assert_eq!(drawn.borrow().len(), 1);
    }

    #[gpui::test]
    fn a_delegate_that_comes_after_the_display_misses_it(cx: &mut TestAppContext) {
        let mut app = world(json!({})).launch(cx);
        app.open_screen("stores");
        app.until_seen(OFFER);
        app.settle();
        let maps = Maps::new(MAP);
        let asked = maps.asked.clone();
        set_delegate(&mut app, Some(maps));
        app.settle();
        assert!(!app.sees(MAP) && asked.borrow().is_empty());

        app.click(OFFER);
        app.until_gone(OFFER);
        app.open_screen("home");
        app.open_screen("stores");
        app.until_seen(MAP);
    }

    /// The older way, which says before a message shows what the app can draw.
    struct ShopViews;

    impl SceneExtensions for ShopViews {
        fn provides(&self, need: HostNeed<'_>) -> bool {
            matches!(need, HostNeed::CustomView("store_map"))
        }

        fn view(&self, view: HostView, _: &mut Window, cx: &mut App) -> Option<AnyView> {
            let HostView::Custom { name, .. } = view else {
                return None;
            };
            assert_eq!(
                name, "store_map",
                "asked for a view that it does not provide"
            );
            Some(cx.new(|_| Map(MAP)).into())
        }
    }

    /// The dialog on `cards` has a custom view that [`ShopViews`] does not know. The one on
    /// `stores` has only the map.
    fn shop(
        options: impl FnOnce(Options) -> Options,
        cx: &mut TestAppContext,
    ) -> crate::support::App {
        let world = World::new();
        let views = [("store_map", json!({})), ("loyalty_card", json!({}))];
        world.set_messages(json!([
            dialog("cards", &views),
            dialog("stores", &views[..1])
        ]));
        let options = options(world.options().scene_extensions(ShopViews));
        world.launch_with(options, cx)
    }

    #[gpui::test]
    fn extensions_draw_the_custom_views_that_they_provide(cx: &mut TestAppContext) {
        let mut app = shop(|options| options, cx);
        app.open_screen("cards");
        app.until_seen(MAP);
        assert!(app.sees(OFFER));
        app.until_events("in_app_display", 1);
    }

    #[gpui::test]
    fn an_app_can_hold_back_messages_with_custom_views_it_does_not_know(cx: &mut TestAppContext) {
        let mut app = shop(Options::require_custom_views, cx);
        app.open_screen("cards");
        app.settle();
        assert!(!app.sees(OFFER) && !app.sees(MAP));

        app.open_screen("stores");
        app.until_seen(MAP);
        let displays = app.until_events("in_app_display", 1);
        assert_eq!(displays.len(), 1);
    }
}
