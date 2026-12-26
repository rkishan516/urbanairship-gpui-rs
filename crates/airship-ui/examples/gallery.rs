//! Every widget of the crate in one window:
//! `cargo run -p airship-ui --example gallery`.

use std::{sync::Arc, time::Duration};

use airship_ui::{
    Button, DismissReason, FocusScope, ImageFit, ImageLoader, InputColors, Modal, RemoteImage,
    RichText, Scheme, Select, SelectColors, SelectOption, SpanStyle, TextInput, TextInputEvent,
    TextSpan, Toast, ToastAlign, ToastEdge, ToastOptions, Toggle, ToggleStyle, parse_hex,
};
use futures::FutureExt;
use gpui::{
    App, Bounds, Context, Div, Entity, FontWeight, Hsla, IntoElement, Render, StyleRefinement,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, size, text, white,
};

const PHOTO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120">
<rect width="240" height="120" fill="#7dd3fc"/>
<circle cx="40" cy="40" r="22" fill="#fde047"/>
<path d="M0 120 L80 45 L130 95 L170 60 L240 120 Z" fill="#166534"/>
</svg>"##;
const BLINK: &[u8] = include_bytes!("../tests/fixtures/blink.gif");

fn hex(text: &str) -> Hsla {
    parse_hex(text).unwrap_or_default()
}

/// The colours of the gallery for one scheme.
#[derive(Clone, Copy)]
struct Theme {
    page: Hsla,
    field: Hsla,
    text: Hsla,
    muted: Hsla,
    border: Hsla,
    accent: Hsla,
    highlight: Hsla,
}

impl Theme {
    fn of(scheme: Scheme) -> Self {
        Self {
            page: hex(scheme.pick("#f8fafc", "#0f172a")),
            field: hex(scheme.pick("#ffffff", "#1e293b")),
            text: hex(scheme.pick("#0f172a", "#e2e8f0")),
            muted: hex(scheme.pick("#64748b", "#94a3b8")),
            border: hex(scheme.pick("#cbd5e1", "#475569")),
            accent: hex(scheme.pick("#2563eb", "#60a5fa")),
            highlight: hex(scheme.pick("#dbeafe", "#1e40af")),
        }
    }

    fn toggle(&self) -> ToggleStyle {
        ToggleStyle {
            on: self.accent,
            off: self.field,
            border: self.muted,
            focus_ring: self.accent,
            ..ToggleStyle::default()
        }
    }

    fn boxed(self, style: StyleRefinement) -> StyleRefinement {
        style
            .w_full()
            .px_3()
            .py_2()
            .bg(self.field)
            .border_1()
            .border_color(self.border)
            .rounded_md()
    }
}

