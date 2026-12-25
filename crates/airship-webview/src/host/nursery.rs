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
    window::WindowBuilder,
};
use wry::{WebContext, WebView, WebViewBuilder, WebViewExtWindows};

thread_local! {
    static EVENT_LOOP: OnceCell<EventLoop<()>> = const { OnceCell::new() };
}

/// Makes a web view and moves it into the window `parent`.
///
/// Call it from the body of a task on the main thread, with nothing of GPUI borrowed. Other
/// tasks of the app may run before it returns.
pub(crate) fn hatch(
    parent: isize,
    data_directory: Option<PathBuf>,
    configure: impl for<'a> FnOnce(WebViewBuilder<'a>) -> WebViewBuilder<'a>,
) -> Result<WebView, Box<dyn Error>> {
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
        let nursery = WindowBuilder::new()
            .with_visible(false)
            .with_decorations(false)
            .with_focused(false)
            .with_drag_and_drop(false)
            .with_inner_size(LogicalSize::new(100., 100.))
            .build(event_loop)?;
        let mut context = WebContext::new(data_directory);
        let web = configure(WebViewBuilder::new_with_web_context(&mut context))
            .with_focused(false)
            .with_visible(false)
            .build_as_child(&nursery)?;
        web.reparent(parent)?;
        Ok(web)
    })
}
