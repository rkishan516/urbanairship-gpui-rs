//! The window: a list of pages, the open page, the requests and the last result.

use airship_gpui::{
    AirshipLayer,
    ui::{Button, FocusScope},
};
use airship_mock_server::LoggedRequest;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    AnyView, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Role, StatefulInteractiveElement, Styled, Window, div, px, text,
};

use crate::{
    inspector::Inspector,
    journal::Journal,
    kit::Palette,
    pages::{self, Page},
};

pub struct Shell {
    pages: Vec<Page>,
    open: usize,
    inspector: Entity<Inspector>,
    journal: Entity<Journal>,
    /// Prompts and dialogs that belong to a page and cover the window.
    overlays: Vec<AnyView>,
    airship: Entity<AirshipLayer>,
}

impl Shell {
    pub fn new(
        requests: UnboundedReceiver<LoggedRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let inspector = cx.new(|cx| Inspector::new(requests, cx));
        let journal = Journal::shared(cx);
        cx.observe(&journal, |_, _, cx| cx.notify()).detach();
        let (pages, overlays) = pages::all(&inspector, window, cx);
        Self {
            pages,
            open: 0,
            inspector,
            journal,
            overlays,
            airship: cx.new(|cx| AirshipLayer::new(window, cx)),
        }
    }

    fn navigation(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.pages.iter().enumerate().map(|(index, page)| {
            let is_open = index == self.open;
            let (background, color) = if is_open {
                (palette.accent, palette.on_accent)
            } else {
                (palette.page, palette.text)
            };
            Button::new(page.name)
                .px_3()
                .py_2()
                .rounded_md()
                .bg(background)
                .text_color(color)
                .focus_ring(palette.accent)
                .hover(move |style| {
                    if is_open {
                        style
                    } else {
                        style.bg(palette.sunken)
                    }
                })
                .role(Role::Tab)
                .aria_selected(is_open)
                .aria_label(page.name)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.open = index;
                    cx.notify();
                }))
                .child(page.name)
        });
        div()
            .id("pages")
            .role(Role::TabList)
            .flex_none()
            .w(px(176.))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(palette.line)
            .children(items)
    }

    fn result(&self, palette: Palette, cx: &Context<Self>) -> impl IntoElement {
        let latest = self.journal.read(cx).latest.as_ref();
        let (text, color) = match latest {
            Some(entry) if entry.is_error => (entry.text.clone(), palette.bad),
            Some(entry) => (entry.text.clone(), palette.text),
            None => (
                "Try something. The outcome shows here.".into(),
                palette.muted,
            ),
        };
        div()
            .id("result")
            .role(Role::Status)
            .flex_none()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(palette.line)
            .bg(palette.panel)
            .text_color(color)
            .child(text!(text))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let page = &self.pages[self.open];
        let content = div()
            .id(page.name)
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .child(
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(page.name)),
                    )
                    .child(page.view.clone()),
            );
        div()
            .focus_scope()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.page)
            .text_color(palette.text)
            .text_sm()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.navigation(palette, cx))
                    .child(content)
                    .child(
                        div()
                            .flex_none()
                            .w(px(360.))
                            .border_l_1()
                            .border_color(palette.line)
                            .child(self.inspector.clone()),
                    ),
            )
            .child(self.result(palette, cx))
            .children(self.overlays.iter().cloned())
            .child(self.airship.clone())
    }
}
