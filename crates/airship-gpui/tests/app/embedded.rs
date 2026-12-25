use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use airship_gpui::{EmbeddedView, MessageDetails};
use gpui::{
    AppContext, Bounds, Context, Entity, Focusable, IntoElement, ParentElement, Pixels, Render,
    Styled, TestAppContext, Window, div, prelude::*, px, size,
};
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

fn sized(mut offer: Value, size: Value) -> Value {
    offer["message"]["display"]["layout"]["presentation"]["default_placement"]["size"] = size;
    offer
}

fn world_of(messages: impl IntoIterator<Item = Value>) -> World {
    let world = World::new();
    world.set_messages(messages.into_iter().collect());
    world
}

fn world() -> World {
    world_of([offer_for("home_hero")])
}

/// The user opens `deals`, and the SDK has this many messages for the place with this embedded
/// id. GPUI stands still meanwhile, so no view has heard of them.
fn open_deals_behind_gpui(app: &App, embedded_id: &str, count: usize) {
    futures::executor::block_on(app.airship.track_screen("deals")).unwrap();
    let waiting = app.airship.embedded().messages(embedded_id);
    let start = Instant::now();
    while waiting.borrow().len() < count {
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
    assert_eq!(
        resolutions[0]["data"]["resolution"]["type"],
        "user_dismissed"
    );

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
    open_deals_behind_gpui(&app, "side_note", 1);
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
fn a_view_with_a_message_that_waits_does_not_draw_its_placeholder(cx: &mut TestAppContext) {
    let world = World::new();
    world.set_messages(json!([offer_for("side_note")]));
    let mut app = world.launch(cx);
    open_deals_behind_gpui(&app, "side_note", 1);
    let drawn = Rc::new(Cell::new(0));
    let count = drawn.clone();
    app.add_view(move |window, cx| {
        cx.new(|cx| {
            EmbeddedView::new("side_note", window, cx).placeholder(move |_, _| {
                count.set(count.get() + 1);
                div().child("No notes")
            })
        })
    });
    app.until_seen(OFFER);
    assert_eq!(drawn.get(), 0);

    app.click(OFFER);
    app.until("placeholder", |_| (drawn.get() > 0).then_some(()));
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

    open_deals_behind_gpui(&app, "home_hero", 1);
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
        app.until_it_can_show_again();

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
        app.until_it_can_show_again();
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

/// How high the page makes its place for `home_hero`.
const ROOM: Pixels = px(220.);

#[gpui::test]
fn a_message_takes_its_share_of_the_place(cx: &mut TestAppContext) {
    let half = json!({ "width": "50%", "height": "50%" });
    let mut app = world_of([sized(offer_for("home_hero"), half)]).launch(cx);
    let place = app.until_seen("nothing-new");
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    let panel = app.until_seen("panel");
    assert_eq!(panel.size, size(place.size.width / 2., ROOM / 2.));
}

/// A place for the messages with the id `side_note`, and a line of the app right below it.
struct Shelf(Entity<EmbeddedView>);

impl Render for Shelf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let line = div().h(px(10.)).debug_selector(|| "line-below".into());
        div()
            .debug_selector(|| "shelf".into())
            .child(self.0.clone())
            .child(line)
    }
}

fn add_shelf(app: &mut App) {
    app.add_view(|window, cx| {
        let place = cx.new(|cx| EmbeddedView::new("side_note", window, cx));
        cx.new(|_| Shelf(place))
    });
}

/// How far below the top of the shelf the app's line is, which is the height of the place.
fn height_of_the_place(app: &mut App) -> Pixels {
    app.settle();
    app.until_seen("line-below").top() - app.until_seen("shelf").top()
}

#[gpui::test]
fn a_place_is_as_high_as_the_message_that_brings_its_height(cx: &mut TestAppContext) {
    let own = json!({ "width": 300, "height": 120 });
    let mut app = world_of([sized(offer_for("side_note"), own)]).launch(cx);
    add_shelf(&mut app);
    assert_eq!(height_of_the_place(&mut app), px(0.));

    app.open_screen("deals");
    app.until_seen(OFFER);
    assert_eq!(height_of_the_place(&mut app), px(120.));
    let (panel, shelf) = (app.until_seen("panel"), app.until_seen("shelf"));
    assert_eq!(panel.size, size(px(300.), px(120.)));
    assert_eq!(panel.top(), shelf.top());

    app.click(OFFER);
    app.until_gone(OFFER);
    assert_eq!(height_of_the_place(&mut app), px(0.));
}

#[gpui::test]
fn a_place_is_as_high_as_the_content_of_a_message_without_a_height(cx: &mut TestAppContext) {
    let hugging = json!({ "width": "100%", "height": "auto" });
    let mut app = world_of([sized(offer_for("side_note"), hugging)]).launch(cx);
    add_shelf(&mut app);
    app.open_screen("deals");
    app.until_seen(OFFER);
    let height = height_of_the_place(&mut app);
    assert!(height > px(0.));
    assert_eq!(height, app.until_seen("panel").size.height);
    assert_eq!(height, app.until_seen(OFFER).size.height);
}

/// A place of 240 points with a spacer above and below its view, as the doc of `EmbeddedView`
/// advises.
struct HighPlace(Entity<EmbeddedView>);

impl Render for HighPlace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "place".into())
            .h(px(240.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(div().flex_1())
            .child(self.0.clone())
            .child(div().flex_1())
    }
}

