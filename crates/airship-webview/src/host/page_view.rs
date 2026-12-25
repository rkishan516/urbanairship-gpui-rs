//! The view that shows the page of a message.

use std::{cell::RefCell, rc::Rc};

use airship_gpui::{
    AirshipExt, ShownMessage,
    layout::{
        model::Rgba,
        report::{Cause, LayoutContext, Resolution},
    },
    message_of,
    scene_view::{HostPlace, SceneViewEvent},
};
use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedSender},
};
use gpui::{App, Context, IntoElement, Render, SharedString, Task, Window, div, prelude::*, px};
use serde_json::{Map, Value, json};
use wry::{NewWindowResponse, PageLoadEvent, WebViewBuilder};

use super::{
    data_directory,
    input::Input,
    nursery,
    surface::{Holes, Web, surface},
    window_of,
};
use crate::{
    CloseButton,
    bridge::PageEnvironment,
    content::Settings,
    guest::{GuestEvent, GuestMark},
    page::{self, ActionCall, PageRequest, PageRules, Visit},
    script,
};

/// The close button of an older HTML message. The scene draws it too, but under the page.
pub(crate) struct Close {
    pub(crate) button: CloseButton,
    pub(crate) label: SharedString,
    pub(crate) is_at_left: bool,
}

/// The side of the square that the scene gives the close button.
const CLOSE_SIZE: f32 = 48.;

pub(crate) struct PageView {
    place: HostPlace,
    rules: PageRules,
    page: Option<Rc<Web>>,
    close: Option<Rc<Web>>,
    input: Input,
    is_close_at_left: bool,
    holes: Holes,
    _work: Task<()>,
    watch: Task<()>,
}

/// What the web views of a page tell its view.
enum Signal {
    /// The page at this address has loaded.
    Loaded(String),
    /// The document at `source` posted this, or went to this address of the bridge.
    Said {
        source: String,
        message: String,
    },
    Guest(GuestEvent),
    /// The page wants this address in a window of its own.
    Opened(String),
    ClosePressed,
    Painted(bool),
}

impl PageView {
    pub(crate) fn new(
        url: String,
        place: HostPlace,
        close: Option<Close>,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_close_at_left = close.as_ref().is_some_and(|close| close.is_at_left);
        let holes = if close.is_some() {
            Holes::Layers
        } else {
            Holes::Covers
        };
        Self {
            place,
            holes,
            rules: settings.rules.clone(),
            page: None,
            close: None,
            input: Input::new(true, |this: &Self| this.page.as_ref(), window, cx),
            is_close_at_left,
            _work: Self::work(url, close, settings, window, cx),
            watch: Task::ready(()),
        }
    }

    fn work(
        url: String,
        close: Option<Close>,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let parent = window_of(window);
        let data_directory = data_directory(settings);
        let (signals, mut heard) = mpsc::unbounded();
        cx.spawn_in(window, async move |this, cx| {
            let Some(parent) = parent else {
                tracing::warn!("a page could not be shown, because its window was not found");
                this.update_in(cx, Self::end_without_page).ok();
                return;
            };
            let page = nursery::hatch(parent, data_directory.clone(), |builder| {
                page(builder, &signals)
            });
            let page = match page {
                Ok(view) => {
                    let signals = signals.clone();
                    Web::new(view, parent, Some(url), move |is_painted| {
                        signals.unbounded_send(Signal::Painted(is_painted)).ok();
                    })
                }
                Err(error) => {
                    let url = page::for_log(&url);
                    tracing::warn!(%error, url, "a page could not be shown");
                    this.update_in(cx, Self::end_without_page).ok();
                    return;
                }
            };
            let kept = this.update_in(cx, |this, window, cx| {
                this.watch = cx.spawn_in(window, {
                    let ended = page.clone().ended(cx.background_executor().clone());
                    async move |this, cx| {
                        ended.await;
                        tracing::warn!("the browser that showed a page has ended");
                        this.update_in(cx, Self::end_without_page).ok();
                    }
                });
                this.page = Some(page);
                cx.notify();
            });
            if kept.is_err() {
                return;
            }
            if let Some(close) = close {
                let made = nursery::hatch(parent, data_directory, |builder| {
                    close_button(builder, &close, &signals)
                });
                match made {
                    Ok(view) => {
                        let close = Web::new(view, parent, None, |_| {});
                        close.raise();
                        let kept = this.update(cx, |this, cx| {
                            this.close = Some(close);
                            cx.notify();
                        });
                        if kept.is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the close button of a page could not be shown");
                    }
                }
            }
            while let Some(signal) = heard.next().await {
                let done = this.update_in(cx, |this, window, cx| this.hear(signal, window, cx));
                if done.is_err() {
                    break;
                }
            }
        })
    }

