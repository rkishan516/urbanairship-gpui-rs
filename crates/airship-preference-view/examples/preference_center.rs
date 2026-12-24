//! Preference centers over a pretend server, with the ways things go wrong:
//! `cargo run -p airship-preference-view --example preference_center`.

use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use airship_core::{Error, Result};
use airship_preference_view::{
    AddedChannel, ConditionState, ContactChannel, ContactChannelKind, ContactChannelServices,
    ContactLists, NewContactChannel, PreferenceCenter, PreferenceCenterServices,
    PreferenceCenterTheme, PreferenceCenterView, Scope, SubscriptionEdit,
};
use airship_ui::{Button, ImageLoader, Scheme, Toggle};
use async_trait::async_trait;
use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, BackgroundExecutor, Bounds, Context, Entity, Focusable, IntoElement, Render,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size, text,
};
use serde_json::{Map, Value, json};

const BELL: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" width="48" height="48">
<circle cx="24" cy="24" r="24" fill="#ffd166"/>
<path d="M24 10a10 10 0 0 0-10 10v8l-4 6h28l-4-6v-8a10 10 0 0 0-10-10z" fill="#7a4b00"/>
<circle cx="24" cy="37" r="4" fill="#7a4b00"/>
</svg>"##;

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    Rich,
    Empty,
    LoadFails,
    SaveFails,
}

impl Scene {
    const ALL: [Self; 4] = [Self::Rich, Self::Empty, Self::LoadFails, Self::SaveFails];

    fn name(self) -> &'static str {
        match self {
            Self::Rich => "Rich",
            Self::Empty => "Empty",
            Self::LoadFails => "Load fails once",
            Self::SaveFails => "Saving fails",
        }
    }
}

fn channel(list: &str, name: &str, description: &str) -> Value {
    json!({
        "type": "channel_subscription", "id": list, "subscription_id": list,
        "display": { "name": name, "description": description }
    })
}

fn prompt(title: &str, submit: &str, done: &str) -> Value {
    json!({
        "type": "prompt",
        "display": { "title": title, "footer": "Read our [privacy policy](https://example.com)." },
        "submit_button": { "text": submit },
        "on_submit": { "name": done, "button": { "text": "OK" } }
    })
}

/// The contact's addresses on one platform.
fn addresses(platform: &str, name: &str, options: Value) -> Value {
    let mut options = options;
    options["resend"] = json!({
        "interval": 10, "message": "Not confirmed yet", "button": { "text": "Send again" },
        "on_success": { "name": "We sent it again", "button": { "text": "OK" } }
    });
    json!({
        "type": "contact_management", "id": platform, "platform": platform,
        "display": { "name": name }, "empty_message": "Nothing here yet",
        "add": {
            "button": { "text": "Add" },
            "view": prompt("Where can we reach you?", "Add", "Check your messages")
        },
        "remove": {
            "button": { "text": "Remove" },
            "view": prompt("Stop sending there?", "Remove", "It is removed")
        },
        "registration_options": options
    })
}

fn rich_center(updated: bool) -> Value {
    let alert = json!({
        "type": "alert", "id": "opted-out",
        "conditions": [{ "type": "notification_opt_in", "when_status": "opt_out" }],
        "display": {
            "name": "Notifications are off",
            "description": "Turn them on to hear about the topics you choose below.",
            "icon": "bell"
        },
        "button": {
            "text": "Turn on", "content_description": "Turn on notifications",
            "actions": { "enable_feature": "user_notifications" }
        }
    });
    let offers = json!({
        "type": "contact_subscription", "id": "offers", "subscription_id": "offers",
        "scopes": ["app", "web"],
        "display": { "name": "Offers", "description": "Deals for you, on every device you use." }
    });
    let events = json!({
        "type": "contact_subscription_group", "id": "events", "subscription_id": "events",
        "display": { "name": "Events", "description": "Choose how we tell you about concerts near you." },
        "components": [
            { "scopes": ["app"], "display": { "name": "In the app" } },
            { "scopes": ["web"], "display": { "name": "On the web" } },
            { "scopes": ["email"], "display": { "name": "Email" } },
            { "scopes": ["sms"], "display": { "name": "Text message" } }
        ]
    });
    let mut topics = vec![
        channel(
            "breaking",
            "Breaking news",
            "The biggest stories as they happen.",
        ),
        channel("sport", "Sport", "Scores, transfers and long reads."),
        channel("culture", "Culture", "Films, books and music."),
    ];
    if updated {
        topics.push(channel(
            "science",
            "Science",
            "This topic was added while you were here.",
        ));
    }
    let email = json!({ "type": "double_opt_in", "placeholder_text": "you@example.com" });
    let sms = json!({
        "type": "opt_in",
        "senders": [
            { "sender_id": "1", "country_calling_code": "+44", "display_name": "United Kingdom" },
            { "sender_id": "2", "country_calling_code": "+49", "display_name": "Germany" }
        ]
    });
    let (email, sms) = (
        addresses("email", "Email", email),
        addresses("sms", "Text messages", sms),
    );
    json!({
        "id": "rich",
        "display": {
            "name": "Your preferences",
            "description": "Choose what you hear about and where. Changes are saved right away."
        },
        "sections": [
            { "type": "section", "id": "alerts", "items": [alert] },
            {
                "type": "section", "id": "topics", "items": topics,
                "display": { "name": "Topics", "description": "On this device." }
            },
            { "type": "labeled_section_break", "id": "account", "display": { "name": "YOUR ACCOUNT" } },
            {
                "type": "section", "id": "contact", "items": [offers, events],
                "display": { "name": "Everywhere", "description": "On every device you use." }
            },
            {
                "type": "section", "id": "addresses", "items": [email, sms],
                "display": { "name": "Where we reach you" }
            }
        ]
    })
}

