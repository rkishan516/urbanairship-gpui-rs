//! The SDK in front of a Windows that the test plays.

#![allow(clippy::unwrap_used)]

use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use airship::{
    Airship, Config, CoreContext, Credential, Error, Feature, MemoryStorage, NotificationDefaults,
    NotificationPermission, Result, Runtime, Site, Transport,
};
use airship_core::{
    Clock as _, HttpRequest, HttpResponse, Method, ReqwestTransport,
    testing::{TEST_EPOCH_MS, TestClock},
};
use airship_mock_server::MockServer;
use async_trait::async_trait;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{SharedString, TestAppContext};
use serde_json::{Value, json};

use crate::{Options, options::Notifications, sdk::Sdk};

use super::{Answer, Command, Event, Line, Pictures, Toast, ToastButton, Wired, center::Identity};

/// How far the SDK's clock moves whenever a test looks for a change, and how far GPUI's does.
const SDK_TICK: Duration = Duration::from_millis(100);
const GPUI_TICK: Duration = Duration::from_millis(10);
const PATIENCE: Duration = Duration::from_secs(20);
const HOUR: Duration = Duration::from_secs(3600);

/// Holds back the pictures whose address ends in `?slow`, for as long as a test holds the lock.
#[derive(Default)]
struct Gate {
    lock: futures::lock::Mutex<()>,
    is_asked: AtomicBool,
    is_through: AtomicBool,
}

struct Network {
    real: ReqwestTransport,
    gate: Arc<Gate>,
}

#[async_trait]
impl Transport for Network {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        if !request.url.ends_with("?slow") {
            return self.real.send(request).await;
        }
        self.gate.is_asked.store(true, Ordering::SeqCst);
        drop(self.gate.lock.lock().await);
        let response = self.real.send(request).await;
        self.gate.is_through.store(true, Ordering::SeqCst);
        response
    }
}

pub(crate) struct World {
    server: MockServer,
    clock: TestClock,
    runtime: Runtime,
    gate: Arc<Gate>,
    defaults: NotificationDefaults,
}

impl World {
    pub(crate) fn new() -> Self {
        let runtime = Runtime::new().unwrap();
        let start = runtime.run(async { Ok(MockServer::start().await.unwrap()) });
        Self {
            server: futures::executor::block_on(start).unwrap(),
            clock: TestClock::new(TEST_EPOCH_MS),
            runtime,
            gate: Arc::default(),
            defaults: NotificationDefaults::default(),
        }
    }

    /// Where the server has a picture.
    fn address(&self, picture: &str) -> String {
        format!("{}/images/{picture}.png", self.server.url())
    }

    pub(crate) fn options(&self) -> Options {
        let credential = Credential::Token(self.server.token().into());
        let config = Config::builder(self.server.app_key(), credential)
            .site(Site::Custom(self.server.url().parse().unwrap()))
            .vapid_public_key(self.server.vapid_public_key())
            .notification_defaults(self.defaults.clone())
            .build()
            .unwrap();
        let network = Network {
            real: ReqwestTransport::new().unwrap(),
            gate: self.gate.clone(),
        };
        let core = CoreContext::with_services(
            config,
            self.runtime.clone(),
            Arc::new(self.clock.clone()),
            Arc::new(MemoryStorage::default()),
            Arc::new(network),
            "en-US".parse().unwrap(),
        );
        Options::with_core(core.unwrap()).push_server(self.server.push_url().parse().unwrap())
    }

    /// An app with a channel and without a window, whose notifications reach the test.
    fn launch(self, options: Options, cx: &mut TestAppContext) -> Desk {
        cx.executor().allow_parking();
        let (commands, asked) = unbounded();
        let (answers, events) = unbounded();
        let airship = cx.update(|cx| {
            let line = Some(Line { commands, events });
            cx.set_global(Wired {
                line,
                identity: None,
            });
            crate::init(options, cx).unwrap()
        });
        let mut desk = Desk {
            airship,
            server: self.server,
            clock: self.clock,
            runtime: self.runtime,
            gate: self.gate,
            cx: cx.clone(),
            asked,
            answers,
            is_allowed: Some(true),
            shown: Vec::new(),
            removed: Vec::new(),
        };
        let create = desk.airship.clone();
        desk.wait_for(async move { create.create().await }).unwrap();
        desk
    }

