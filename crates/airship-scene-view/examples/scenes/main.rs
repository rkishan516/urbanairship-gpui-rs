//! A picker of scenes and older messages in every presentation:
//! `cargo run -p airship-scene-view --example scenes`.
//!
//! Emails end in a verdict without a server: one with `no` in it is refused.
//! The scene that loads later fails the first time.

mod samples;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use airship_layout::model::AsyncViewAuth;
use airship_layout::scene::{AsyncViewError, InputToValidate, InputVerdict};
use airship_scene_view::{
    HostNeed, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent,
};
use airship_ui::{Button, FocusScope, ImageLoader};
use futures::FutureExt;
use futures::future::BoxFuture;
use gpui::{
    AnyView, App, BackgroundExecutor, Bounds, Context, Entity, Hsla, IntoElement, Render, Role,
    SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px, relative, rgb, size,
};
use serde_json::Value;

use samples::{SAMPLES, Sample};

const EVENTS: usize = 9;

/// A drawing in three colours: sky, sun or moon, and ground.
fn drawing(sky: &str, light: &str, ground: &str) -> Vec<u8> {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="600">
        <rect width="600" height="600" fill="{sky}"/>
        <circle cx="430" cy="170" r="70" fill="{light}"/>
        <path d="M0 600 V420 L170 260 L300 400 L430 300 L600 440 V600 Z" fill="{ground}"/>
        </svg>"#
    )
    .into_bytes()
}

struct Services {
    executor: BackgroundExecutor,
    loads: Cell<usize>,
}

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        Arc::new(|url| {
            async move {
                match url.as_ref() {
                    "sample:sea" => Ok(drawing("#BAE6FD", "#FDE68A", "#0E7490")),
                    "sample:night" => Ok(drawing("#1E1B4B", "#F8FAFC", "#312E81")),
                    _ => Ok(drawing("#FED7AA", "#FB923C", "#166534")),
                }
            }
            .boxed()
        })
    }

    fn validate_input(&self, input: InputToValidate) -> BoxFuture<'static, InputVerdict> {
        let pause = self.executor.timer(Duration::from_millis(600));
        async move {
            pause.await;
            match input {
                InputToValidate::Email(address) if address.contains("no") => InputVerdict::Invalid,
                InputToValidate::Email(address) => InputVerdict::Valid(address),
                InputToValidate::Sms { number, .. } => InputVerdict::Valid(number),
            }
        }
        .boxed()
    }

    fn load_async_view(
        &self,
        _: String,
        _: Option<AsyncViewAuth>,
    ) -> BoxFuture<'static, Result<Value, AsyncViewError>> {
        let pause = self.executor.timer(Duration::from_secs(1));
        let load = self.loads.replace(self.loads.get() + 1);
        async move {
            pause.await;
            if load.is_multiple_of(2) {
                Err(AsyncViewError::Client)
            } else {
                Ok(samples::loaded())
            }
        }
        .boxed()
    }

    fn provides(&self, need: HostNeed<'_>) -> bool {
        matches!(need, HostNeed::CustomView("gauge"))
    }

    fn host_view(&self, view: HostView, _: &mut Window, cx: &mut App) -> Option<AnyView> {
        let HostView::Custom { properties, .. } = view else {
            return None;
        };
        let percent = properties["percent"].as_f64().unwrap_or_default();
        Some(cx.new(|_| Gauge { percent }).into())
    }
}

/// The app's own view inside a scene.
struct Gauge {
    percent: f64,
}

impl Render for Gauge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(0xCBD5E1))
            .child(
                div()
                    .h_full()
                    .w(relative(self.percent as f32 / 100.))
                    .rounded_full()
                    .bg(rgb(0x16A34A)),
            )
    }
}

struct Picker {
    services: Rc<Services>,
    scene: Option<Entity<SceneView>>,
    is_dark: bool,
    events: Vec<SharedString>,
}