/// Answers from memory after a short wait, as a server would.
struct Pretend {
    scene: Scene,
    executor: BackgroundExecutor,
    lists: Mutex<Lists>,
    failed_once: AtomicBool,
    updated: AtomicBool,
    actions: mpsc::UnboundedSender<Map<String, Value>>,
}

#[derive(Default)]
struct Lists {
    channel: Vec<String>,
    contact: ContactLists,
    addresses: Vec<ContactChannel>,
}

impl Pretend {
    fn new(
        scene: Scene,
        executor: BackgroundExecutor,
        actions: mpsc::UnboundedSender<Map<String, Value>>,
    ) -> Self {
        let lists = Lists {
            channel: vec!["breaking".into()],
            contact: [("events".into(), [Scope::App, Scope::Email].into())].into(),
            addresses: vec![ContactChannel {
                channel_id: "first".into(),
                kind: ContactChannelKind::Email,
                address: "a***@example.com".into(),
                is_opted_in: false,
            }],
        };
        Self {
            scene,
            executor,
            lists: Mutex::new(lists),
            failed_once: AtomicBool::new(false),
            updated: AtomicBool::new(false),
            actions,
        }
    }

    fn lists(&self) -> MutexGuard<'_, Lists> {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl PreferenceCenterServices for Pretend {
    async fn center(&self, id: &str) -> Result<Option<PreferenceCenter>> {
        self.executor.timer(Duration::from_millis(700)).await;
        if self.scene == Scene::LoadFails && !self.failed_once.swap(true, Ordering::Relaxed) {
            return Err(Error::Network("the pretend server is away".into()));
        }
        let definition = match self.scene {
            Scene::Empty => json!({ "id": id, "display": { "name": "Your preferences" } }),
            _ => rich_center(self.updated.load(Ordering::Relaxed)),
        };
        serde_json::from_value(definition)
            .map(Some)
            .map_err(|error| Error::InvalidResponse(error.to_string()))
    }

    async fn channel_lists(&self) -> Result<Vec<String>> {
        Ok(self.lists().channel.clone())
    }

    async fn contact_lists(&self) -> Result<ContactLists> {
        Ok(self.lists().contact.clone())
    }

    async fn save(&self, edits: Vec<SubscriptionEdit>) -> Result<()> {
        self.executor.timer(Duration::from_millis(900)).await;
        if self.scene == Scene::SaveFails {
            return Err(Error::Network("the pretend server is away".into()));
        }
        let mut lists = self.lists();
        for edit in edits {
            println!("saved {edit:?}");
            match edit {
                SubscriptionEdit::Channel { list_id, subscribe } => {
                    lists.channel.retain(|list| *list != list_id);
                    if subscribe {
                        lists.channel.push(list_id);
                    }
                }
                SubscriptionEdit::Contact {
                    list_id,
                    scopes,
                    subscribe,
                } => {
                    let current = lists.contact.entry(list_id).or_default();
                    if subscribe {
                        current.extend(scopes);
                    } else {
                        current.retain(|scope| !scopes.contains(scope));
                    }
                }
            }
        }
        Ok(())
    }

    async fn run_actions(&self, actions: Map<String, Value>) -> Result<()> {
        self.actions
            .unbounded_send(actions)
            .map_err(|_| Error::Shutdown)
    }

    fn contact_channels(&self) -> Option<&dyn ContactChannelServices> {
        Some(self)
    }
}

#[async_trait]
impl ContactChannelServices for Pretend {
    async fn list(&self) -> Result<Vec<ContactChannel>> {
        Ok(self.lists().addresses.clone())
    }

