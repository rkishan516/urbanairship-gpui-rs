//! An app with the SDK, the server it talks to, and somebody in front of it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use airship_core::{
    HttpRequest, HttpResponse, ReqwestTransport, Transport,
    testing::{TEST_EPOCH_MS, TestClock},
};
use airship_gpui::{
    Airship, AirshipLayer, Config, CoreContext, Credential, CustomEvent, EmbeddedView,
    MemoryStorage, Options, Runtime, ScheduleState, Site,
    ui::{Button, FocusScope},
};
use airship_mock_server::MockServer;
use gpui::{
    AnyView, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, IntoElement, KeyUpEvent,
    Keystroke, Modifiers, ParentElement, Pixels, Render, Styled, TestAppContext, VisualTestContext,
    Window, div, prelude::*, px,
};
use serde_json::{Value, json};

/// How far the SDK's clock moves whenever a test looks for a change, and how far GPUI's does.
const SDK_TICK: Duration = Duration::from_millis(100);
const GPUI_TICK: Duration = Duration::from_millis(10);
const PATIENCE: Duration = Duration::from_secs(90);

/// Counts the requests that wait for an answer. The server needs real time for one, in which a
/// busy machine lets the SDK's clock run past every time limit of the SDK.
struct CountedTransport {
    inner: ReqwestTransport,
    waiting: Arc<AtomicUsize>,
}

struct Waiting(Arc<AtomicUsize>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl Transport for CountedTransport {
    async fn send(&self, request: HttpRequest) -> airship_core::Result<HttpResponse> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let _waiting = Waiting(self.waiting.clone());
        self.inner.send(request).await
    }
}

pub struct World {
    pub server: MockServer,
    pub clock: TestClock,
    storage: MemoryStorage,
    runtime: Runtime,
    pub requests: Arc<AtomicUsize>,
}

impl World {
    /// Without messages. A story among them would open at some moment and take the keyboard.
    pub fn new() -> Self {
        let world = Self::with_samples();
        world.set_messages(json!([]));
        world
    }

    /// With the messages that the server has by itself.
    pub fn with_samples() -> Self {
        let runtime = Runtime::new().unwrap();
        let start = runtime.run(async { Ok(MockServer::start().await.unwrap()) });
        Self {
            server: futures::executor::block_on(start).unwrap(),
            clock: TestClock::new(TEST_EPOCH_MS),
            storage: MemoryStorage::default(),
            requests: Arc::default(),
            runtime,
        }
    }

    /// With only this message on the server, shown whenever the user opens `screen`.
    pub fn with_scene(screen: &str, view: Value) -> Self {
        let world = Self::new();
        world.set_messages(json!([scene_on_screen(screen, view)]));
        world
    }

    pub fn set_messages(&self, messages: Value) {
        let messages = json!({ "in_app_messages": messages });
        self.server
            .set_remote_data_payload("in_app_messages", messages);
    }

    pub fn options(&self) -> Options {
        let credential = Credential::Token(self.server.token().into());
        let config = Config::builder(self.server.app_key(), credential)
            .site(Site::Custom(self.server.url().parse().unwrap()))
            .vapid_public_key(self.server.vapid_public_key())
            .display_interval(Duration::ZERO)
            .build()
            .unwrap();
        let core = CoreContext::with_services(
            config,
            self.runtime.clone(),
            Arc::new(self.clock.clone()),
            Arc::new(self.storage.clone()),
            Arc::new(CountedTransport {
                inner: ReqwestTransport::new().unwrap(),
                waiting: self.requests.clone(),
            }),
            "en-US".parse().unwrap(),
        );
        Options::with_core(core.unwrap()).push_server(self.server.push_url().parse().unwrap())
    }

    pub fn launch(self, cx: &mut TestAppContext) -> App {
        let options = self.options();
        self.launch_with(options, cx)
    }

    /// An app with one active window and a channel.
    pub fn launch_with(self, options: Options, cx: &mut TestAppContext) -> App {
        cx.executor().allow_parking();
        let airship = cx.update(|cx| airship_gpui::init(options, cx)).unwrap();
        let (page, window) = open_page(cx);
        let mut app = App {
            airship,
            server: self.server,
            clock: self.clock,
            requests: self.requests,
            page,
            window,
        };
        let create = app.airship.clone();
        app.wait_for(async move { create.create().await }).unwrap();
        app
    }
}

pub fn open_page(cx: &mut TestAppContext) -> (Entity<Page>, VisualTestContext) {
    let (page, window) = cx.add_window_view(Page::new);
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    (page, window.clone())
}