fn in_a_higher_place(cx: &mut TestAppContext, height: Value) -> [Bounds<Pixels>; 2] {
    let own = json!({ "width": 300, "height": height });
    let mut app = world_of([sized(offer_for("side_note"), own)]).launch(cx);
    app.add_view(|window, cx| {
        let view = cx.new(|cx| EmbeddedView::new("side_note", window, cx));
        cx.new(|_| HighPlace(view))
    });
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    [app.until_seen("panel"), app.until_seen("place")]
}

fn is_in_the_middle(cx: &mut TestAppContext, height: Value, points: f32) {
    let [panel, place] = in_a_higher_place(cx, height);
    assert_eq!(panel.size, size(px(300.), px(points)));
    assert_eq!(panel.center(), place.center());
}

#[gpui::test]
fn a_message_with_its_own_height_can_be_in_the_middle_of_a_higher_place(cx: &mut TestAppContext) {
    is_in_the_middle(cx, json!(80), 80.);
}

#[gpui::test]
fn a_message_with_a_share_of_the_height_is_in_the_middle_of_its_place(cx: &mut TestAppContext) {
    is_in_the_middle(cx, json!("50%"), 120.);
}

/// A message for `home_hero` that comes on `screen`, with a button of its name that closes it.
fn note(name: &'static str, screen: &str, priority: i64) -> Value {
    let button = json!({
        "type": "label_button",
        "identifier": name,
        "button_click": ["dismiss"],
        "label": { "type": "label", "text": name, "text_appearance": { "font_size": 16 } },
    });
    let mut note = sized(
        offer_for("home_hero"),
        json!({ "width": "100%", "height": 80 }),
    );
    note["id"] = json!(name);
    note["priority"] = json!(priority);
    note["triggers"][0]["predicate"]["value"]["equals"] = json!(screen);
    note["message"]["name"] = json!(name);
    note["message"]["display"]["layout"]["view"] = button;
    note
}

/// The messages that the server has the first `count` events of this type for, oldest first.
fn reported(app: &mut App, kind: &str, count: usize) -> Vec<String> {
    let events = app.until_events(kind, count);
    let ids = events.iter().map(|it| &it["data"]["id"]["message_id"]);
    ids.map(|it| it.as_str().unwrap().to_owned()).collect()
}

/// The names of the messages that the SDK offers for `home_hero`, the first to show first.
fn waiting(app: &App) -> Vec<String> {
    let waiting = app.airship.embedded().messages("home_hero");
    let waiting = waiting.borrow();
    let names = waiting.iter().map(|it| it.message.details.name.clone());
    names.collect()
}

#[gpui::test]
fn the_most_important_of_the_messages_that_wait_shows_first(cx: &mut TestAppContext) {
    let notes = [note("later", "deals", 2), note("sooner", "deals", 1)];
    let mut app = world_of(notes).launch(cx);
    // Both wait before the view hears of either.
    open_deals_behind_gpui(&app, "home_hero", 2);
    assert_eq!(waiting(&app), ["sooner", "later"]);

    app.until_seen("sooner");
    app.settle();
    assert!(!app.sees("later"));
    app.click("sooner");
    app.until_seen("later");
    assert!(!app.sees("sooner"));
    app.click("later");
    app.until_seen("nothing-new");
    assert_eq!(reported(&mut app, "in_app_display", 2), ["sooner", "later"]);
    assert_eq!(
        reported(&mut app, "in_app_resolution", 2),
        ["sooner", "later"]
    );
}

#[gpui::test]
fn a_message_that_shows_stays_when_a_more_important_one_comes(cx: &mut TestAppContext) {
    let notes = [note("first", "deals", 5), note("urgent", "news", 1)];
    let mut app = world_of(notes).launch(cx);
    app.open_screen("deals");
    app.until_seen("first");
    app.until_events("in_app_display", 1);

    app.open_screen("news");
    app.until("second message", |app| {
        (waiting(app).len() == 2).then_some(())
    });
    assert_eq!(waiting(&app), ["first", "urgent"]);
    app.settle();
    assert!(app.sees("first") && !app.sees("urgent"));
    assert_eq!(app.server.events_of_type("in_app_display").len(), 1);

    app.click("first");
    app.until_seen("urgent");
    assert_eq!(reported(&mut app, "in_app_display", 2), ["first", "urgent"]);
}

