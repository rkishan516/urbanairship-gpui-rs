//! Shows one layout file in a small window that does not take the keyboard,
//! for pictures and for checks with assistive technology:
//! `cargo run -p airship-scene-view --example show -- layout.json 480x640`.
//!
//! After the size may come `rtl`, `dark`, `at=40,40` for the place on the
//! screen, `seconds=60` for how long the window stays and `after=5` for how
//! long it is empty before the scene opens, so that `listen.ps1` beside this
//! file can be listening by then. `tab@7` presses and releases that key seven
//! seconds after the start, inside the app, as the window never has the
//! keyboard.
//! Images are drawings, so nothing comes from the network. What the app
//! hears goes to standard output, after a first line with the process id.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use airship_layout::environment::LayoutDirection;
use airship_layout::legacy::DisplayContent;
use airship_layout::model::AirshipLayout;
use airship_scene_view::{HostNeed, SceneOptions, SceneServices, SceneView, SceneViewEvent};
use airship_ui::{FocusScope, ImageLoader};
use futures::FutureExt;
use gpui::{
    App, Bounds, Context, Entity, IntoElement, KeyUpEvent, Keystroke, OperatingSystem, Pixels,
    PlatformInput, Point, Render, Size, Window, WindowBounds, WindowOptions, div, point,
    prelude::*, px, rgb, size,
};
use serde_json::Value;

/// A sky, a sun and hills, in place of every image.
const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400">
<rect width="600" height="400" fill="#BAE6FD"/>
<circle cx="450" cy="110" r="50" fill="#FDE68A"/>
<path d="M0 400 V280 L170 170 L300 270 L430 200 L600 290 V400 Z" fill="#0E7490"/>
</svg>"##;

struct Services;

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        Arc::new(|_| async { Ok(DRAWING.as_bytes().to_vec()) }.boxed())
    }

    fn provides(&self, _: HostNeed<'_>) -> bool {
        false
    }
}

/// What to show and how, from the command line.
struct Request {
    layout: AirshipLayout,
    size: Size<Pixels>,
    origin: Point<Pixels>,
    is_rtl: bool,
    is_dark: bool,
    stays: Duration,
    waits: Duration,
    /// Keys to press, and when.
    presses: Vec<(Keystroke, Duration)>,
}

/// A key and the seconds after which it goes down, as in `tab@7`.
fn press(text: &str) -> Option<(Keystroke, Duration)> {
    let (key, seconds) = text.split_once('@')?;
    let after = Duration::try_from_secs_f32(seconds.parse().ok()?).ok()?;
    let key = Keystroke::parse_with_os(key, OperatingSystem::Unknown).ok()?;
    Some((key, after))
}

/// Two numbers around `between`, as in `480x640`.
fn pair(text: &str, between: char) -> Option<(f32, f32)> {
    let (first, second) = text.split_once(between)?;
    Some((first.parse().ok()?, second.parse().ok()?))
}

/// A layout, or an in-app message of the time before layouts, wherever the
/// file has it.
fn layout_in(value: &Value) -> Result<AirshipLayout, String> {
    let message = value.pointer("/in_app_message/message").unwrap_or(value);
    let wrapped = [&message["display"]["layout"], &message["layout"], message];
    if let Some(layout) = wrapped
        .into_iter()
        .find(|it| it["presentation"].is_object())
    {
        return AirshipLayout::from_value(layout.clone()).map_err(|error| error.to_string());
    }
    let kind = message["display_type"].as_str().ok_or("no layout")?;
    let content = DisplayContent::parse(kind, message["display"].clone());
    let content = content.map_err(|error| error.to_string())?;
    content.into_layout().ok_or("not a message to draw".into())
}

