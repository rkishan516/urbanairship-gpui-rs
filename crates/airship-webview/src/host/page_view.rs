//! The view that shows the page of a message.

use std::rc::Rc;

use airship_gpui::{
    AirshipExt,
    layout::{
        model::Rgba,
        report::{Cause, LayoutContext, Resolution},
    },
    scene_view::{SceneView, SceneViewEvent},
};
use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedSender},
};
use gpui::{
    App, Context, IntoElement, Render, SharedString, Task, WeakEntity, Window, div, prelude::*, px,
};
use serde_json::Value;
use wry::{NewWindowResponse, PageLoadEvent, WebViewBuilder};

use super::{
    data_directory, nursery,
    surface::{Web, surface},
    window_of,
};
use crate::{
    CloseButton,
    bridge::PageEnvironment,
    content::Settings,
    page::{PageRequest, PageRules},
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
    scene: Option<WeakEntity<SceneView>>,
    rules: PageRules,
    page: Option<Rc<Web>>,
    close: Option<Rc<Web>>,
    is_close_at_left: bool,
    _work: Task<()>,
}

/// What the web views of a page tell its view.
enum Signal {
    /// The page at this address has loaded.
    Loaded(String),
    Said {
        source: String,
        message: String,
    },
    /// The page went to this address of the bridge.
    Commanded(String),
    /// The page wants this address in a window of its own.
    Opened(String),
    ClosePressed,
    Painted(bool),
}

impl PageView {
    /// `scene` is the message that shows the page, if that is known.
    pub(crate) fn new(
        url: String,
        scene: Option<WeakEntity<SceneView>>,
        close: Option<Close>,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_close_at_left = close.as_ref().is_some_and(|close| close.is_at_left);
        let work = if settings.rules.opens(&url) {
            Self::work(url, close, settings, window, cx)
        } else {
            tracing::warn!(url, "the allow-list does not let a message show this page");
            Task::ready(())
        };
        Self {
            scene,
            rules: settings.rules.clone(),
            page: None,
            close: None,
            is_close_at_left,
            _work: work,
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
                return;
            };
            let page = nursery::hatch(parent, data_directory.clone(), |builder| {
                page(builder, &url, &signals)
            });
            let page = match page {
                Ok(view) => {
                    let signals = signals.clone();
                    Web::new(view, parent, move |is_painted| {
                        signals.unbounded_send(Signal::Painted(is_painted)).ok();
                    })
                }
                Err(error) => {
                    tracing::warn!(%error, url, "a page could not be shown");
                    return;
                }
            };
            let kept = this.update(cx, |this, cx| {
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
                        let close = Web::new(view, parent, |_| {});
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

    fn hear(&mut self, signal: Signal, window: &mut Window, cx: &mut Context<Self>) {
        match signal {
            Signal::Loaded(address) => {
                let script = self.rules.bridge_script(&address, &environment(cx));
                if let (Some(script), Some(page)) = (script, &self.page) {
                    page.run(&script);
                }
            }
            Signal::Said { source, message } => self.answer(&source, &message, window, cx),
            Signal::Commanded(command) => {
                // As for a message of the page: the page that shows decides whether it counts.
                let source = self.page.as_ref().and_then(|page| page.address());
                if let Some(source) = source {
                    self.answer(&source, &command, window, cx);
                }
            }
            Signal::Opened(address) => self.tell_scene(SceneViewEvent::OpenUrl(address), cx),
            Signal::ClosePressed => self.dismiss(Resolution::UserDismissed, window, cx),
            Signal::Painted(true) => {
                if let Some(close) = &self.close {
                    close.raise();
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
                    let context = LayoutContext {
                        cause: Cause::User,
                        ..LayoutContext::default()
                    };
                    self.tell_scene(SceneViewEvent::RunActions { actions, context }, cx);
                }
                PageRequest::Answer(script) => {
                    if let Some(page) = &self.page {
                        page.run(&script);
                    }
                }
                PageRequest::SetNamedUser(id) => set_named_user(id, cx),
            }
        }
    }

    fn dismiss(&mut self, resolution: Resolution, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scene) = self.scene.as_ref().and_then(|scene| scene.upgrade()) else {
            tracing::warn!("a page asked to close a message that is not known");
            return;
        };
        scene.update(cx, |scene, cx| scene.dismiss(resolution, window, cx));
    }

    /// The scene tells the app, as for what happens in the scene itself.
    fn tell_scene(&mut self, event: SceneViewEvent, cx: &mut Context<Self>) {
        let Some(scene) = self.scene.as_ref().and_then(|scene| scene.upgrade()) else {
            tracing::warn!("a page asked for something, but its message is not known");
            return;
        };
        scene.update(cx, |_, cx| cx.emit(event));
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
            corner.child(surface(close, "close"))
        });
        div()
            .size_full()
            .relative()
            .children(self.page.as_ref().map(|page| surface(page, "page")))
            .children(close)
    }
}

fn page<'a>(
    builder: WebViewBuilder<'a>,
    url: &str,
    signals: &UnboundedSender<Signal>,
) -> WebViewBuilder<'a> {
    let (said, commanded) = (signals.clone(), signals.clone());
    let (opened, loaded) = (signals.clone(), signals.clone());
    builder
        .with_url(url)
        // What is behind shows until the page has painted, and where it has no background.
        .with_transparent(true)
        .with_ipc_handler(move |request| {
            let source = request.uri().to_string();
            let message = request.into_body();
            said.unbounded_send(Signal::Said { source, message }).ok();
        })
        .with_navigation_handler(move |address| {
            // The browser would ask the system for a program that opens such an address.
            let is_command = address.starts_with("uairship:");
            if is_command {
                commanded.unbounded_send(Signal::Commanded(address)).ok();
            }
            !is_command
        })
        .with_new_window_req_handler(move |address, _| {
            opened.unbounded_send(Signal::Opened(address)).ok();
            NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |event, address| {
            if matches!(event, PageLoadEvent::Finished) {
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

/// What a page may read about the app. Nothing before Airship runs.
fn environment(cx: &App) -> PageEnvironment {
    let Some(airship) = cx.try_airship() else {
        return PageEnvironment::default();
    };
    PageEnvironment {
        channel_id: airship.channel().id().map(|id| id.to_string()),
        app_key: Some(airship.config().app_key.clone()),
        named_user: airship.contact().named_user_id().map(|id| id.to_string()),
        ..PageEnvironment::default()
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