#[gpui::test]
fn an_embedded_message_leaves_the_keyboard_to_the_app(cx: &mut TestAppContext) {
    let mut app = world().launch(cx);
    let page = app.page.clone();
    let app_has_keyboard = |app: &mut App| {
        let page = page.clone();
        app.window
            .update(|window, cx| page.focus_handle(cx).is_focused(window))
    };
    assert!(app_has_keyboard(&mut app));
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    assert!(app_has_keyboard(&mut app));
}

/// Several views with the same embedded id in one window.
mod sharing {
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    use airship_gpui::{
        CustomViewDelegate, EmbeddedPlace, EmbeddedSelectors, EmbeddedView,
        set_custom_view_delegate,
    };
    use gpui::{
        AnyView, AppContext, Canvas, Context, Div, Entity, IntoElement, ParentElement, Render,
        Styled, TestAppContext, Window, canvas, div, prelude::FluentBuilder, px,
    };
    use serde_json::{Value, json};

    use super::{OFFER, name_of, offer_for, open_deals_behind_gpui, world_of};
    use crate::{
        places::{Folder, Tab, story},
        support::{App, way_out},
    };

    /// What a page painted in one frame.
    #[derive(Debug, Clone, Default, PartialEq)]
    struct Frame {
        /// The columns with the message.
        messages: Vec<usize>,
        placeholders: usize,
    }

    /// Puts the content into the left column, 0, or into the right one, 1.
    fn column(nth: usize, content: impl IntoElement) -> Div {
        div()
            .w(px(100.))
            .when(nth == 1, |column| column.left(px(100.)))
            .child(content)
    }

    /// The frames of a page. The bounds of an element tell only of the last one.
    #[derive(Clone, Default)]
    struct Film(Rc<RefCell<Vec<Frame>>>);

    impl Film {
        fn on_paint(&self, act: impl FnOnce(&mut Vec<Frame>, usize) + 'static) -> Canvas<()> {
            let frames = self.0.clone();
            canvas(
                |_, _, _| {},
                move |bounds, (), _, _| {
                    let column = usize::from(bounds.left() >= px(100.));
                    act(&mut frames.borrow_mut(), column);
                },
            )
        }

        /// The first element of the page.
        fn new_frame(&self) -> Canvas<()> {
            self.on_paint(|frames, _| frames.push(Frame::default()))
        }

        fn message(&self) -> Canvas<()> {
            self.on_paint(|frames, column| frames.last_mut().unwrap().messages.push(column))
        }

        fn placeholder(&self) -> Canvas<()> {
            self.on_paint(|frames, _| frames.last_mut().unwrap().placeholders += 1)
        }

        /// The frames since the last call.
        fn take(&self) -> Vec<Frame> {
            self.0.take()
        }
    }

    /// The custom view in the message.
    struct Picture(Film);