pub struct App {
    pub airship: Airship,
    pub server: MockServer,
    pub clock: TestClock,
    pub requests: Arc<AtomicUsize>,
    pub page: Entity<Page>,
    pub window: VisualTestContext,
}

impl App {
    /// Puts something ready-made on the page.
    pub fn add_view<V: Render>(
        &mut self,
        build: impl FnOnce(&mut Window, &mut gpui::App) -> Entity<V>,
    ) -> Entity<V> {
        let view = self.window.update(build);
        self.page.clone().update(&mut self.window, |page, cx| {
            page.added.push(view.clone().into());
            cx.notify();
        });
        self.window.run_until_parked();
        view
    }

    /// The app goes to a page without the views that were added.
    pub fn leave_page(&mut self) {
        self.page.update(&mut self.window, |page, cx| {
            page.added.clear();
            cx.notify();
        });
    }

    pub fn draw_layer(&mut self, draws_layer: bool) {
        self.page.update(&mut self.window, |page, cx| {
            page.draws_layer = draws_layer;
            cx.notify();
        });
        self.settle();
    }

    pub fn channel_id(&self) -> String {
        self.airship.channel().id().unwrap().to_string()
    }

    /// Lets a little time pass for everybody.
    fn tick(&mut self) {
        std::thread::sleep(Duration::from_millis(1));
        if self.requests.load(Ordering::SeqCst) == 0 {
            self.clock.advance(SDK_TICK);
        }
        self.window.executor().advance_clock(GPUI_TICK);
        // Animations go on with the next frame, which nobody else asks for.
        for window in self.window.windows() {
            let refreshed = window.update(&mut self.window.cx, |_, window, _| window.refresh());
            refreshed.unwrap();
        }
        self.window.run_until_parked();
    }

    pub fn until<T>(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> Option<T>) -> T {
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            if let Some(found) = check(self) {
                return found;
            }
            self.tick();
        }
        panic!("no {what}. {}", self.history());
    }

    pub fn wait_for<T: 'static>(&mut self, future: impl Future<Output = T> + 'static) -> T {
        let (done, mut answer) = futures::channel::oneshot::channel();
        let task = self.window.spawn(async move |_| {
            done.send(future.await).ok();
        });
        let answer = self.until("answer", |_| answer.try_recv().unwrap());
        drop(task);
        answer
    }

    /// Lets everything that is about to happen, happen.
    pub fn settle(&mut self) {
        for _ in 0..40 {
            self.tick();
        }
    }

    /// Lets what is under way end. `until` and `settle` draw every window again and again, and
    /// hide that nobody asked for a frame. This does not.
    pub fn finish(&mut self) {
        self.window.run_until_parked();
    }

    pub fn open_screen(&mut self, name: &'static str) {
        let airship = self.airship.clone();
        self.wait_for(async move { airship.track_screen(name).await })
            .unwrap();
    }

    pub fn track(&mut self, event: &'static str) {
        let analytics = self.airship.analytics().clone();
        self.wait_for(async move { analytics.track(CustomEvent::new(event)).await })
            .unwrap();
    }

    pub fn push(&mut self, payload: Value) {
        let (server, id) = (self.server.clone(), self.channel_id());
        self.wait_for(async move { server.send_push(&id, payload).await.map_err(|_| ()) })
            .unwrap();
    }

    pub fn opt_in(&mut self) {
        let airship = self.airship.clone();
        let registered = self
            .window
            .spawn(async move |_| airship.push().register().await);
        self.until_opted_in();
        self.wait_for(registered).unwrap();
        self.until("subscription at the server", |app| {
            let channel = app.server.channel(&app.channel_id())?;
            (channel.registration["opt_in"] == true).then_some(())
        });
    }

    /// The first `count` events of this type, once the server has them.
    pub fn until_events(&mut self, kind: &str, count: usize) -> Vec<Value> {
        self.until(kind, |app| {
            let events = app.server.events_of_type(kind);
            (events.len() >= count).then_some(events)
        })
    }

    pub fn sees(&mut self, selector: &'static str) -> bool {
        self.window.debug_bounds(selector).is_some()
    }

    pub fn until_seen(&mut self, selector: &'static str) -> Bounds<Pixels> {
        self.until(selector, |app| app.window.debug_bounds(selector))
    }

    pub fn until_gone(&mut self, selector: &'static str) {
        self.until(&format!("end of {selector}"), |app| {
            (!app.sees(selector)).then_some(())
        });
    }

    /// The SDK hears that a message closed a little after the user saw it go. A trigger that comes
    /// before that does not show the message again.
    pub fn until_it_can_show_again(&mut self) {
        self.until("end of the display", |app| {
            let schedules = app.airship.in_app().schedules();
            let schedules = app.wait_for(schedules).unwrap();
            let mut states = schedules.iter().map(|schedule| schedule.state);
            (!states.any(|state| state == ScheduleState::Executing)).then_some(())
        });
    }

    /// Holds the clock still. A tick moves it so far that the push service would run out of time
    /// before it can answer.
    pub fn until_opted_in(&mut self) {
        let start = Instant::now();
        while !self.airship.push().is_opted_in() {
            assert!(start.elapsed() < PATIENCE, "no opt-in. {}", self.history());
            std::thread::sleep(Duration::from_millis(1));
            self.window.run_until_parked();
        }
    }

    pub fn click(&mut self, selector: &'static str) {
        self.until_seen(selector);
        // It may have come with an animation.
        self.settle();
        let target = self.until_seen(selector);
        self.window
            .simulate_click(target.center(), Modifiers::none());
        self.window.run_until_parked();
    }

    pub fn press(&mut self, key: &'static str) {
        self.window.simulate_keystrokes(key);
        let keystroke = Keystroke::parse(key).unwrap();
        self.window.simulate_event(KeyUpEvent { keystroke });
    }

    pub fn assert_no_violations(&self) {
        let violations = self.server.violations();
        assert!(violations.is_empty(), "{violations:#?}");
    }

    fn history(&self) -> String {
        let requests: Vec<_> = self
            .server
            .requests()
            .iter()
            .map(|it| format!("{} {} {}", it.method, it.path, it.status))
            .collect();
        let violations = self.server.violations();
        format!("Requests: {requests:#?}\nViolations: {violations:#?}")
    }
}

