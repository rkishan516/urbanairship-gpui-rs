//! Where a web view is made before it moves into a GPUI window.
//!
//! Making a WebView2 runs a message loop until the browser has answered. Under a GPUI window
//! that loop would run while GPUI holds the app, which freezes the app for that time and ends
//! the process when it happens during a paint. So a web view is made from the body of a task,
//! under a hidden window that GPUI does not know, and moves into the GPUI window afterwards.

use std::{
    cell::{Cell, OnceCell},
    error::Error,
    path::PathBuf,
};

use tao::{
    dpi::LogicalSize,
    event_loop::{DeviceEventFilter, EventLoop, EventLoopBuilder},
    platform::windows::{EventLoopBuilderExtWindows, WindowBuilderExtWindows},
    window::{Window, WindowBuilder},
};
use winsafe::{HWND, PostQuitMessage, co, prelude::Handle};
use wry::{WebContext, WebView, WebViewBuilder, WebViewExtWindows};

use super::start;

thread_local! {
    static EVENT_LOOP: OnceCell<EventLoop<()>> = const { OnceCell::new() };
    /// Whether the message that ends the app came while a web view was made.
    static QUITS: Cell<bool> = const { Cell::new(false) };
}

/// A web view that is still in its hidden window.
pub(crate) struct Hatchling {
    web: WebView,
    _nursery: Window,
}

/// Call it before the app can quit. The library that makes the hidden windows ends the process
/// when it starts while the message that ends the app is waiting.
pub(crate) fn open() {
    with_event_loop(|_| ());
}

/// Makes a web view and moves it into the window `parent`. See [`make`].
pub(crate) fn hatch(
    parent: isize,
    data_directory: Option<PathBuf>,
    configure: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>,
) -> Result<WebView, Box<dyn Error>> {
    let Hatchling { web, _nursery } = make(data_directory, configure)?;
    web.reparent(parent)?;
    Ok(web)
}

/// Makes a web view in a hidden window.
///
/// Call it from the body of a task on the main thread, with nothing of GPUI borrowed. GPUI
/// paints and hears the user until it returns, but all other tasks of the main thread stand
/// still, for about half a second and longer when the browser has to start.
pub(crate) fn make(
    data_directory: Option<PathBuf>,
    configure: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>,
) -> Result<Hatchling, Box<dyn Error>> {
    if QUITS.get() {
        // The tasks that wait to make a web view still run, and each would hold the app again.
        return Err("the app quits".into());
    }
    if let Some(directory) = &data_directory {
        let profile = start::profile(directory)?;
        start::check(&profile).map_err(|error| {
            format!(
                "no browser can keep its data in {}: {error}",
                profile.display()
            )
        })?;
    }
    let _watch = start::Watch::start()
        .inspect_err(|error| tracing::debug!(%error, "no watch over the browser that starts"));
    with_event_loop(|event_loop| {
        let nursery = WindowBuilder::new()
            .with_visible(false)
            .with_decorations(false)
            .with_focused(false)
            .with_drag_and_drop(false)
            .with_inner_size(LogicalSize::new(100., 100.))
            .build(event_loop)?;
        let mut context = WebContext::new(data_directory.clone());
        let made = configure(WebViewBuilder::new_with_web_context(&mut context))
            .with_focused(false)
            .with_visible(false)
            .build_as_child(&nursery);
        if let Err(wry::Error::WebView2Error(webview2_com::Error::TaskCanceled)) = &made {
            // The app quits. The wait for the browser took the message that says so.
            QUITS.set(true);
            let_browser_start(data_directory, &nursery);
            PostQuitMessage(0);
        }
        Ok(Hatchling {
            web: made?,
            _nursery: nursery,
        })
    })
}

/// How long an app that quits waits for a browser that it has started, however many web views it
/// was about to make.
const LAST_WAIT_MS: u32 = 10_000;

/// Returns when the browser runs. The library starts it as a program that stands still at first,
/// and nobody would wake or end that program after an app that quits in between.
fn let_browser_start(data_directory: Option<PathBuf>, nursery: &Window) {
    let limit = match HWND::NULL.SetTimer(0, LAST_WAIT_MS, Some(end_wait)) {
        Ok(limit) => limit,
        Err(error) => {
            tracing::warn!(%error, "the app quits without a wait for the browser");
            return;
        }
    };
    // The web view that was to be made is lost with its wait, but the browser is the same.
    let mut context = WebContext::new(data_directory);
    let made = WebViewBuilder::new_with_web_context(&mut context)
        .with_focused(false)
        .with_visible(false)
        .build_as_child(nursery);
    if let Err(error) = made {
        tracing::warn!(%error, "the app quits while its browser still starts");
    }
    if let Err(error) = HWND::NULL.KillTimer(limit) {
        tracing::debug!(%error, "the limit of the wait for the browser was over");
    }
}

/// A message that ends the app ends the wait for a web view too.
extern "system" fn end_wait(_: HWND, _: co::WM, _: usize, _: u32) {
    PostQuitMessage(0);
}

fn with_event_loop<T>(act: impl FnOnce(&EventLoop<()>) -> T) -> T {
    EVENT_LOOP.with(|event_loop| {
        let event_loop = event_loop.get_or_init(|| {
            // GPUI has chosen how the process scales already.
            let event_loop = EventLoopBuilder::new()
                .with_any_thread(true)
                .with_dpi_aware(false)
                .build();
            event_loop.set_device_event_filter(DeviceEventFilter::Always);
            event_loop
        });
        act(event_loop)
    })
}