struct Gallery {
    name: Entity<TextInput>,
    message: Entity<TextInput>,
    country: Entity<Select>,
    images: Vec<(&'static str, Entity<RemoteImage>)>,
    toast: Option<Entity<Toast>>,
    news: bool,
    alerts: bool,
    plan: usize,
    modal: bool,
    opened: Option<String>,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            let mut input = TextInput::single_line(window, cx);
            input.set_label("Name", cx);
            input.set_placeholder("Name, then enter to greet", cx);
            input
        });
        cx.subscribe(&name, |gallery, name, event, cx| {
            if *event == TextInputEvent::Submitted {
                let greeting = format!("Hello, {}", name.read(cx).text());
                gallery.toast(greeting, cx);
            }
        })
        .detach();
        let message = cx.new(|cx| {
            let mut input = TextInput::multi_line(window, cx);
            input.set_label("Message", cx);
            input.set_placeholder("Several lines, at most 200 characters", cx);
            input.set_max_length(Some(200), cx);
            input
        });
        let country = cx.new(|cx| {
            let countries = [
                "Brazil",
                "Canada",
                "Egypt",
                "France",
                "Germany",
                "India",
                "Indonesia",
                "Japan",
                "Kenya",
                "Mexico",
                "New Zealand",
                "Norway",
                "Spain",
                "United States",
            ];
            let options = countries.map(|name| SelectOption::new(name, name));
            let mut select = Select::new(options.into(), window, cx);
            select.set_label("Country", cx);
            select.set_placeholder("Country", cx);
            select
        });

        let loader: ImageLoader = Arc::new(|url| {
            async move {
                match url.as_str() {
                    "photo" => Ok(PHOTO.to_vec()),
                    "blink" => Ok(BLINK.to_vec()),
                    _ => Err(std::io::Error::other("no such image").into()),
                }
            }
            .boxed()
        });
        let images = [
            ("contain", "photo", ImageFit::Contain),
            ("cover", "photo", ImageFit::Cover),
            ("crop left", "photo", ImageFit::Crop { x: 0., y: 0. }),
            ("gif", "blink", ImageFit::Fill),
            ("fallback", "missing", ImageFit::Contain),
        ]
        .map(|(caption, url, fit)| {
            let image = cx.new(|cx| {
                let mut image = RemoteImage::new(url, loader.clone(), cx);
                image.set_fit(fit, cx);
                image.set_alt(caption, cx);
                image.set_style(
                    |style| style.size(px(88.)).rounded_lg().bg(hex("#94a3b833")),
                    cx,
                );
                image.set_fallback(|_, _| div().p_2().child("Not found").into_any_element(), cx);
                image
            });
            (caption, image)
        });

        let mut gallery = Self {
            name,
            message,
            country,
            images: images.into(),
            toast: None,
            news: true,
            alerts: false,
            plan: 0,
            modal: false,
            opened: None,
        };
        gallery.paint_fields(window, cx);
        cx.observe_window_appearance(window, |gallery, window, cx| {
            gallery.paint_fields(window, cx);
            cx.notify();
        })
        .detach();
        gallery
    }

    /// Styles the widgets that are entities, which keep their style between frames.
    fn paint_fields(&mut self, window: &Window, cx: &mut Context<Self>) {
        let theme = Theme::of(window.appearance().into());
        for input in [&self.name, &self.message] {
            input.update(cx, |input, cx| {
                input.set_style(|style| theme.boxed(style), cx);
                input.set_focused_style(|style| style.border_color(theme.accent), cx);
                let colors = InputColors {
                    placeholder: theme.muted,
                    selection: theme.accent.opacity(0.3),
                    caret: Some(theme.accent),
                };
                input.set_colors(colors, cx);
            });
        }
        self.message.update(cx, |input, cx| {
            input.set_style(|style| theme.boxed(style).h(px(80.)), cx);
        });
        self.country.update(cx, |select, cx| {
            select.set_style(|style| theme.boxed(style), cx);
            select.set_focused_style(|style| style.border_color(theme.accent), cx);
            let colors = SelectColors {
                placeholder: theme.muted,
                options: theme.field,
                options_border: theme.border,
                highlight: theme.highlight,
            };
            select.set_colors(colors, cx);
        });
    }

    fn toast(&mut self, text: String, cx: &mut Context<Self>) {
        let options = ToastOptions {
            edge: ToastEdge::Bottom,
            align: ToastAlign::End,
            duration: Some(Duration::from_secs(3)),
            ..ToastOptions::default()
        };
        let card = cx.new(|_| Card(text));
        self.toast = Some(cx.new(|cx| Toast::new(card, options, cx)));
        cx.notify();
    }

    fn button(&self, name: &'static str, theme: Theme) -> Button {
        Button::new(name)
            .child(text!(name))
            .px_4()
            .py_2()
            .text_center()
            .rounded_md()
            .bg(theme.accent)
            .text_color(white())
            .focus_ring(theme.text)
            .hover(|style| style.opacity(0.85))
            .active(|style| style.opacity(0.7))
    }

    fn toggles(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let style = theme.toggle();
        let plans = ["Free", "Plus", "Team"].into_iter().enumerate();
        div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(
                Toggle::checkbox("news", self.news)
                    .toggle_style(style)
                    .child(text!("News"))
                    .on_change(cx.listener(|gallery, on: &bool, _, cx| {
                        gallery.news = *on;
                        cx.notify();
                    })),
            )
            .child(
                Toggle::switch("alerts", self.alerts)
                    .aria_label("Alerts")
                    .toggle_style(style)
                    .child(text!("Alerts"))
                    .on_change(cx.listener(|gallery, on: &bool, _, cx| {
                        gallery.alerts = *on;
                        cx.notify();
                    })),
            )
            .child(
                Toggle::checkbox("off", true)
                    .toggle_style(style)
                    .disabled(true)
                    .child(text!("Disabled")),
            )
            .children(plans.map(|(ix, name)| {
                Toggle::radio(("plan", ix), self.plan == ix)
                    .toggle_style(style)
                    .child(text!(name))
                    .on_change(cx.listener(move |gallery, _: &bool, _, cx| {
                        gallery.plan = ix;
                        cx.notify();
                    }))
            }))
    }

    fn prose(&self, theme: Theme, cx: &mut Context<Self>) -> RichText {
        let span = |text: &'static str, change: fn(&mut SpanStyle)| {
            let mut style = SpanStyle::default();
            change(&mut style);
            TextSpan::new(text, style)
        };
        let mut link = span("a link that opens", |style| {
            style.link = Some("https://example.com".into());
            style.underline = true;
        });
        link.style.color = Some(theme.accent);
        let spans = [
            span("Large ", |style| style.size = Some(px(24.))),
            span("bold", |style| style.weight = Some(FontWeight::BOLD)),
            span(", ", |_| {}),
            span("italic", |style| style.italic = true),
            span(", ", |_| {}),
            span("struck", |style| style.strikethrough = true),
            span(" and ", |_| {}),
            span("highlighted", |style| {
                style.highlight = Some(hex("#fde047"));
                style.color = Some(hex("#0f172a"));
            }),
            span(" text on one baseline, centred, with ", |_| {}),
            link,
            span(". It wraps, and stops after three rows.", |_| {}),
        ];
        RichText::new("prose", spans)
            .text_center()
            .max_lines(3)
            .on_link(cx.listener(|gallery, link: &gpui::SharedString, _, cx| {
                gallery.opened = Some(link.to_string());
                cx.notify();
            }))
    }

    fn offer(&self, theme: Theme, cx: &mut Context<Self>) -> Modal {
        let close = cx.listener(|gallery, _, _, cx| {
            gallery.modal = false;
            cx.notify();
        });
        Modal::new("offer")
            .label("Offer")
            .items_center()
            .justify_center()
            .on_dismiss(cx.listener(|gallery, _: &DismissReason, _, cx| {
                gallery.modal = false;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(320.))
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .rounded_lg()
                    .bg(theme.field)
                    .child("Tab stays in here. Escape or a click outside closes this.")
                    .child(self.button("Close", theme).on_click(close)),
            )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window.appearance().into());
        let images = self.images.iter().map(|(caption, image)| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_xs()
                .text_color(theme.muted)
                .child(image.clone())
                .child(*caption)
        });
        let open_modal = cx.listener(|gallery, _, _, cx| {
            gallery.modal = true;
            cx.notify();
        });
        let show_toast = cx.listener(|gallery, _, _, cx| gallery.toast("Saved".into(), cx));
        let opened = self
            .opened
            .as_ref()
            .map(|link| text!(format!("Opened {link}")));
        div()
            .focus_scope()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .bg(theme.page)
            .text_color(theme.text)
            .child(self.name.clone())
            .child(self.message.clone())
            .child(self.country.clone())
            .child(self.toggles(theme, cx))
            .child(self.prose(theme, cx))
            .children(opened)
            .child(div().flex().gap_3().children(images))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(self.button("Open modal", theme).on_click(open_modal))
                    .child(self.button("Show toast", theme).on_click(show_toast))
                    .child(self.button("Disabled", theme).disabled(true)),
            )
            .children(self.toast.clone())
            .when(self.modal, |root| root.child(self.offer(theme, cx)))
    }
}

/// What a toast of the gallery shows.
struct Card(String);

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_4()
            .py_3()
            .rounded_md()
            .shadow_lg()
            .bg(hex("#0f172a"))
            .border_1()
            .border_color(hex("#475569"))
            .text_color(white())
            .child(text!(self.0.clone()))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        airship_ui::init(cx);
        let bounds = Bounds::centered(None, size(px(560.), px(640.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        let window = cx.open_window(options, |window, cx| cx.new(|cx| Gallery::new(window, cx)));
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
