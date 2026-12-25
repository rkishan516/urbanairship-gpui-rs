//! Web views on Windows: child windows of WebView2 inside the GPUI window.

mod curtain;
mod input;
mod nursery;
mod page_view;
mod start;
mod surface;
mod video_view;

use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

use airship_gpui::scene_view::{HostPlace, VideoPlayer};
use gpui::{AnyView, App, AppContext, SharedString, Window};

use self::{
    page_view::{Close, PageView},
    video_view::VideoView,
};
use crate::{close_button, content::Settings, page, player::Player};

/// How long the browser waits for the message that it was started for.
const EARLY: Duration = Duration::from_secs(30);

pub(crate) struct Host {
    /// Whether a web view that nobody sees keeps the browser running.
    is_early: Rc<Cell<bool>>,
}

impl Host {
    /// `None` without the WebView2 runtime.
    pub(crate) fn start(_: &mut App) -> Option<Self> {
        if let Err(error) = wry::webview_version() {
            tracing::warn!(%error, "no WebView2 runtime, so web pages stay out of the window");
            return None;
        }
        nursery::open();
        Some(Self {
            is_early: Rc::default(),
        })
    }

    /// Starts the browser, so that the wait for it falls before a message shows.
    pub(crate) fn prepare(&self, settings: &Settings, cx: &mut App) {
        if self.is_early.replace(true) {
            return;
        }
        let is_early = self.is_early.clone();
        let data_directory = data_directory(settings);
        cx.spawn(async move |cx| {
            match nursery::make(data_directory, |builder| builder) {
                Ok(_kept) => cx.background_executor().timer(EARLY).await,
                Err(error) => tracing::warn!(%error, "the browser did not start early"),
            }
            is_early.set(false);
        })
        .detach();
    }

    /// The view for the page at `url` that the scene of `place` asks for.
    pub(crate) fn page(
        &self,
        url: String,
        place: HostPlace,
        dismiss: SharedString,
        settings: &Rc<Settings>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let close = place.scene().upgrade().and_then(|scene| {
            let state = scene.read(cx).state();
            Some(Close {
                button: close_button(state, &url)?,
                label: dismiss,
                is_at_left: state.environment().is_rtl(),
            })
        });
        cx.new(|cx| PageView::new(url, place, close, settings, window, cx))
            .into()
    }

    /// The view that plays `video`. `None` for what is no video, and for an address that is to
    /// show as a page although the allow-list keeps messages from it.
    pub(crate) fn video(
        &self,
        video: VideoPlayer,
        settings: &Rc<Settings>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView> {
        let player = Player::of(video.media_type, &video.url)?;
        if let Player::Page { url } = &player
            && !settings.rules.opens(url)
        {
            let url = page::for_log(url);
            tracing::warn!(url, "the allow-list does not let a scene show this page");
            return None;
        }
        let view = cx.new(|cx| VideoView::new(video, &player, settings, window, cx));
        Some(view.into())
    }
}

fn window_of(window: &Window) -> Option<isize> {
    // Not at the top: for `&mut Window` the method of this trait would hide GPUI's own.
    use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// WebView2 would otherwise write beside the program, where a user may not write.
fn data_directory(settings: &Settings) -> Option<PathBuf> {
    settings.data_directory.clone().or_else(|| {
        let local = std::env::var_os("LOCALAPPDATA")?;
        let program = std::env::current_exe().ok()?;
        Some(
            PathBuf::from(local)
                .join(program.file_stem()?)
                .join("WebView2"),
        )
    })
}