    /// Without its page a message is nothing, and its close button was a web view too. A scene
    /// around a page stays, with an empty place in it.
    fn end_without_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page = None;
        self.close = None;
        cx.notify();
        let scene = self.place.scene().upgrade();
        if scene.is_some_and(|scene| scene.read(cx).state().layout().legacy.is_some()) {
            self.dismiss(Resolution::UserDismissed, window, cx);
        }
    }

    fn hear(&mut self, signal: Signal, window: &mut Window, cx: &mut Context<Self>) {
        match signal {
            Signal::Loaded(address) => {
                if let Some(page) = &self.page {
                    page.loaded();
                }
                let environment = environment(message_of(self.place.scene(), cx), cx);
                if let Some(script) = self.rules.bridge_script(&address, &environment) {
                    self.run(&script);
                }
            }
            Signal::Said { source, message } => self.answer(&source, &message, window, cx),
            Signal::Guest(event) => {
                let page = self.page.clone();
                let address = page.and_then(|page| self.input.hear(event, &page, window, cx));
                self.open(address, cx);
            }
            Signal::Opened(address) => {
                let address = self.input.opened(address);
                self.open(address, cx);
            }
            Signal::ClosePressed => self.dismiss(Resolution::UserDismissed, window, cx),
            Signal::Painted(true) => {
                if let Some(close) = &self.close {
                    close.raise();
                }
                if let Some(page) = &self.page {
                    self.input.shown(page, window);
                }
            }
            Signal::Painted(false) => {}
        }
    }

    fn answer(&mut self, source: &str, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        for request in self.rules.requests(source, message) {
            match request {
                PageRequest::Dismiss(resolution) => self.dismiss(resolution, window, cx),
                PageRequest::RunActions(actions) => {
                    let context = by_the_user();
                    self.tell_scene(SceneViewEvent::RunActions { actions, context }, cx);
                }
                PageRequest::RunAction(call) => self.run_action(call, cx),
                PageRequest::Answer(script) => self.run(&script),
                PageRequest::SetNamedUser(id) => set_named_user(id, cx),
            }
        }
    }

    fn run_action(&mut self, call: ActionCall, cx: &mut Context<Self>) {
        let actions = Map::from_iter([(call.name.clone(), call.argument.clone())]);
        let context = by_the_user();
        let Some(message) = message_of(self.place.scene(), cx) else {
            self.tell_scene(SceneViewEvent::RunActions { actions, context }, cx);
            self.run(&call.answer(None));
            return;
        };
        let outcomes = message.session.run_actions_for_outcomes(&actions, &context);
        cx.spawn(async move |this, cx| {
            let outcomes = outcomes.await;
            let answer = call.answer(outcomes.first().map(|(_, outcome)| outcome));
            this.update(cx, |this, _| this.run(&answer)).ok();
        })
        .detach();
    }

    fn run(&self, script: &str) {
        if let Some(page) = &self.page {
            page.run(script);
        }
    }

    fn dismiss(&mut self, resolution: Resolution, window: &mut Window, cx: &mut Context<Self>) {
        let scene = self.place.scene();
        scene
            .update(cx, |scene, cx| scene.dismiss(resolution, window, cx))
            .ok();
    }

    fn open(&mut self, address: Option<String>, cx: &mut Context<Self>) {
        if let Some(address) = address {
            self.tell_scene(SceneViewEvent::OpenUrl(address), cx);
        }
    }

    /// The scene tells the app, as for what happens in the scene itself.
    fn tell_scene(&mut self, event: SceneViewEvent, cx: &mut Context<Self>) {
        self.place.scene().update(cx, |_, cx| cx.emit(event)).ok();
    }
}

impl Render for PageView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let close = self.close.as_ref().map(|close| {
            let corner = div().absolute().top_0().size(px(CLOSE_SIZE));
            let corner = if self.is_close_at_left {
                corner.left_0()
            } else {
                corner.right_0()
            };
            corner.child(surface(close, "close", &self.place, Holes::Layers).without_shades())
        });
        div()
            .track_focus(self.input.focus())
            .size_full()
            .relative()
            .children(
                self.page
                    .as_ref()
                    .map(|page| surface(page, "page", &self.place, self.holes)),
            )
            .children(close)
    }
}

