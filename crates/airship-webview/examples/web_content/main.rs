//! Web pages and videos of messages inside a GPUI window:
//! `cargo run -p airship-webview --example web_content`.
//!
//! A button at the top shows a message. So does a line with its name on standard input.
//! There `none` takes the message away without closing it, `key tab` and `key enter` press
//! a key inside the window, and `quit` ends the program.
//!
//! Two arguments are optional: a folder for the data of the browser, and a video file for
//! the sample `video`.

mod samples;
mod server;

use std::{
    future::Future,
    path::PathBuf,
    pin::Pin,
    rc::Rc,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use airship_gpui::{
    SceneExtensions,
    scene_view::{HostNeed, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent},
    ui::{Button, FocusScope, ImageLoader},
};
use airship_webview::{UrlAllowList, WebContent};
use gpui::{
    AnyView, App, Bounds, Context, Entity, IntoElement, KeyUpEvent, Keystroke, PlatformInput,
    Render, SharedString, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions, div,
    point, prelude::*, px, rgb, size,
};
use tracing_subscriber::filter::LevelFilter;

const TITLE: &str = "Airship web content";

/// The keys that a line on standard input may press.
const KEYS: [&str; 5] = ["tab", "shift-tab", "enter", "space", "escape"];

/// Hands the scene what the app's extensions give, as `airship_gpui::init` does with the SDK.
struct Services {
    content: WebContent,
}

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        Arc::new(no_image)
    }

    fn translate(&self, key: &str) -> Option<SharedString> {
        self.content.translate(key)
    }

    fn provides(&self, need: HostNeed<'_>) -> bool {
        self.content.provides(need)
    }

    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        self.content.view(view, window, cx)
    }
}

fn no_image(_: String) -> Pin<Box<dyn Future<Output = gpui::Result<Vec<u8>>> + Send>> {
    Box::pin(async { Err(std::io::Error::other("the example loads no images").into()) })
}

struct Picker {
    services: Rc<Services>,
    /// The address of the example's own server.
    local: String,
    has_video: bool,
    scene: Option<Entity<SceneView>>,
}

impl Picker {
    fn open(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = samples::layout(name, &self.local) else {
            println!("no sample has the name {name}");
            return;
        };
        if name == "video" && !self.has_video {
            println!("the sample video needs a video file as the second argument");
        }
        let mut options = SceneOptions::new("example", window);
        options.follows_appearance = false;
        let services = self.services.clone();
        let scene = cx.new(|cx| SceneView::new(layout.into(), options, services, window, cx));
        cx.subscribe(&scene, |this, scene, event: &SceneViewEvent, cx| {
            match event {
                SceneViewEvent::Report { report, .. } => {
                    println!("{} {}", report.event_type(), report.body());
                }
                SceneViewEvent::NotDisplayable(reason) => println!("Not displayable: {reason}"),
                other => println!("{other:?}"),
            }
            let is_over = matches!(
                event,
                SceneViewEvent::Dismissed { .. } | SceneViewEvent::NotDisplayable(_)
            );
            if is_over && this.scene.as_ref() == Some(&scene) {
                this.scene = None;
                cx.notify();
            }
        })
        .detach();
        self.scene = Some(scene);
        cx.notify();
    }

    fn take_away(&mut self, cx: &mut Context<Self>) {
        self.scene = None;
        cx.notify();
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let samples = samples::NAMES.iter().map(|&name| {
            Button::new(name)
                .aria_label(name)
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(0x94A3B8))
                .hover(|style| style.opacity(0.7))
                .child(name)
                .on_click(cx.listener(move |this, _, window, cx| this.open(name, window, cx)))
        });
        div()
            .size_full()
            .focus_scope()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(0xE2E8F0))
            .text_color(rgb(0x0F172A))
            .text_size(px(13.))
            .child("A button shows a message with a page or a video")
            .child(div().flex().flex_wrap().gap_1().children(samples))
            .children(self.scene.clone())
    }
}

/// Does what a line on standard input asks.
fn run(picker: &WeakEntity<Picker>, command: &str, window: &mut Window, cx: &mut App) {
    if command == "quit" {
        cx.quit();
    } else if command == "none" {
        picker.update(cx, |picker, cx| picker.take_away(cx)).ok();
    } else if let Some(key) = command.strip_prefix("key ") {
        // Not from inside the picker: the key may press one of its own buttons.
        let key = KEYS.iter().find(|known| **known == key);
        match key.map(|key| Keystroke::parse(key)) {
            Some(Ok(key)) => {
                // A button is pressed by the key going down and coming up again.
                window.dispatch_keystroke(key.clone(), cx);
                window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: key }), cx);
            }
            _ => println!("the keys are {}", KEYS.join(", ")),
        }
    } else if !command.is_empty() {
        picker
            .update(cx, |picker, cx| picker.open(command, window, cx))
            .ok();
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let data_directory = arguments.next().map(PathBuf::from);
    let video = arguments.next().map(PathBuf::from);
    let has_video = video.is_some();
    let local = match server::start(video) {
        Ok(local) => local,
        Err(error) => {
            eprintln!("the example's server did not start: {error}");
            return;
        }
    };
    // What goes wrong with a page is said in warnings.
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::WARN)
        .with_writer(std::io::stderr)
        .init();
    let (lines, commands) = mpsc::channel();
    thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    gpui_platform::application().run(move |cx: &mut App| {
        airship_gpui::scene_view::init(cx);
        let mut content = WebContent::new(cx);
        // The pages of the example's own server get the `UAirship` object, as Airship's do.
        match UrlAllowList::default().allow(&local) {
            Ok(allow_list) => content = content.allow_list(allow_list),
            Err(error) => eprintln!("{error}"),
        }
        if let Some(directory) = data_directory {
            content = content.data_directory(directory);
        }
        if !content.is_available() {
            println!("No web view on this machine, so messages do what they do without one");
        }
        let services = Rc::new(Services { content });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(60.), px(60.)),
                size(px(480.), px(640.)),
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                ..TitlebarOptions::default()
            }),
            // A window that only shows something does not take the keyboard from the user.
            focus: false,
            show: true,
            ..WindowOptions::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx: &mut Context<Picker>| {
                cx.spawn_in(window, async move |picker, cx| {
                    loop {
                        let pause = cx.background_executor().timer(Duration::from_millis(100));
                        pause.await;
                        while let Ok(line) = commands.try_recv() {
                            let done =
                                cx.update(|window, cx| run(&picker, line.trim(), window, cx));
                            if done.is_err() {
                                return;
                            }
                        }
                    }
                })
                .detach();
                Picker {
                    services,
                    local,
                    has_video,
                    scene: None,
                }
            })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                eprintln!("the window did not open: {error:#}");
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
    });
}
