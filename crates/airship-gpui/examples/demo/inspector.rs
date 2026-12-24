//! The requests that the mock server received, newest first.

use std::collections::VecDeque;

use airship_gpui::ui::Button;
use airship_mock_server::LoggedRequest;
use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{
    Context, Hsla, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::{
    backend::World,
    kit::{self, Palette},
};

const KEPT: usize = 200;

pub struct Inspector {
    requests: VecDeque<Request>,
    received: usize,
    opened: Option<usize>,
}

struct Request {
    number: usize,
    method: SharedString,
    path: SharedString,
    status: u16,
    detail: SharedString,
    is_refused: bool,
}

impl Inspector {
    pub fn new(mut heard: UnboundedReceiver<LoggedRequest>, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            while let Some(request) = heard.next().await {
                if this.update(cx, |this, cx| this.add(&request, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        Self {
            requests: VecDeque::new(),
            received: 0,
            opened: None,
        }
    }

    fn add(&mut self, request: &LoggedRequest, cx: &mut Context<Self>) {
        self.received += 1;
        self.requests.push_front(Request {
            number: self.received,
            method: request.method.clone().into(),
            path: request.path.clone().into(),
            status: request.status,
            detail: detail(request).into(),
            is_refused: !request.violations.is_empty() || request.status >= 400,
        });
        self.requests.truncate(KEPT);
        cx.notify();
    }

    fn row(&self, request: &Request, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let number = request.number;
        let is_open = self.opened == Some(number);
        let status: (SharedString, Hsla) = match request.status {
            0 => ("push".into(), palette.muted),
            status if request.is_refused => (status.to_string().into(), palette.bad),
            status => (status.to_string().into(), palette.good),
        };
        let label = format!("Request {number}: {} {}", request.method, request.path);
        div()
            .border_b_1()
            .border_color(palette.line)
            .child(
                Button::new(("request", number))
                    .w_full()
                    .px_3()
                    .py(px(6.))
                    .flex()
                    .gap_2()
                    .font_family(kit::MONOSPACE)
                    .text_xs()
                    .text_color(palette.text)
                    .focus_ring(palette.accent)
                    .hover(move |style| style.bg(palette.sunken))
                    .aria_label(label)
                    .aria_expanded(is_open)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.opened = (!is_open).then_some(number);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_none()
                            .w(px(32.))
                            .text_color(status.1)
                            .child(status.0),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(40.))
                            .text_color(palette.muted)
                            .child(request.method.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(request.path.clone())),
            )
            .children(is_open.then(|| {
                div()
                    .px_3()
                    .pb_3()
                    .child(kit::code(request.detail.clone(), palette))
            }))
    }
}

fn detail(request: &LoggedRequest) -> String {
    let mut lines = Vec::new();
    lines.extend(request.violations.iter().map(|it| format!("Refused: {it}")));
    lines.extend(
        request
            .query
            .iter()
            .map(|(name, value)| format!("{name} = {value}")),
    );
    if !request.body.is_null() {
        lines.push(format!("{:#}", request.body));
    }
    if lines.is_empty() {
        lines.push("No body".into());
    }
    lines.join("\n")
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let is_mock = cx.global::<World>().server.is_some();
        let empty = if is_mock {
            "Nothing yet."
        } else {
            "The demo talks to Airship itself, so requests are not listed here."
        };
        let requests = std::mem::take(&mut self.requests);
        let rows: Vec<_> = requests
            .iter()
            .map(|request| self.row(request, palette, cx).into_any_element())
            .collect();
        self.requests = requests;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.panel)
            .child(
                div()
                    .flex_none()
                    .h(px(48.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(palette.line)
                    .child(format!("Requests received: {}", self.received))
                    .child(kit::button("Clear", palette).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.requests.clear();
                            this.received = 0;
                            this.opened = None;
                            cx.notify();
                        },
                    ))),
            )
            .child(if rows.is_empty() {
                div()
                    .p_3()
                    .text_color(palette.muted)
                    .child(empty)
                    .into_any_element()
            } else {
                div()
                    .id("requests")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            })
    }
}