    /// With notifications that come from Tidewater.
    fn launch_tidewater(self, cx: &mut TestAppContext) -> Desk {
        let options = self.options();
        self.launch(
            options.system_notifications("example.tidewater", "Tidewater"),
            cx,
        )
    }
}

/// A notification that the SDK handed to Windows.
#[derive(Debug, Clone)]
struct Shown {
    tag: SharedString,
    push_id: String,
    toast: Toast,
    pictures: Pictures,
}

struct Desk {
    airship: Airship,
    server: MockServer,
    clock: TestClock,
    runtime: Runtime,
    gate: Arc<Gate>,
    cx: TestAppContext,
    asked: UnboundedReceiver<Command>,
    answers: UnboundedSender<Event>,
    /// What Windows says when the SDK asks whether the app may notify.
    is_allowed: Option<bool>,
    /// What the SDK asked Windows to show and to take back, the oldest first.
    shown: Vec<Shown>,
    removed: Vec<SharedString>,
}

impl Desk {
    /// Who the SDK told Windows the notifications come from, if it went to Windows at all.
    fn identity(&mut self) -> Option<Identity> {
        self.cx.update(|cx| cx.global::<Wired>().identity.clone())
    }

    /// Lets a little time pass for everybody, and plays Windows.
    fn tick(&mut self) {
        std::thread::sleep(Duration::from_millis(1));
        self.clock.advance(SDK_TICK);
        self.cx.executor().advance_clock(GPUI_TICK);
        self.cx.run_until_parked();
        while let Ok(command) = self.asked.try_recv() {
            match command {
                Command::Show {
                    tag,
                    push_id,
                    toast,
                    pictures,
                } => self.shown.push(Shown {
                    tag,
                    push_id,
                    toast: *toast,
                    pictures,
                }),
                Command::Remove { tag } => self.removed.push(tag),
                Command::Ask(answer) => drop(answer.send(self.is_allowed)),
            }
        }
    }

    fn until<T>(&mut self, what: &str, mut check: impl FnMut(&mut Self) -> Option<T>) -> T {
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            if let Some(found) = check(self) {
                return found;
            }
            self.tick();
        }
        let shown: Vec<_> = self.shown.iter().map(|shown| &shown.tag).collect();
        panic!("no {what}. Shown {shown:?}, removed {:?}", self.removed);
    }

    fn wait_for<T: 'static>(&mut self, future: impl Future<Output = T> + 'static) -> T {
        let (done, mut answer) = futures::channel::oneshot::channel();
        let task = self.cx.spawn(async move |_| {
            done.send(future.await).ok();
        });
        let answer = self.until("answer", |_| answer.try_recv().unwrap());
        drop(task);
        answer
    }

    /// Lets everything that is about to happen, happen.
    fn settle(&mut self) {
        for _ in 0..40 {
            self.tick();
        }
    }

    fn opt_in(&mut self) {
        let airship = self.airship.clone();
        let register = self
            .cx
            .spawn(async move |_| airship.push().register().await.unwrap());
        // At the usual pace the clock passes the time limit for the push service in half a second,
        // and the service may need longer.
        self.until("opt-in", |desk| {
            std::thread::sleep(Duration::from_millis(10));
            desk.airship.push().is_opted_in().then_some(())
        });
        drop(register);
        self.until("subscription at the server", |desk| {
            let id = desk.airship.channel().id()?.to_string();
            let channel = desk.server.channel(&id)?;
            (channel.registration["opt_in"] == true).then_some(())
        });
    }

    fn push(&mut self, payload: Value) {
        let server = self.server.clone();
        let id = self.airship.channel().id().unwrap().to_string();
        self.wait_for(async move { server.send_push(&id, payload).await.map_err(|_| ()) })
            .unwrap();
    }

    /// The notification that was the `count`th to go to Windows.
    fn until_shown(&mut self, count: usize) -> Shown {
        self.until("notification", |desk| desk.shown.get(count - 1).cloned())
    }

    /// Windows tells the SDK what became of a notification.
    fn answer(&mut self, shown: &Shown, answer: Answer) {
        let event = Event {
            tag: shown.tag.clone(),
            push_id: shown.push_id.clone(),
            answer,
        };
        self.answers.unbounded_send(event).unwrap();
    }

    fn clicks(&self) -> Vec<Value> {
        let mut events = self.server.web_events();
        events.retain(|it| it["event_type"] == "click");
        events
    }

    fn until_opened(&mut self, url: &str) {
        self.until(url, |desk| {
            (desk.cx.opened_url().as_deref() == Some(url)).then_some(())
        });
    }

    /// An hour from now, the way a push says when it expires.
    fn in_an_hour(&self) -> i64 {
        self.clock.now_ms() / 1000 + 3600
    }

    /// What the server has at this address, fetched apart from the SDK.
    fn served(&mut self, address: &str) -> Vec<u8> {
        let request = HttpRequest {
            method: Method::Get,
            url: address.into(),
            headers: Vec::new(),
            body: None,
            timeout: PATIENCE,
        };
        let fetch = self
            .runtime
            .run(async move { ReqwestTransport::new()?.send(request).await });
        let response = self.wait_for(fetch).unwrap();
        assert_eq!(response.status, 200, "{address}");
        response.body
    }

    fn permission(&mut self) -> Option<NotificationPermission> {
        let airship = self.airship.clone();
        self.wait_for(async move { airship.push().notification_permission().await })
    }
}

