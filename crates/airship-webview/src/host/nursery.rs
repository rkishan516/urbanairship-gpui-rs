//! Where a web view is made before it moves into a GPUI window.
//!
//! Making a WebView2 runs a message loop until the browser has answered. Under a GPUI window
//! that loop would run while GPUI holds the app, which freezes the app for that time and ends
//! the process when it happens during a paint. So a web view is made from the body of a task,
//! under a hidden window that GPUI does not know, and moves into the GPUI window afterwards.

use std::{cell::OnceCell, error::Error, path::PathBuf};

use tao::{
    dpi::LogicalSize,
    event_loop::{DeviceEventFilter, EventLoop, EventLoopBuilder},
    platform::windows::{EventLoopBuilderExtWindows, WindowBuilderExtWindows},
    window::{Window, WindowBuilder},
};
use winsafe::PostQuitMessage;
use wry::{WebContext, WebView, WebViewBuilder, WebViewExtWindows};

thread_local! {
    static EVENT_LOOP: OnceCell<EventLoop<()>> = const { OnceCell::new() };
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
    with_event_loop(|event_loop| {
        let nursery = WindowBuilder::new()
            .with_visible(false)
            .with_decorations(false)
            .with_focused(false)
            .with_drag_and_drop(false)
            .with_inner_size(LogicalSize::new(100., 100.))
            .build(event_loop)?;
        let mut context = WebContext::new(data_directory);
        let made = configure(WebViewBuilder::new_with_web_context(&mut context))
            .with_focused(false)
            .with_visible(false)
            .build_as_child(&nursery);
        if let Err(wry::Error::WebView2Error(webview2_com::Error::TaskCanceled)) = &made {
            // The app quits. The wait for the browser took the message that says so.
            PostQuitMessage(0);
        }
        Ok(Hatchling {
            web: made?,
            _nursery: nursery,
        })
    })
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