impl Picker {
    fn open(&mut self, sample: &Sample, window: &mut Window, cx: &mut Context<Self>) {
        let Some(layout) = sample.layout() else {
            self.say("the sample does not parse".into(), cx);
            return;
        };
        let mut options = SceneOptions::new("example", window);
        options.follows_appearance = false;
        options.environment.dark_mode = self.is_dark;
        let services = self.services.clone();
        let scene = cx.new(|cx| SceneView::new(layout.into(), options, services, window, cx));
        cx.subscribe(&scene, |this, scene, event: &SceneViewEvent, cx| {
            let words = match event {
                SceneViewEvent::Report { report, .. } => {
                    format!("{} {}", report.event_type(), report.body())
                }
                SceneViewEvent::NotDisplayable(reason) => format!("Not displayable: {reason}"),
                other => format!("{other:?}"),
            };
            this.say(words, cx);
            let is_over = matches!(
                event,
                SceneViewEvent::Dismissed { .. } | SceneViewEvent::NotDisplayable(_)
            );
            if is_over && this.scene.as_ref() == Some(&scene) {
                this.scene = None;
            }
        })
        .detach();
        self.scene = Some(scene);
        cx.notify();
    }

    fn say(&mut self, words: String, cx: &mut Context<Self>) {
        self.events.push(words.into());
        let extra = self.events.len().saturating_sub(EVENTS);
        self.events.drain(..extra);
        cx.notify();
    }

    fn turn_dark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_dark = !self.is_dark;
        if let Some(scene) = &self.scene {
            scene.update(cx, |scene, cx| {
                let mut environment = scene.state().environment().clone();
                environment.dark_mode = self.is_dark;
                scene.set_environment(environment, window, cx);
            });
        }
        cx.notify();
    }

    fn entry(&self, name: &'static str, text: Hsla) -> Button {
        Button::new(name)
            .aria_label(name)
            .w_full()
            .px_3()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(text.opacity(0.3))
            .hover(|style| style.opacity(0.7))
            .child(name)
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page, text): (Hsla, Hsla) = if self.is_dark {
            (rgb(0x0F172A).into(), rgb(0xE2E8F0).into())
        } else {
            (rgb(0xE2E8F0).into(), rgb(0x0F172A).into())
        };
        let samples = SAMPLES.iter().map(|sample| {
            self.entry(sample.name, text)
                .on_click(cx.listener(|this, _, window, cx| this.open(sample, window, cx)))
        });
        let theme = if self.is_dark { "Light" } else { "Dark" };
        let theme = self
            .entry(theme, text)
            .on_click(cx.listener(|this, _, window, cx| this.turn_dark(window, cx)));
        div()
            .size_full()
            .focus_scope()
            .flex()
            .gap_4()
            .p_4()
            .bg(page)
            .text_color(text)
            .text_size(px(13.))
            .child(
                div()
                    .w(px(180.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(samples)
                    .child(div().h_4())
                    .child(theme),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child("Embedded scenes show in this slot")
                    .child(
                        div()
                            .h(px(340.))
                            .w_full()
                            .border_1()
                            .border_color(text.opacity(0.3))
                            .children(self.scene.clone()),
                    )
                    .child("What the app hears")
                    .children(self.events.iter().enumerate().map(|(index, event)| {
                        div()
                            .id(("event", index))
                            .role(Role::Label)
                            .truncate()
                            .child(event.clone())
                    })),
            )
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        airship_scene_view::init(cx);
        let bounds = Bounds::centered(None, size(px(1000.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        let services = Rc::new(Services {
            executor: cx.background_executor().clone(),
            loads: Cell::new(0),
        });
        let window = cx.open_window(options, |window, cx| {
            window.set_window_title("Airship scenes");
            cx.new(|_| Picker {
                services,
                scene: None,
                is_dark: false,
                events: Vec::new(),
            })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("the window did not open: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
