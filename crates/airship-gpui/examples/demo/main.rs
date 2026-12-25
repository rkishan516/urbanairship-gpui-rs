//! Every part of the SDK, to try by hand: `cargo run -p airship-gpui --example demo`.
//!
//! It talks to a mock Airship server inside the process, whose requests show at the right, so it
//! needs no account and nothing leaves the computer.
//!
//! To talk to Airship instead, set `AIRSHIP_APP_KEY` and `AIRSHIP_TOKEN`, and if needed
//! `AIRSHIP_SITE=eu`, `AIRSHIP_VAPID_KEY`, `AIRSHIP_PREFERENCE_CENTER` and
//! `AIRSHIP_EMBEDDED_ID`. The channel is kept between runs in `airship-gpui-demo-<hash of the app
//! key>` in the temporary directory of the system.
//!
//! With `--system-notifications` pushes go to the system instead of the window.

mod backend;
mod inspector;
mod journal;
mod kit;
mod pages;
mod shell;
mod themes;

use std::error::Error;

use airship_gpui::Notifications;
use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use backend::Backend;
use journal::Journal;
use shell::Shell;

fn main() -> Result<(), Box<dyn Error>> {
    let mut backend = Backend::from_environment()?;
    backend.options = backend
        .options
        .preference_center_theme(themes::preference_center());
    backend.options = if std::env::args().any(|it| it == "--system-notifications") {
        backend
            .options
            .system_notifications("example.tidewater.demo", "Tidewater")
    } else {
        backend.options.notifications(Notifications::InApp)
    };
    gpui_platform::application().run(|cx: &mut App| {
        if let Err(error) = open(backend, cx) {
            eprintln!("Airship did not start: {error}");
            cx.quit();
        }
    });
    Ok(())
}

fn open(backend: Backend, cx: &mut App) -> airship_gpui::Result<()> {
    let Backend {
        options,
        world,
        requests,
    } = backend;
    let airship = airship_gpui::init(options, cx)?;
    cx.set_global(world);
    Journal::install(cx);
    journal::attempt(
        "The channel is there",
        async move { airship.create().await },
        cx,
    );

    let bounds = Bounds::centered(None, size(px(1240.), px(820.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(820.), px(560.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Airship for GPUI".into()),
            ..TitlebarOptions::default()
        }),
        ..WindowOptions::default()
    };
    let window = cx.open_window(options, |window, cx| {
        cx.new(|cx| Shell::new(requests, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(error) = window.await {
            eprintln!("The window did not open: {error:#}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    cx.activate(true);
    Ok(())
}