    /// Takes everything but `no@example.com`.
    async fn add(&self, channel: NewContactChannel) -> Result<AddedChannel> {
        self.executor.timer(Duration::from_millis(900)).await;
        println!("added {channel:?}");
        let (kind, address) = match channel {
            NewContactChannel::Email { address, .. } => (ContactChannelKind::Email, address),
            NewContactChannel::Sms { number, .. } => (ContactChannelKind::Sms, number),
        };
        if address == "no@example.com" {
            return Ok(AddedChannel::Invalid);
        }
        self.lists().addresses.push(ContactChannel {
            channel_id: address.clone(),
            kind,
            address,
            is_opted_in: false,
        });
        Ok(AddedChannel::Added)
    }

    async fn resend_opt_in(&self, channel: ContactChannel) -> Result<()> {
        println!("sent another confirmation to {}", channel.address);
        Ok(())
    }

    async fn remove(&self, channel: ContactChannel) -> Result<()> {
        self.executor.timer(Duration::from_millis(900)).await;
        let mut lists = self.lists();
        lists
            .addresses
            .retain(|it| it.channel_id != channel.channel_id);
        Ok(())
    }
}

struct Demo {
    scene: Scene,
    server: Arc<Pretend>,
    center: Entity<PreferenceCenterView>,
    actions: mpsc::UnboundedSender<Map<String, Value>>,
    opted_in: bool,
    dark: bool,
}

impl Demo {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (actions, mut requested) = mpsc::unbounded();
        cx.spawn(async move |demo, cx| {
            while let Some(actions) = requested.next().await {
                println!("actions {actions:?}");
                let shown = demo.update(cx, |demo: &mut Self, cx| demo.set_opted_in(true, cx));
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
        let (server, center) = Self::open(Scene::Rich, &actions, window, cx);
        Self {
            scene: Scene::Rich,
            server,
            center,
            actions,
            opted_in: false,
            dark: Scheme::from(window.appearance()) == Scheme::Dark,
        }
    }

    fn open(
        scene: Scene,
        actions: &mpsc::UnboundedSender<Map<String, Value>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Arc<Pretend>, Entity<PreferenceCenterView>) {
        let executor = cx.background_executor().clone();
        let server = Arc::new(Pretend::new(scene, executor, actions.clone()));
        let images: ImageLoader = Arc::new(|_| Box::pin(async { Ok(BELL.to_vec()) }));
        let services = server.clone();
        let center = cx.new(|cx| PreferenceCenterView::new("rich", services, images, window, cx));
        window.focus(&center.focus_handle(cx), cx);
        (server, center)
    }

    fn show(&mut self, scene: Scene, window: &mut Window, cx: &mut Context<Self>) {
        self.scene = scene;
        (self.server, self.center) = Self::open(scene, &self.actions, window, cx);
        self.set_opted_in(self.opted_in, cx);
        self.set_dark(self.dark, cx);
    }

    fn set_opted_in(&mut self, opted_in: bool, cx: &mut Context<Self>) {
        self.opted_in = opted_in;
        let conditions = ConditionState {
            is_notification_opted_in: opted_in,
        };
        self.center
            .update(cx, |center, cx| center.set_conditions(conditions, cx));
        cx.notify();
    }

    fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.dark = dark;
        let theme = PreferenceCenterTheme {
            scheme: Some(if dark { Scheme::Dark } else { Scheme::Light }),
            ..PreferenceCenterTheme::default()
        };
        self.center
            .update(cx, |center, cx| center.set_theme(theme, cx));
        cx.notify();
    }

    /// What a new version of the definition on the server looks like from here.
    fn add_topic(&mut self, cx: &mut Context<Self>) {
        self.server.updated.store(true, Ordering::Relaxed);
        self.center.update(cx, |center, cx| center.refresh(cx));
    }
}

fn button(name: &'static str) -> Button {
    Button::new(name)
        .child(text!(name))
        .px_3()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x7f8794))
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scenes = Scene::ALL.map(|scene| {
            button(scene.name())
                .when(scene == self.scene, |button| button.bg(rgb(0x3f5b9b)))
                .on_click(cx.listener(move |demo, _, window, cx| demo.show(scene, window, cx)))
        });
        let notifications = Toggle::checkbox("notifications", self.opted_in)
            .child(text!("Notifications"))
            .on_change(cx.listener(|demo, on, _, cx| demo.set_opted_in(*on, cx)));
        let dark = Toggle::checkbox("dark", self.dark)
            .child(text!("Dark"))
            .on_change(cx.listener(|demo, on, _, cx| demo.set_dark(*on, cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .text_sm()
                    .bg(rgb(0x20242c))
                    .text_color(rgb(0xffffff))
                    .children(scenes)
                    .child(notifications)
                    .child(dark)
                    .child(
                        button("Add a topic")
                            .on_click(cx.listener(|demo, _, _, cx| demo.add_topic(cx))),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.center.clone()))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        airship_ui::init(cx);
        let bounds = Bounds::centered(None, size(px(620.), px(760.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Preference center".into()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let window = cx.open_window(options, |window, cx| cx.new(|cx| Demo::new(window, cx)));
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("the window did not open: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