fn button(id: &str, label: &str) -> ToastButton {
    ToastButton {
        id: id.into(),
        label: label.into(),
    }
}

#[gpui::test]
fn a_push_goes_to_windows_with_its_words_its_pictures_and_its_buttons(cx: &mut TestAppContext) {
    let world = World::new();
    let (icon, image) = (world.address("icon"), world.address("harbor"));
    let mut desk = world.launch_tidewater(cx);
    let tidewater = Identity::chosen("example.tidewater", "Tidewater");
    assert_eq!(desk.identity(), tidewater);
    desk.opt_in();
    desk.push(json!({
        "send_id": "boarding",
        "title": "Tidewater",
        "body": "The 9:40 is boarding",
        "tag": "sailing",
        "icon": icon,
        "image": image,
        "require_interaction": true,
        "buttons": [
            { "id": "seat", "label": "Pick a seat" },
            { "id": "later", "label": "Later" },
        ],
    }));
    let shown = desk.until_shown(1);
    assert_eq!(shown.tag, "airship:sailing");
    let expected = Toast {
        title: "Tidewater".into(),
        body: "The 9:40 is boarding".into(),
        buttons: vec![button("seat", "Pick a seat"), button("later", "Later")],
        stays: true,
        ..Toast::default()
    };
    assert_eq!(shown.toast, expected);
    assert!(!shown.toast.is_silent, "a browser lets the system sound");
    assert_eq!(shown.pictures.icon, Some(desk.served(&icon)));
    assert_eq!(shown.pictures.image, Some(desk.served(&image)));
}

#[gpui::test]
fn a_push_without_an_icon_shows_the_icon_of_the_app(cx: &mut TestAppContext) {
    let mut world = World::new();
    let icon = world.address("icon");
    world.defaults.icon = Some(icon.clone());
    let mut desk = world.launch_tidewater(cx);
    desk.opt_in();
    desk.push(json!({ "send_id": "deal", "body": "Half price on Tuesdays" }));
    let shown = desk.until_shown(1);
    assert_eq!(shown.toast.title, "Half price on Tuesdays");
    assert_eq!(shown.pictures.icon, Some(desk.served(&icon)));
    assert_eq!(shown.pictures.image, None);
}

#[gpui::test]
fn a_push_whose_pictures_cannot_be_fetched_still_shows(cx: &mut TestAppContext) {
    let world = World::new();
    let missing = world.address("nowhere");
    let mut desk = world.launch_tidewater(cx);
    desk.opt_in();
    desk.push(json!({
        "send_id": "deal",
        "body": "Half price on Tuesdays",
        "icon": missing,
        "image": "not an address",
    }));
    let shown = desk.until_shown(1);
    assert_eq!(shown.toast.title, "Half price on Tuesdays");
    assert_eq!(shown.pictures, Pictures::default());
}