    impl Render for Picture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0.message()
        }
    }

    impl CustomViewDelegate for Film {
        fn custom_view_shown(
            &self,
            _: &str,
            _: &HashMap<String, String>,
            _: &mut Window,
            cx: &mut gpui::App,
        ) -> Option<AnyView> {
            Some(cx.new(|_| Picture(self.clone())).into())
        }
    }

    /// An app with a message for `side_note`, which comes when the user opens `deals`.
    fn launch(film: &Film, cx: &mut TestAppContext) -> App {
        let half =
            |view: Value| json!({ "size": { "width": "100%", "height": "50%" }, "view": view });
        let picture = json!({ "type": "custom_view", "name": "picture" });
        let mut note = offer_for("side_note");
        note["message"]["display"]["layout"]["view"] = json!({
            "type": "linear_layout",
            "direction": "vertical",
            "items": [half(picture), half(way_out(json!({})))],
        });
        let mut app = world_of([note]).launch(cx);
        let delegate = Rc::new(film.clone());
        app.window
            .update(|_, cx| set_custom_view_delegate(Some(delegate), cx));
        app
    }

    /// The user opens `deals`, and the message shows on the page of this film.
    fn open_deals(app: &mut App, film: &Film) {
        app.open_screen("deals");
        app.until_seen(OFFER);
        app.until_events("in_app_display", 1);
        film.take();
    }

    fn side_note(window: &mut Window, cx: &mut gpui::App) -> Entity<EmbeddedView> {
        cx.new(|cx| EmbeddedView::new("side_note", window, cx))
    }

    /// A page with two tabs. Each has a view of its own for the message, and the app keeps both.
    struct Tabs {
        views: [Entity<EmbeddedView>; 2],
        /// In the order of the page.
        open: Vec<usize>,
        /// How the app draws a tab that is not open.
        closed: Tab,
        film: Film,
    }

    impl Render for Tabs {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let view = |tab: usize| column(tab, self.views[tab].clone());
            let hidden =
                (0..2).filter(|tab| self.closed == Tab::Hidden && !self.open.contains(tab));
            div()
                .child(self.film.new_frame())
                .children(self.open.iter().copied().map(view))
                .child(div().hidden().children(hidden.map(view)))
        }
    }

    fn add_tabs(app: &mut App, closed: Tab, film: &Film) -> Entity<Tabs> {
        app.add_view(|window, cx| {
            let mut view = || {
                let film = film.clone();
                cx.new(|cx| {
                    EmbeddedView::new("side_note", window, cx)
                        .placeholder(move |_, _| film.placeholder())
                })
            };
            let views = [view(), view()];
            cx.new(|_| Tabs {
                views,
                open: vec![0],
                closed,
                film: film.clone(),
            })
        })
    }

    /// Opens these tabs and closes the others. Returns the frames that this takes.
    fn turn(app: &mut App, tabs: &Entity<Tabs>, open: &[usize]) -> Vec<Frame> {
        let film = tabs.update(&mut app.window, |tabs, cx| {
            tabs.open = open.to_vec();
            cx.notify();
            tabs.film.clone()
        });
        app.finish();
        film.take()
    }

    /// Every open tab shows its copy. A tab that opens again shows it at once.
    fn each_open_tab_shows_the_message(closed: Tab, cx: &mut TestAppContext) {
        let film = Film::default();
        let mut app = launch(&film, cx);
        let tabs = add_tabs(&mut app, closed, &film);
        open_deals(&mut app, &film);
        assert_eq!(turn(&mut app, &tabs, &[1]).last().unwrap().messages, [1]);
        for open in [&[0][..], &[1], &[], &[1], &[], &[0, 1], &[0], &[1, 0]] {
            let frame = Frame {
                messages: open.to_vec(),
                placeholders: 0,
            };
            let frames = turn(&mut app, &tabs, open);
            assert_eq!(frames, vec![frame; frames.len().max(1)]);
        }
        app.until_events("in_app_display", 2);
        app.click(OFFER);
        app.until_events("in_app_resolution", 1);
        app.finish();
        let closed = Frame {
            messages: Vec::new(),
            placeholders: 2,
        };
        assert_eq!(film.take().last(), Some(&closed));
        app.settle();
        assert_eq!(app.count("in_app_display"), 2);
        assert_eq!(app.count("in_app_resolution"), 1);
    }

    #[gpui::test]
    fn each_open_tab_shows_the_message_while_the_app_leaves_the_others_out(
        cx: &mut TestAppContext,
    ) {
        each_open_tab_shows_the_message(Tab::Left, cx);
    }

    #[gpui::test]
    fn each_open_tab_shows_the_message_while_the_app_hides_the_others(cx: &mut TestAppContext) {
        each_open_tab_shows_the_message(Tab::Hidden, cx);
    }

    /// A page with the places `shelf` and `ledge`.
    struct Shelves(Film);

    impl Render for Shelves {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let place = |name| {
                let film = self.0.clone();
                EmbeddedPlace::new(name).placeholder(move |_, _| film.placeholder())
            };
            div()
                .child(self.0.new_frame())
                .child(column(0, place("shelf")))
                .child(column(1, place("ledge")))
        }
    }

    #[gpui::test]
    fn a_message_in_another_place_is_another_display(cx: &mut TestAppContext) {
        let film = Film::default();
        let mut app = launch(&film, cx);
        let put_it_on = |app: &mut App, place: &'static str| {
            app.window
                .update(|_, cx| EmbeddedSelectors::set_all([(place, "side_note")], cx));
            app.finish();
        };
        put_it_on(&mut app, "shelf");
        app.add_view(|_, cx| cx.new(|_| Shelves(film.clone())));
        open_deals(&mut app, &film);

        put_it_on(&mut app, "ledge");
        // The placeholder is that of the shelf, which has no id any more.
        let frames = film.take();
        assert!(frames.iter().all(|frame| frame.placeholders == 1));
        assert_eq!(frames.last().unwrap().messages, [1]);
        app.until_events("in_app_display", 2);
        app.settle();
        assert_eq!(app.count("in_app_display"), 2);
    }

    #[gpui::test]
    fn a_message_that_waits_is_in_a_second_view_from_the_start(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        let _first = app.window.update(side_note);
        open_deals_behind_gpui(&app, "side_note", 1);
        let at_the_start = app
            .window
            .update(|window, cx| name_of(side_note(window, cx).read(cx).message()));
        assert_eq!(at_the_start.as_deref(), Some("deals"));
    }

    #[gpui::test]
    fn a_message_is_in_all_views_whether_the_app_draws_them_or_not(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        let first = app.add_view(side_note);
        app.open_screen("deals");
        app.until_seen(OFFER);
        app.until_events("in_app_display", 1);
        app.leave_page();
        app.finish();

        let second = app.window.update(side_note);
        for view in [&first, &second] {
            let name = view.read_with(&app.window, |view, _| name_of(view.message()));
            assert_eq!(name.as_deref(), Some("deals"));
            let name = view.update_in(&mut app.window, |view, window, cx| {
                name_of(view.render_now(window, cx))
            });
            assert_eq!(name.as_deref(), Some("deals"));
        }

        app.add_view(|_, _| second.clone());
        assert!(app.sees(OFFER));
        let names = [&first, &second]
            .map(|view| view.read_with(&app.window, |view, _| name_of(view.message())));
        assert_eq!(names, [Some("deals".into()), Some("deals".into())]);
        app.until_events("in_app_display", 2);
    }

    struct Shelf;

    impl Render for Shelf {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            EmbeddedPlace::new("shelf")
        }
    }

    #[gpui::test]
    fn a_message_that_a_hidden_place_found_shows_on_the_page(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        app.window
            .update(|_, cx| EmbeddedSelectors::set("shelf", "side_note", cx));
        app.add_view(side_note);
        open_deals_behind_gpui(&app, "side_note", 1);
        app.add_folder(Tab::Hidden, |_, _| Shelf);
        app.finish();
        assert!(app.sees(OFFER));
    }

    /// A message of two pages. The first has the button `next`, and the second closes it.
    fn two_pages(name: &'static str) -> Value {
        let next = json!({
            "type": "label_button",
            "identifier": NEXT,
            "button_click": ["pager_next"],
            "label": {
                "type": "label", "text": "Next", "text_appearance": { "font_size": 16 },
            },
        });
        let mut message = offer_for("side_note");
        message["id"] = json!(name);
        message["product_id"] = json!("in_app_message");
        message["message"]["name"] = json!(name);
        message["message"]["display"]["layout"]["view"] = json!({
            "type": "pager_controller",
            "identifier": "tour",
            "view": { "type": "pager", "items": [
                { "identifier": "one", "view": next },
                { "identifier": "two", "view": way_out(json!({})) },
            ] },
        });
        message
    }

    const NEXT: &str = "next";

    fn reported(events: &[Value], path: &str) -> Value {
        events
            .iter()
            .map(|it| it["data"].pointer(path).cloned())
            .collect()
    }

    #[gpui::test]
    fn views_with_one_id_show_a_copy_each_of_one_message(cx: &mut TestAppContext) {
        let mut app = world_of([two_pages("tour")]).launch(cx);
        let views = [(); 2].map(|()| app.add_view(side_note));
        app.open_screen("deals");
        let shown = app.until_events("in_app_display", 2);
        let is_first = "/context/display/is_first_display";
        assert_eq!(reported(&shown, is_first), json!([true, false]));
        let pages = app.until_events("in_app_page_view", 2);
        assert_eq!(reported(&pages, "/viewed_count"), json!([1, 2]));

        app.click(NEXT);
        app.settle();
        assert!(app.sees(OFFER) && app.sees(NEXT), "each has its own page");
        app.until_events("in_app_pager_completed", 1);

        app.click(OFFER);
        app.until_gone(NEXT);
        assert!(!app.sees(OFFER));
        for view in &views {
            assert!(view.read_with(&app.window, |view, _| view.message().is_none()));
        }
        let summaries = app.until_events("in_app_pager_summary", 1);
        let seen = &summaries[0]["data"]["viewed_pages"];
        let seen: Vec<_> = (seen.as_array().unwrap().iter())
            .map(|page| &page["page_identifier"])
            .collect();
        assert_eq!(seen, ["one", "one", "two"]);
        app.until("metered usage", |app| app.server.metered_usage().pop());
        app.settle();
        for (kind, count) in [
            ("in_app_display", 2),
            ("in_app_pager_completed", 1),
            ("in_app_resolution", 1),
            ("in_app_pager_summary", 1),
        ] {
            assert_eq!(app.count(kind), count, "{kind}");
        }
        assert_eq!(app.server.metered_usage().len(), 1);
        app.assert_no_violations();
    }

    #[gpui::test]
    fn closing_a_message_in_one_window_closes_it_in_all(cx: &mut TestAppContext) {
        let mut app = world_of([two_pages("first"), two_pages("second")]).launch(cx);
        let here = app.add_view(side_note);
        let (there, other) = cx.add_window_view(|window, cx| Folder {
            content: side_note(window, cx),
            tab: Tab::Open,
        });
        let there = there.read_with(other, |folder, _| folder.content.clone());
        app.open_screen("deals");
        app.until_events("in_app_display", 2);
        let names = |app: &App| {
            [&here, &there].map(|view| view.read_with(&app.window, |it, _| name_of(it.message())))
        };
        let [first, same] = names(&app);
        assert!(first.is_some() && first == same);

        app.click(NEXT);
        app.finish();
        app.click(OFFER);
        app.finish();
        let [second, same] = names(&app);
        assert!(second.is_some() && second == same && second != first);
        let shown = app.until_events("in_app_display", 4);
        let is_first = "/context/display/is_first_display";
        assert_eq!(
            reported(&shown, is_first),
            json!([true, false, true, false])
        );
        app.settle();
        assert_eq!(app.count("in_app_resolution"), 1);
    }

    #[gpui::test]
    fn a_message_goes_on_when_the_window_of_one_copy_closes(cx: &mut TestAppContext) {
        let mut offer = offer_for("side_note");
        offer["message"]["display"]["layout"]["view"] = story();
        let mut app = world_of([offer]).launch(cx);
        let (_, other) = cx.add_window_view(|window, cx| Folder {
            content: side_note(window, cx),
            tab: Tab::Open,
        });
        app.add_view(side_note);
        app.open_screen("deals");
        app.until_events("in_app_display", 2);

        other.update(|window, _| window.remove_window());
        app.finish();
        assert!(app.sees(OFFER));
        app.settle();
        assert_eq!(app.count("in_app_resolution"), 0);
        app.wait(12);
        app.until_events("in_app_resolution", 1);
        assert_eq!(app.count("in_app_display"), 2);
    }

    #[gpui::test]
    fn a_new_view_starts_anew_and_goes_on_with_the_history(cx: &mut TestAppContext) {
        let mut app = world_of([two_pages("tour")]).launch(cx);
        app.add_view(side_note);
        app.open_screen("deals");
        app.until_seen(NEXT);
        app.click(NEXT);
        app.until_seen(OFFER);
        app.until_events("in_app_pager_completed", 1);

        app.leave_page();
        app.finish();
        app.add_view(side_note);
        app.until_seen(NEXT);
        let views = app.until_events("in_app_page_view", 3);
        assert_eq!(
            reported(&views, "/page_identifier"),
            json!(["one", "two", "one"])
        );
        assert_eq!(reported(&views, "/viewed_count"), json!([1, 1, 2]));
        assert_eq!(reported(&views, "/completed"), json!([false, true, true]));
        let shown = app.until_events("in_app_display", 2);
        let context = |key| reported(&shown, &format!("/context/display/{key}"));
        assert_eq!(context("is_first_display"), json!([true, false]));
        let sessions = context("trigger_session_id");
        assert_eq!(sessions[0], sessions[1]);

        app.click(NEXT);
        app.until_seen(OFFER);
        app.click(OFFER);
        let summaries = app.until_events("in_app_pager_summary", 1);
        let seen = &summaries[0]["data"]["viewed_pages"];
        assert_eq!(seen.as_array().unwrap().len(), 4);
        assert_eq!(app.count("in_app_pager_completed"), 1);
        assert_eq!(app.count("in_app_resolution"), 1);
    }
}