fn page<'a>(builder: WebViewBuilder<'a>, signals: &UnboundedSender<Signal>) -> WebViewBuilder<'a> {
    let (said, commanded) = (signals.clone(), signals.clone());
    let (opened, loaded) = (signals.clone(), signals.clone());
    let mark = GuestMark::random();
    let begun = Rc::new(RefCell::new(Visit::default()));
    let visit = begun.clone();
    builder
        .with_initialization_script_for_main_only(mark.script(), false)
        // What is behind shows until the page has painted, and where it has no background.
        .with_transparent(true)
        .with_ipc_handler(move |request| {
            let source = request.uri().to_string();
            let message = request.into_body();
            let signal = match mark.read(&message) {
                Some(event) => Signal::Guest(event),
                None => Signal::Said { source, message },
            };
            said.unbounded_send(signal).ok();
        })
        .with_navigation_handler(move |address| {
            // The browser would ask the system for a program that opens such an address.
            let is_command = address.starts_with("uairship:");
            let visit = visit.borrow();
            if is_command && let Some(source) = visit.source() {
                let (source, message) = (source.to_owned(), address);
                let command = Signal::Said { source, message };
                commanded.unbounded_send(command).ok();
            }
            !is_command
        })
        .with_new_window_req_handler(move |address, _| {
            opened.unbounded_send(Signal::Opened(address)).ok();
            NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |event, address| match event {
            PageLoadEvent::Started => begun.borrow_mut().began(address),
            PageLoadEvent::Finished => {
                loaded.unbounded_send(Signal::Loaded(address)).ok();
            }
        })
}

fn close_button<'a>(
    builder: WebViewBuilder<'a>,
    close: &Close,
    signals: &UnboundedSender<Signal>,
) -> WebViewBuilder<'a> {
    let pressed = signals.clone();
    builder
        .with_html(close_page(close))
        .with_transparent(true)
        .with_ipc_handler(move |_| {
            pressed.unbounded_send(Signal::ClosePressed).ok();
        })
}

/// Looks as the scene draws the button: a cross of 12 pixels in a square of 48, on a disc of 28.
fn close_page(close: &Close) -> String {
    let CloseButton { icon, plate } = close.button;
    let plate = plate.map_or_else(String::new, |plate| {
        format!("<i style=\"background: {}\"></i>", color(plate))
    });
    let icon = color(icon);
    let label = script::literal(&Value::String(close.label.to_string()));
    format!(
        r##"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
html, body {{ margin: 0; width: 100%; height: 100%; overflow: hidden; background: transparent; }}
button {{ position: fixed; inset: 0; margin: 0; padding: 0; border: 0; background: transparent;
  cursor: pointer; }}
i {{ position: absolute; left: 10px; top: 10px; width: 28px; height: 28px; border-radius: 14px; }}
svg {{ position: absolute; left: 18px; top: 18px; width: 12px; height: 12px; }}
</style>
</head>
<body>
<button>{plate}<svg viewBox="0 0 24 24"><path d="M5 5L19 19M19 5L5 19" fill="none" stroke="{icon}" stroke-width="2"/></svg></button>
<script>
const button = document.querySelector("button");
button.setAttribute("aria-label", {label});
button.addEventListener("click", () => window.ipc.postMessage("close"));
</script>
</body>
</html>
"##
    )
}

fn color(color: Rgba) -> String {
    let Rgba {
        red,
        green,
        blue,
        alpha,
    } = color;
    format!("rgba({red}, {green}, {blue}, {alpha})")
}

/// The kind of device that a channel of this SDK has.
const DEVICE_MODEL: &str = "desktop";

/// What a page may read about the app and its message.
fn environment(message: Option<ShownMessage>, cx: &App) -> PageEnvironment {
    let airship = cx.try_airship();
    let message = message.map(|message| message.details);
    let extras = message.as_ref().map(|message| message.extras.clone());
    PageEnvironment {
        device_model: Some(DEVICE_MODEL.into()),
        channel_id: airship.and_then(|it| Some(it.channel().id()?.to_string())),
        app_key: airship.map(|it| it.config().app_key.clone()),
        named_user: airship.and_then(|it| Some(it.contact().named_user_id()?.to_string())),
        message_id: message.as_ref().map(|message| message.id.clone()),
        message_title: message.map(|message| message.name),
        // A page reads a field of them without a look at whether there are any.
        message_extras: extras.map(|extras| extras.unwrap_or_else(|| json!({}))),
    }
}

fn by_the_user() -> LayoutContext {
    LayoutContext {
        cause: Cause::User,
        ..LayoutContext::default()
    }
}

fn set_named_user(id: Option<String>, cx: &mut Context<PageView>) {
    let Some(airship) = cx.try_airship().cloned() else {
        tracing::warn!("a page set the named user, but Airship does not run");
        return;
    };
    cx.spawn(async move |_, _| {
        let contact = airship.contact();
        let done = match &id {
            Some(id) => contact.identify(id).await,
            None => contact.reset().await,
        };
        if let Err(error) = done {
            tracing::warn!(%error, "the named user that a page set was not kept");
        }
    })
    .detach();
}