#[gpui::test]
fn a_click_in_windows_runs_what_the_push_says_and_is_reported(cx: &mut TestAppContext) {
    let mut desk = World::new().launch_tidewater(cx);
    desk.opt_in();
    desk.push(json!({
        "send_id": "deal",
        "body": "Half price on Tuesdays",
        "action": { "^u": "https://tidewater.example/deals" },
    }));
    let deal = desk.until_shown(1);
    desk.answer(&deal, Answer::Clicked(None));
    desk.until_opened("https://tidewater.example/deals");
    desk.until("click at the server", |desk| {
        (desk.clicks().len() == 1).then_some(())
    });

    let seats = json!({ "type": "url", "content": "https://tidewater.example/seats" });
    desk.push(json!({
        "send_id": "boarding",
        "body": "The 9:40 is boarding",
        "buttons": [{ "id": "seat", "label": "Pick a seat", "actions": { "open": seats } }],
    }));
    let boarding = desk.until_shown(2);
    desk.answer(&boarding, Answer::Clicked(Some("seat".into())));
    desk.until_opened("https://tidewater.example/seats");
}

#[gpui::test]
fn a_click_in_windows_opens_a_window_when_the_app_has_none(cx: &mut TestAppContext) {
    let world = World::new();
    let asked = Rc::new(Cell::new(0));
    let options = world
        .options()
        .system_notifications("example.tidewater", "Tidewater")
        .on_open_window({
            let asked = asked.clone();
            move |_| asked.set(asked.get() + 1)
        });
    let mut desk = world.launch(options, cx);
    desk.opt_in();
    desk.push(json!({ "send_id": "deal", "body": "Half price on Tuesdays" }));
    let deal = desk.until_shown(1);
    assert_eq!(asked.get(), 0);
    desk.answer(&deal, Answer::Clicked(None));
    desk.until("request for a window", |_| (asked.get() == 1).then_some(()));
}

#[gpui::test]
fn windows_takes_back_what_the_sdk_takes_back(cx: &mut TestAppContext) {
    let mut desk = World::new().launch_tidewater(cx);
    desk.opt_in();
    let expiry = desk.in_an_hour();
    desk.push(json!({ "send_id": "call", "body": "Last call", "expiry": expiry }));
    let call = desk.until_shown(1);
    assert!(desk.removed.is_empty());
    desk.clock.advance(HOUR);
    desk.until("removal", |desk| {
        (desk.removed == [call.tag.clone()]).then_some(())
    });

    desk.push(json!({ "send_id": "deal", "body": "Half price on Tuesdays" }));
    let deal = desk.until_shown(2);
    desk.airship.privacy().disable([Feature::Push]).unwrap();
    desk.until("removal", |desk| {
        (desk.removed.last() == Some(&deal.tag)).then_some(())
    });
}

#[gpui::test]
fn the_sdk_hears_that_the_user_sent_a_notification_away(cx: &mut TestAppContext) {
    let mut desk = World::new().launch_tidewater(cx);
    desk.opt_in();
    let expiry = desk.in_an_hour();
    desk.push(json!({ "send_id": "call", "body": "Last call", "expiry": expiry }));
    let call = desk.until_shown(1);
    desk.answer(&call, Answer::Gone);
    desk.settle();
    desk.clock.advance(HOUR);
    // Each push that comes takes back the ones whose time is over.
    desk.push(json!({ "send_id": "deal", "body": "Half price on Tuesdays" }));
    desk.until_shown(2);
    desk.settle();
    assert!(
        desk.removed.is_empty(),
        "there is nothing left to take back"
    );
}