fn request() -> Result<Request, String> {
    let mut arguments = std::env::args().skip(1);
    let path = arguments.next().ok_or("which layout file?")?;
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{path}: {error}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|error| format!("{path}: {error}"))?;
    let mut request = Request {
        layout: layout_in(&value)?,
        size: size(px(480.), px(640.)),
        origin: point(px(40.), px(40.)),
        is_rtl: false,
        is_dark: false,
        stays: Duration::from_secs(60),
        waits: Duration::ZERO,
        presses: Vec::new(),
    };
    for argument in arguments {
        let seconds = argument.strip_prefix("seconds=");
        let after = argument.strip_prefix("after=");
        let place = argument.strip_prefix("at=").and_then(|it| pair(it, ','));
        if argument == "rtl" {
            request.is_rtl = true;
        } else if argument == "dark" {
            request.is_dark = true;
        } else if let Some(seconds) = seconds.and_then(|it| it.parse().ok()) {
            request.stays = Duration::from_secs(seconds);
        } else if let Some(seconds) = after.and_then(|it| it.parse().ok()) {
            request.waits = Duration::from_secs(seconds);
        } else if let Some((x, y)) = place {
            request.origin = point(px(x), px(y));
        } else if let Some(press) = press(&argument) {
            request.presses.push(press);
        } else if let Some((width, height)) = pair(&argument, 'x') {
            request.size = size(px(width), px(height));
        } else {
            return Err(format!("what is {argument}?"));
        }
    }
    Ok(request)
}

struct Stage {
    scene: Option<Entity<SceneView>>,
    is_dark: bool,
}

impl Stage {
    fn new(request: Request, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let is_dark = request.is_dark;
        for (key, after) in request.presses.clone() {
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(after).await;
                cx.update(|window, cx| {
                    window.dispatch_keystroke(key.clone(), cx);
                    let release = PlatformInput::KeyUp(KeyUpEvent { keystroke: key });
                    window.dispatch_event(release, cx);
                })
                .ok();
            })
            .detach();
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(request.waits).await;
            this.update_in(cx, |this, window, cx| this.open(&request, window, cx))
                .ok();
        })
        .detach();
        Self {
            scene: None,
            is_dark,
        }
    }

    fn open(&mut self, request: &Request, window: &mut Window, cx: &mut Context<Self>) {
        let mut options = SceneOptions::new("example", window);
        options.follows_appearance = false;
        options.environment.dark_mode = request.is_dark;
        if request.is_rtl {
            options.environment.direction = LayoutDirection::RightToLeft;
        }
        let layout = request.layout.clone().into();
        let scene = cx.new(|cx| SceneView::new(layout, options, Rc::new(Services), window, cx));
        cx.subscribe(&scene, |this, _, event: &SceneViewEvent, cx| {
            match event {
                SceneViewEvent::Report { report, .. } => {
                    println!("report {} {}", report.event_type(), report.body());
                }
                other => println!("{other:?}"),
            }
            let is_over = matches!(
                event,
                SceneViewEvent::Dismissed { .. } | SceneViewEvent::NotDisplayable(_)
            );
            if is_over {
                this.scene = None;
                cx.notify();
            }
        })
        .detach();
        self.scene = Some(scene);
        cx.notify();
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = if self.is_dark { 0x0F172A } else { 0xE2E8F0 };
        div()
            .size_full()
            .focus_scope()
            .bg(rgb(page))
            .children(self.scene.clone())
    }
}

fn main() {
    let request = match request() {
        Ok(request) => request,
        Err(problem) => {
            eprintln!("{problem}");
            std::process::exit(2);
        }
    };
    println!("pid {}", std::process::id());
    gpui_platform::application().run(move |cx: &mut App| {
        airship_scene_view::init(cx);
        let bounds = Bounds::new(request.origin, request.size);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            focus: false,
            ..WindowOptions::default()
        };
        let stays = cx.background_executor().timer(request.stays);
        let window = cx.open_window(options, move |window, cx| {
            window.set_window_title("Airship scene");
            cx.new(|cx| Stage::new(request, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("the window did not open: {error:#}");
            } else {
                stays.await;
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
