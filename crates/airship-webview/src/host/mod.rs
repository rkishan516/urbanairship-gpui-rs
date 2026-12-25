//! Web views on Windows: child windows of WebView2 inside the GPUI window.

mod nursery;
mod page_view;
mod surface;
mod video_view;

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use airship_gpui::{
    layout::model::{AirshipLayout, ViewKind},
    scene_view::{SceneView, VideoPlayer},
};
use gpui::{
    AnyView, App, AppContext, Entity, SharedString, Subscription, WeakEntity, Window, WindowId,
};

use self::{
    page_view::{Close, PageView},
    video_view::VideoView,
};
use crate::{close_button, content::Settings, player::Player};

pub(crate) struct Host {
    scenes: Rc<RefCell<Vec<Known>>>,
    _watch: Subscription,
}

/// A scene and the window it was made for.
struct Known {
    window: Option<WindowId>,
    scene: WeakEntity<SceneView>,
}

impl Host {
    /// `None` without the WebView2 runtime.
    pub(crate) fn start(cx: &mut App) -> Option<Self> {
        if let Err(error) = wry::webview_version() {
            tracing::warn!(%error, "no WebView2 runtime, so web pages stay out of the window");
            return None;
        }
        let scenes: Rc<RefCell<Vec<Known>>> = Rc::default();
        let watch = cx.observe_new({
            let scenes = scenes.clone();
            move |_: &mut SceneView, window, cx| {
                let mut scenes = scenes.borrow_mut();
                scenes.retain(|known| known.scene.is_upgradable());
                scenes.push(Known {
                    window: window.map(|window| window.window_handle().window_id()),
                    scene: cx.weak_entity(),
                });
            }
        });
        Some(Self {
            scenes,
            _watch: watch,
        })
    }

    /// The view for the page at `url` that a scene of `window` asks for.
    pub(crate) fn page(
        &self,
        url: String,
        dismiss: SharedString,
        settings: &Rc<Settings>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let scene = self.scene_with(&url, window, cx);
        let close = scene.as_ref().and_then(|scene| {
            let state = scene.read(cx).state();
            Some(Close {
                button: close_button(state, &url)?,
                label: dismiss,
                is_at_left: state.environment().is_rtl(),
            })
        });
        let scene = scene.map(|scene| scene.downgrade());
        cx.new(|cx| PageView::new(url, scene, close, settings, window, cx))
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
            tracing::warn!(url, "the allow-list does not let a scene show this page");
            return None;
        }
        let view = cx.new(|cx| VideoView::new(video, &player, settings, window, cx));
        Some(view.into())
    }

    /// The scene that asks for the page at `url`. The scene does not say which one it is, so
    /// this is the newest scene of the window that has such a page.
    fn scene_with(&self, url: &str, window: &Window, cx: &App) -> Option<Entity<SceneView>> {
        let here = Some(window.window_handle().window_id());
        let mut scenes = self.scenes.borrow_mut();
        scenes.retain(|known| known.scene.is_upgradable());
        let with_page = |known: &Known| {
            let scene = known.scene.upgrade()?;
            has_page(scene.read(cx).state().layout(), url).then_some(scene)
        };
        let newest = scenes.iter().rev();
        newest
            .clone()
            .filter(|known| known.window == here)
            .find_map(with_page)
            .or_else(|| newest.clone().find_map(with_page))
    }
}

fn has_page(layout: &AirshipLayout, url: &str) -> bool {
    let mut has_page = false;
    layout.view.walk(&mut |view| {
        has_page |= matches!(&view.kind, ViewKind::WebView(page) if page.url == url);
    });
    has_page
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