#[gpui::test]
fn word_about_a_notification_that_gave_way_does_not_count_for_the_next(cx: &mut TestAppContext) {
    let mut desk = World::new().launch_tidewater(cx);
    desk.opt_in();
    desk.push(json!({
        "send_id": "boarding",
        "body": "The 9:40 is boarding",
        "tag": "sailing",
        "action": { "^u": "https://tidewater.example/boarding" },
    }));
    let first = desk.until_shown(1);
    let expiry = desk.in_an_hour();
    desk.push(json!({
        "send_id": "left",
        "body": "The 9:40 has left",
        "tag": "sailing",
        "expiry": expiry,
        "action": { "^u": "https://tidewater.example/next" },
    }));
    let second = desk.until_shown(2);
    assert_eq!(first.tag, second.tag);
    assert_eq!((&*first.push_id, &*second.push_id), ("boarding", "left"));

    desk.answer(&first, Answer::Clicked(None));
    desk.answer(&first, Answer::Gone);
    desk.settle();
    assert_eq!(desk.cx.opened_url(), None);
    assert!(desk.clicks().is_empty());
    desk.clock.advance(HOUR);
    desk.until("removal of the second", |desk| {
        (desk.removed == [second.tag.clone()]).then_some(())
    });
}

#[gpui::test]
fn a_push_taken_back_while_its_picture_was_on_the_way_never_shows(cx: &mut TestAppContext) {
    let world = World::new();
    let slow = world.address("harbor") + "?slow";
    let mut desk = world.launch_tidewater(cx);
    desk.opt_in();
    let gate = desk.gate.clone();
    let held = gate.lock.try_lock().unwrap();
    let expiry = desk.in_an_hour();
    desk.push(json!({ "send_id": "call", "body": "Last call", "expiry": expiry, "image": slow }));
    desk.until("request for the picture", |desk| {
        desk.gate.is_asked.load(Ordering::SeqCst).then_some(())
    });
    desk.clock.advance(HOUR);
    desk.until("removal", |desk| (!desk.removed.is_empty()).then_some(()));
    drop(held);
    desk.until("picture", |desk| {
        desk.gate.is_through.load(Ordering::SeqCst).then_some(())
    });
    desk.settle();
    assert!(desk.shown.is_empty(), "it went to Windows after all");
}

#[gpui::test]
fn the_permission_is_what_windows_says(cx: &mut TestAppContext) {
    let mut desk = World::new().launch_tidewater(cx);
    desk.is_allowed = Some(false);
    assert_eq!(desk.permission(), Some(NotificationPermission::Denied));
    let airship = desk.airship.clone();
    let refused = desk.wait_for(async move { airship.push().register().await });
    assert!(
        matches!(refused, Err(Error::UserDeniedPermission)),
        "{refused:?}"
    );

    desk.is_allowed = Some(true);
    assert_eq!(desk.permission(), Some(NotificationPermission::Granted));
    desk.opt_in();
}

#[gpui::test]
fn the_sdk_remembers_the_answer_where_windows_gives_none(cx: &mut TestAppContext) {
    let mut desk = World::new().launch_tidewater(cx);
    desk.is_allowed = None;
    assert_eq!(desk.permission(), Some(NotificationPermission::Prompt));
    desk.opt_in();
    assert_eq!(desk.permission(), Some(NotificationPermission::Granted));
}

#[gpui::test]
fn the_system_is_the_default_under_the_name_of_the_program(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world.options();
    let mut desk = world.launch(options, cx);
    let program = std::env::current_exe().unwrap();
    let identity = desk.identity().unwrap();
    assert_eq!(Some(&identity), Identity::of_program(&program).as_ref());
    assert!(!identity.is_chosen);
    assert_eq!(
        cx.app_identity(),
        None,
        "the app keeps its place in the taskbar"
    );
    desk.opt_in();
    desk.push(json!({ "send_id": "deal", "body": "Half price on Tuesdays" }));
    assert_eq!(desk.until_shown(1).toast.title, "Half price on Tuesdays");
}

#[gpui::test]
fn an_app_that_asks_for_cards_gets_cards(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world.options().notifications(Notifications::InApp);
    let mut desk = world.launch(options, cx);
    assert_eq!(desk.identity(), None);
    desk.opt_in();
    desk.push(json!({ "send_id": "deal", "body": "Half price on Tuesdays" }));
    desk.until("card", |desk| {
        let has_card = |cx: &mut gpui::App| !cx.global::<Sdk>().notifier.cards.read(cx).is_empty();
        desk.cx.update(has_card).then_some(())
    });
    assert!(desk.shown.is_empty());
}