/// The app's own page: a button, and a place for embedded messages.
pub struct Page {
    pub layer: Entity<AirshipLayer>,
    pub hero: Entity<EmbeddedView>,
    pub draws_layer: bool,
    button: FocusHandle,
    added: Vec<AnyView>,
}

impl Page {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let button = cx.focus_handle();
        button.focus(window, cx);
        Self {
            layer: cx.new(|cx| AirshipLayer::new(window, cx)),
            hero: cx.new(|cx| {
                EmbeddedView::new("home_hero", window, cx).placeholder(|_, _| {
                    let nothing = div().h(px(20.)).child("Nothing new");
                    nothing.debug_selector(|| "nothing-new".into())
                })
            }),
            draws_layer: true,
            button,
            added: Vec::new(),
        }
    }
}

impl Focusable for Page {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.button.clone()
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .focus_scope()
            .size_full()
            .flex()
            .flex_col()
            .child(
                Button::new("own")
                    .debug_selector(|| "own-button".into())
                    .focus_handle(&self.button)
                    .child("Tickets"),
            )
            .child(div().h(px(220.)).child(self.hero.clone()))
            .children(self.added.iter().cloned())
            .children(self.draws_layer.then(|| self.layer.clone()))
    }
}

/// A schedule that shows `view` in a dialog whenever the user opens `screen`.
pub fn scene_on_screen(screen: &str, view: Value) -> Value {
    json!({
        "id": format!("scene-on-{screen}"),
        "type": "in_app_message",
        "created": "2026-01-05T09:00:00",
        "last_updated": "2026-01-05T09:00:00",
        "limit": 0,
        "triggers": [{
            "id": "opened", "type": "screen", "goal": 1,
            "predicate": { "value": { "equals": screen } },
        }],
        "reporting_context": { "content_types": ["scene"] },
        "message": {
            "name": screen,
            "display_type": "layout",
            "display": { "layout": {
                "version": 1,
                "presentation": {
                    "type": "modal",
                    "default_placement": { "size": { "width": "60%", "height": "60%" } },
                },
                "view": view,
            } },
        },
    })
}

/// A button that closes the message, and does what `actions` say.
pub fn way_out(actions: Value) -> Value {
    json!({
        "type": "label_button",
        "identifier": "see_deals",
        "button_click": ["dismiss"],
        "label": { "type": "label", "text": "See deals", "text_appearance": { "font_size": 16 } },
        "actions": actions,
    })
}

/// What the server knows about the resolution of the messages, oldest first.
pub fn resolution_types(events: &[Value]) -> Vec<&str> {
    let types = events.iter().map(|it| &it["data"]["resolution"]["type"]);
    types.map(|it| it.as_str().unwrap()).collect()
}