/// Places that show the messages of the embedded id that their name is set to.
mod selectors {
    use std::{cell::RefCell, rc::Rc};

    use airship_gpui::{EmbeddedPlace, EmbeddedSelectors};
    use gpui::{
        AppContext, Context, IntoElement, ParentElement, Pixels, Render, Styled, TestAppContext,
        Window, canvas, div, prelude::*, px, size, uniform_list,
    };
    use serde_json::{Value, json};

    use super::{OFFER, note, offer_for, open_deals_behind_gpui, sized, world_of};
    use crate::support::{App, open_page};

    fn empty(selector: &'static str) -> impl IntoElement {
        div().h(px(10.)).debug_selector(move || selector.into())
    }

    /// A part of the app's page with the places `shelf` and `ledge`.
    struct Board;

    impl Render for Board {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(EmbeddedPlace::new("shelf").placeholder(|_, _| empty("empty-shelf")))
                .child(EmbeddedPlace::new("ledge").placeholder(|_, _| empty("empty-ledge")))
        }
    }

    fn add_board(app: &mut App) {
        app.add_view(|_, cx| cx.new(|_| Board));
    }

    fn set(app: &mut App, selector: &'static str, embedded_id: &'static str) {
        app.window
            .update(|_, cx| EmbeddedSelectors::set(selector, embedded_id, cx));
    }

    /// A message for the place with this embedded id, with a button of its name that closes it.
    fn note_for(embedded_id: &str, name: &'static str) -> Value {
        let mut note = note(name, "deals", 1);
        note["message"]["display"]["layout"]["presentation"]["embedded_id"] = json!(embedded_id);
        note
    }

    #[gpui::test]
    fn a_place_shows_the_messages_of_the_id_that_its_name_is_set_to(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        add_board(&mut app);
        assert!(app.sees("empty-shelf") && app.sees("empty-ledge"));
        set(&mut app, "shelf", "side_note");
        app.open_screen("deals");
        app.until_seen(OFFER);
        assert!(!app.sees("empty-shelf") && app.sees("empty-ledge"));
        app.until_events("in_app_display", 1);

        app.click(OFFER);
        app.until_seen("empty-shelf");
        let resolutions = app.until_events("in_app_resolution", 1);
        assert_eq!(
            resolutions[0]["data"]["resolution"]["type"],
            "user_dismissed"
        );
        app.assert_no_violations();
    }

    #[gpui::test]
    fn a_place_that_the_app_draws_later_has_the_message_that_waits(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        set(&mut app, "shelf", "side_note");
        open_deals_behind_gpui(&app, "side_note", 1);
        add_board(&mut app);
        app.until_seen(OFFER);
        app.until_events("in_app_display", 1);
    }

    #[gpui::test]
    fn a_name_that_is_set_while_a_message_waits_shows_it(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        add_board(&mut app);
        open_deals_behind_gpui(&app, "side_note", 1);
        app.settle();
        assert!(app.sees("empty-shelf") && !app.sees(OFFER));
        set(&mut app, "shelf", "side_note");
        app.until_seen(OFFER);
    }

    #[gpui::test]
    fn setting_a_name_draws_its_place_again(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        add_board(&mut app);
        open_deals_behind_gpui(&app, "side_note", 1);
        app.settle();
        set(&mut app, "shelf", "side_note");
        app.finish();
        assert!(app.sees(OFFER) && !app.sees("empty-shelf"));
    }

    #[gpui::test]
    fn removing_a_name_draws_its_place_again(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        add_board(&mut app);
        set(&mut app, "shelf", "side_note");
        app.open_screen("deals");
        app.until_seen(OFFER);
        app.settle();
        app.window
            .update(|_, cx| EmbeddedSelectors::remove("shelf", cx));
        app.finish();
        assert!(app.sees("empty-shelf") && !app.sees(OFFER));
    }

    #[gpui::test]
    fn a_name_that_is_set_to_another_id_shows_the_messages_of_that_one(cx: &mut TestAppContext) {
        let notes = [
            note_for("side_note", "first"),
            note_for("other_note", "second"),
        ];
        let mut app = world_of(notes).launch(cx);
        add_board(&mut app);
        set(&mut app, "shelf", "side_note");
        app.open_screen("deals");
        app.until_seen("first");
        app.settle();
        assert!(!app.sees("second"));

        set(&mut app, "shelf", "other_note");
        app.until_seen("second");
        assert!(!app.sees("first"));

        // Nobody closed the first message, so it comes back with its id.
        set(&mut app, "shelf", "side_note");
        app.until_seen("first");
        assert!(!app.sees("second"));
    }

    #[gpui::test]
    fn a_name_that_is_removed_leaves_its_place_empty(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        add_board(&mut app);
        set(&mut app, "shelf", "side_note");
        app.open_screen("deals");
        app.until_seen(OFFER);

        app.window
            .update(|_, cx| EmbeddedSelectors::remove("shelf", cx));
        app.until_seen("empty-shelf");
        assert!(!app.sees(OFFER));

        // The message was not closed, and shows wherever its id is next.
        set(&mut app, "ledge", "side_note");
        app.until_seen(OFFER);
        assert!(app.sees("empty-shelf") && !app.sees("empty-ledge"));
    }

    #[gpui::test]
    fn all_names_can_be_replaced_or_removed_at_once(cx: &mut TestAppContext) {
        let notes = [
            note_for("side_note", "first"),
            note_for("other_note", "second"),
        ];
        let mut app = world_of(notes).launch(cx);
        add_board(&mut app);
        app.window
            .update(|_, cx| EmbeddedSelectors::set_all([("shelf", "side_note")], cx));
        app.open_screen("deals");
        app.until_seen("first");
        app.settle();
        assert!(app.sees("empty-ledge") && !app.sees("second"));

        app.window
            .update(|_, cx| EmbeddedSelectors::set_all([("ledge", "other_note")], cx));
        app.until_seen("second");
        app.until_seen("empty-shelf");
        assert!(!app.sees("first") && !app.sees("empty-ledge"));

        app.window.update(|_, cx| EmbeddedSelectors::remove_all(cx));
        app.until_seen("empty-ledge");
        assert!(app.sees("empty-shelf") && !app.sees("second"));
    }

    #[gpui::test]
    fn the_names_can_come_with_the_options(cx: &mut TestAppContext) {
        let world = world_of([offer_for("side_note")]);
        let options = world.options().embedded_selectors([("shelf", "side_note")]);
        let mut app = world.launch_with(options, cx);
        add_board(&mut app);
        app.open_screen("deals");
        app.until_seen(OFFER);
        assert!(app.sees("empty-ledge"));
    }

    #[gpui::test]
    fn the_options_add_to_the_names_that_were_set_before(cx: &mut TestAppContext) {
        let notes = [
            note_for("side_note", "first"),
            note_for("other_note", "second"),
        ];
        let world = world_of(notes);
        cx.update(|cx| EmbeddedSelectors::set("ledge", "other_note", cx));
        let options = world.options().embedded_selectors([("shelf", "side_note")]);
        let mut app = world.launch_with(options, cx);
        add_board(&mut app);
        app.open_screen("deals");
        app.until_seen("first");
        app.until_seen("second");
    }

    /// A part of the page that is 100 high, with the place `nook` in it.
    struct Nook;

    impl Render for Nook {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .h(px(100.))
                .debug_selector(|| "nook".into())
                .child(EmbeddedPlace::new("nook"))
        }
    }

    #[gpui::test]
    fn a_message_in_a_place_takes_its_share_of_what_is_around_the_place(cx: &mut TestAppContext) {
        let half = json!({ "width": "50%", "height": "50%" });
        let mut app = world_of([sized(offer_for("side_note"), half)]).launch(cx);
        app.add_view(|_, cx| cx.new(|_| Nook));
        set(&mut app, "nook", "side_note");
        app.open_screen("deals");
        app.until_seen(OFFER);
        app.settle();
        let (nook, panel) = (app.until_seen("nook"), app.until_seen("panel"));
        assert_eq!(panel.size, size(nook.size.width / 2., px(50.)));
    }

    /// A part of the page that draws the place `shelf` twice.
    struct Pair;

    impl Render for Pair {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().children(["empty-first", "empty-second"].map(|selector| {
                EmbeddedPlace::new("shelf").placeholder(move |_, _| empty(selector))
            }))
        }
    }

    #[gpui::test]
    fn places_with_one_name_show_a_copy_each(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        app.add_view(|_, cx| cx.new(|_| Pair));
        set(&mut app, "shelf", "side_note");
        app.open_screen("deals");
        app.until_seen(OFFER);
        app.until_events("in_app_display", 2);
        assert!(!app.sees("empty-first") && !app.sees("empty-second"));

        app.click(OFFER);
        app.until_events("in_app_resolution", 1);
        app.until_seen("empty-first");
        assert!(app.sees("empty-second"));
        assert_eq!(app.count("in_app_display"), 2);
    }

    /// A list whose rows are as high as the first one, which has the place `shelf`. It keeps
    /// where the second row was in each frame.
    struct Rows(Rc<RefCell<Vec<Pixels>>>);

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let tops = self.0.clone();
            let second_row = move || {
                let tops = tops.clone();
                canvas(
                    |_, _, _| {},
                    move |bounds, (), _, _| tops.borrow_mut().push(bounds.top()),
                )
            };
            let first_row = || EmbeddedPlace::new("shelf").placeholder(|_, _| empty("empty-shelf"));
            uniform_list("rows", 2, move |rows, _, _| {
                rows.map(|row| match row {
                    0 => first_row().into_any_element(),
                    _ => second_row().into_any_element(),
                })
                .collect()
            })
            .h(px(200.))
        }
    }

    #[gpui::test]
    fn a_list_can_measure_its_rows_by_a_place(cx: &mut TestAppContext) {
        let mut app = world_of([offer_for("side_note")]).launch(cx);
        set(&mut app, "shelf", "side_note");
        let tops = Rc::<RefCell<Vec<Pixels>>>::default();
        let rows = Rows(tops.clone());
        app.add_view(|_, cx| cx.new(|_| rows));
        app.open_screen("deals");
        app.until_seen(OFFER);
        app.until_events("in_app_display", 1);
        app.click(OFFER);
        app.until_events("in_app_resolution", 1);
        app.until_seen("empty-shelf");
        assert_eq!(app.count("in_app_display"), 1);

        let mut tops = tops.take();
        tops.dedup();
        let low = tops[0];
        assert_eq!(tops, [low, low + px(70.), low]);
    }

    #[gpui::test]
    fn a_place_that_was_drawn_before_airship_started_shows_its_messages(cx: &mut TestAppContext) {
        let world = world_of([offer_for("side_note")]);
        cx.executor().allow_parking();
        cx.update(|cx| EmbeddedSelectors::set("shelf", "side_note", cx));
        let (_, board) = cx.add_window_view(|_, _| Board);
        board.run_until_parked();
        let window = board.clone();

        let options = world.options();
        let airship = cx.update(|cx| airship_gpui::init(options, cx)).unwrap();
        let (page, _) = open_page(cx);
        let mut app = App {
            airship,
            server: world.server,
            clock: world.clock,
            requests: world.requests,
            page,
            window,
        };
        let create = app.airship.clone();
        app.wait_for(async move { create.create().await }).unwrap();
        app.open_screen("deals");
        app.until_seen(OFFER);
    }
}

/// As on the web, where only the end is cut off.
#[gpui::test]
fn a_message_that_is_higher_than_its_place_starts_at_the_top(cx: &mut TestAppContext) {
    let [panel, place] = in_a_higher_place(cx, json!(300));
    assert_eq!(panel.top(), place.top());
    assert_eq!(panel.size.height, px(300.));
}
