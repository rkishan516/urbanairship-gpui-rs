//! The view that plays the video of a scene.

use std::{borrow::Cow, rc::Rc};

use airship_gpui::{
    layout::model::MediaFit,
    scene_view::{SceneViewEvent, VideoPlayer},
};
use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedSender},
};
use gpui::{Context, IntoElement, Render, Subscription, Task, Window, div, prelude::*};
use wry::{
    NewWindowResponse, PageLoadEvent, WebViewBuilder,
    http::{Response, StatusCode, header::CONTENT_TYPE},
};

use super::{
    data_directory,
    input::Input,
    nursery,
    surface::{Holes, Web, surface},
    window_of,
};
use crate::{
    content::Settings,
    guest::{GuestEvent, GuestMark},
    page,
    player::{Player, PlayerEvent, PlayerSettings, Screening, Step, parse_event},
};

/// The player page has an address of its own, because YouTube plays nothing in a page without
/// one. The browser of Windows knows `airship://localhost/player` by this one only.
const PLAYER_PAGE: &str = "http://airship.localhost/player";
const PLAYER_ORIGIN: &str = "http://airship.localhost/";

pub(crate) struct VideoView {
    video: VideoPlayer,
    screening: Screening,
    /// An address that is shown as the page it is says nothing about its video.
    is_page: bool,
    web: Option<Rc<Web>>,
    input: Input,
    browser: Task<()>,
    _work: Task<()>,
    _watch: Option<Subscription>,
}

/// What the web view of a video tells its view.
enum Signal {
    Said {
        source: String,
        message: String,
    },
    Loaded,
    Guest(GuestEvent),
    /// The player wants this address in a window of its own.
    Opened(String),
    Painted(bool),
}

impl VideoView {
    pub(crate) fn new(
        video: VideoPlayer,
        player: &Player,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let options = PlayerSettings::of(&video.options);
        let fit = if video.is_background {
            MediaFit::CenterCrop
        } else {
            video.fit
        };
        let page = player.page(options, fit);
        let takes_mouse = player.takes_mouse(options);
        video.loading(window, cx);
        let watch = video.scene.upgrade().map(|scene| {
            cx.observe_in(&scene, window, |this, _, window, cx| {
                let wish = this.video.playback(cx);
                let mut steps = this.screening.paused(this.video.is_held(cx), wish);
                steps.extend(this.screening.asked(wish));
                this.take(steps, window, cx);
            })
        });
        Self {
            screening: Screening::new(player, options),
            is_page: page.is_none(),
            web: None,
            input: Input::new(takes_mouse, |this: &Self| this.web.as_ref(), window, cx),
            _work: Self::work(video.url.clone(), page, takes_mouse, settings, window, cx),
            browser: Task::ready(()),
            _watch: watch,
            video,
        }
    }

    /// `page` is the player page, or `None` to show `url` as the page it is.
    fn work(
        url: String,
        page: Option<String>,
        takes_mouse: bool,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let parent = window_of(window);
        let data_directory = data_directory(settings);
        let (signals, mut heard) = mpsc::unbounded();
        cx.spawn_in(window, async move |this, cx| {
            let address = match page {
                Some(_) => PLAYER_PAGE.to_owned(),
                None => url.clone(),
            };
            let made = match parent {
                Some(parent) => nursery::hatch(parent, data_directory, |builder| {
                    player(builder, page, &signals)
                })
                .map(|view| {
                    let signals = signals.clone();
                    Web::new(view, parent, Some(address), move |is_painted| {
                        signals.unbounded_send(Signal::Painted(is_painted)).ok();
                    })
                }),
                None => Err("the window has no handle".into()),
            };
            let kept = this.update_in(cx, |this, window, cx| match made {
                Ok(web) => {
                    if !takes_mouse {
                        web.ignore_mouse();
                    }
                    let ended = web.clone().ended(cx.background_executor().clone());
                    this.browser = cx.spawn_in(window, async move |this, cx| {
                        ended.await;
                        this.update_in(cx, Self::browser_ended).ok();
                    });
                    this.web = Some(web);
                    cx.notify();
                    true
                }
                Err(error) => {
                    let url = page::for_log(&url);
                    tracing::warn!(%error, url, "a video could not be shown");
                    // Nothing else would end the wait of the scene.
                    this.video.ready(window, cx);
                    false
                }
            });
            if !kept.unwrap_or(false) {
                return;
            }
            while let Some(signal) = heard.next().await {
                let done = this.update_in(cx, |this, window, cx| this.hear(signal, window, cx));
                if done.is_err() {
                    break;
                }
            }
        })
    }

    /// The place of the video is empty from now on, and the scene goes on without it.
    fn browser_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        tracing::warn!("the browser that played a video has ended");
        self.web = None;
        self.video.set_playing(false, window, cx);
        self.video.ready(window, cx);
        cx.notify();
    }

    fn hear(&mut self, signal: Signal, window: &mut Window, cx: &mut Context<Self>) {
        let wish = self.video.playback(cx);
        let steps = match signal {
            Signal::Said { source, message } => {
                // A page that the player went to does not speak for the video.
                if !source.starts_with(PLAYER_ORIGIN) {
                    return;
                }
                let Some(event) = parse_event(&message) else {
                    return;
                };
                if let PlayerEvent::Failed(reason) = &event {
                    tracing::warn!(
                        reason,
                        url = page::for_log(&self.video.url),
                        "a video does not play"
                    );
                }
                self.screening.heard(&event, wish)
            }
            Signal::Loaded => {
                if let Some(web) = &self.web {
                    web.loaded();
                }
                if !self.is_page {
                    return;
                }
                vec![Step::TellReady]
            }
            Signal::Guest(event) => {
                let web = self.web.clone();
                let address = web.and_then(|web| self.input.hear(event, &web, window, cx));
                return self.open(address, cx);
            }
            Signal::Opened(address) => {
                let address = self.input.opened(address);
                return self.open(address, cx);
            }
            Signal::Painted(is_painted) => {
                if is_painted && let Some(web) = &self.web {
                    self.input.shown(web, window);
                }
                self.screening.shown(is_painted, wish)
            }
        };
        self.take(steps, window, cx);
    }

    /// The scene tells the app, as for a link of its own.
    fn open(&self, address: Option<String>, cx: &mut Context<Self>) {
        if let (Some(address), Some(scene)) = (address, self.video.scene.upgrade()) {
            scene.update(cx, |_, cx| cx.emit(SceneViewEvent::OpenUrl(address)));
        }
    }

    fn take(&mut self, steps: Vec<Step>, window: &mut Window, cx: &mut Context<Self>) {
        for step in steps {
            match step {
                Step::Ask(command) => {
                    if let Some(web) = &self.web {
                        web.run(&command.script());
                    }
                }
                Step::TellReady => self.video.ready(window, cx),
                Step::TellPlaying(is_playing) => self.video.set_playing(is_playing, window, cx),
                Step::TellMuted(is_muted) => self.video.set_muted(is_muted, window, cx),
            }
        }
    }
}

impl Render for VideoView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let place = &self.video.place;
        let web = self.web.as_ref();
        div()
            .track_focus(self.input.focus())
            .size_full()
            .children(web.map(|web| surface(web, "video", place, Holes::Covers)))
    }
}

fn player<'a>(
    builder: WebViewBuilder<'a>,
    page: Option<String>,
    signals: &UnboundedSender<Signal>,
) -> WebViewBuilder<'a> {
    let (said, opened, loaded) = (signals.clone(), signals.clone(), signals.clone());
    let mark = GuestMark::random();
    let builder = builder
        .with_initialization_script_for_main_only(mark.script(), false)
        // What the scene draws behind shows around a video that does not fill its place.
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
        .with_new_window_req_handler(move |address, _| {
            opened.unbounded_send(Signal::Opened(address)).ok();
            NewWindowResponse::Deny
        })
        .with_on_page_load_handler(move |event, _| {
            if matches!(event, PageLoadEvent::Finished) {
                loaded.unbounded_send(Signal::Loaded).ok();
            }
        });
    match page {
        Some(page) => builder
            .with_custom_protocol("airship".into(), move |_, request| {
                serve(&page, request.uri().path())
            })
            // The player page stays where it is.
            .with_navigation_handler(|address| address.starts_with(PLAYER_ORIGIN)),
        None => builder,
    }
}

fn serve(page: &str, path: &str) -> Response<Cow<'static, [u8]>> {
    let (status, body) = if path == "/player" {
        (StatusCode::OK, page.as_bytes().to_vec())
    } else {
        (StatusCode::NOT_FOUND, Vec::new())
    };
    let mut response = Response::new(Cow::Owned(body));
    *response.status_mut() = status;
    let html = wry::http::HeaderValue::from_static("text/html; charset=utf-8");
    response.headers_mut().insert(CONTENT_TYPE, html);
    response
}
