use std::{sync::Arc, time::Duration};

use airship::PushMessage;
use airship_ui::{Button, ImageFit, RemoteImage, Scheme};
use gpui::{
    Anchor, Animation, AnimationExt, AppContext, Context, Entity, FontWeight, Hsla, IntoElement,
    Render, Role, SharedString, Task, Window, anchored, deferred, div, ease_out_quint, point,
    prelude::*, px, rgb,
};

use crate::sdk::Sdk;

/// Below modals, like every toast.
const PRIORITY: usize = 900;
const TIME_ON_SCREEN: Duration = Duration::from_secs(8);
const SLIDE: Duration = Duration::from_millis(250);

/// The notifications in the corner of the window, the newest at the bottom.
#[derive(Default)]
pub(crate) struct Cards(Vec<Card>);

struct Card {
    tag: SharedString,
    push: Arc<PushMessage>,
    icon: Option<Entity<RemoteImage>>,
    image: Option<Entity<RemoteImage>>,
    timer: Option<Task<()>>,
}

struct Colors {
    surface: Hsla,
    border: Hsla,
    text: Hsla,
    secondary: Hsla,
    hovered: Hsla,
    accent: Hsla,
}

impl Colors {
    fn new(scheme: Scheme) -> Self {
        Self {
            surface: scheme.pick(rgb(0xffffff), rgb(0x23262d)).into(),
            border: scheme.pick(rgb(0xd9dce3), rgb(0x3b404b)).into(),
            text: scheme.pick(rgb(0x1a1d23), rgb(0xf2f4f8)).into(),
            secondary: scheme.pick(rgb(0x565d6b), rgb(0xaeb5c2)).into(),
            hovered: scheme.pick(rgb(0xf1f3f7), rgb(0x2f343d)).into(),
            accent: scheme.pick(rgb(0x1d4ed8), rgb(0x93b4ff)).into(),
        }
    }
}

impl Cards {
    pub fn show(&mut self, tag: SharedString, push: Arc<PushMessage>, cx: &mut Context<Self>) {
        self.0.retain(|card| card.tag != tag);
        self.0.push(Card {
            icon: push.icon.clone().map(|url| picture(url, cx)),
            image: push.image.clone().map(|url| picture(url, cx)),
            timer: None,
            tag: tag.clone(),
            push,
        });
        self.run_timer(&tag, cx);
        cx.notify();
    }

    pub fn remove(&mut self, tag: &SharedString, cx: &mut Context<Self>) {
        self.0.retain(|card| card.tag != *tag);
        cx.notify();
    }

    fn run_timer(&mut self, tag: &SharedString, cx: &mut Context<Self>) {
        let Some(card) = self.0.iter_mut().find(|card| card.tag == *tag) else {
            return;
        };
        if card.push.require_interaction {
            return;
        }
        let tag = tag.clone();
        card.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TIME_ON_SCREEN).await;
            this.update(cx, |this, cx| this.dismiss(&tag, cx)).ok();
        }));
    }

    fn pause_timer(&mut self, tag: &SharedString) {
        if let Some(card) = self.0.iter_mut().find(|card| card.tag == *tag) {
            card.timer = None;
        }
    }

    fn dismiss(&mut self, tag: &SharedString, cx: &mut Context<Self>) {
        self.remove(tag, cx);
        super::dismissed(tag, cx);
    }

    fn respond(&mut self, tag: &SharedString, button: Option<&str>, cx: &mut Context<Self>) {
        self.remove(tag, cx);
        super::respond(tag, button, cx);
    }
}

fn picture(url: String, cx: &mut Context<Cards>) -> Entity<RemoteImage> {
    let loader = cx.global::<Sdk>().images.clone();
    cx.new(|cx| {
        let mut image = RemoteImage::new(url, loader, cx);
        image.set_fit(ImageFit::Contain, cx);
        image.set_style(|style| style.size_full().rounded_md(), cx);
        image
    })
}

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.0.is_empty() {
            return div().into_any_element();
        }
        let viewport = window.viewport_size();
        let margin = px(16.);
        let colors = Colors::new(Scheme::from(window.appearance()));
        let cards = self
            .0
            .iter()
            .map(|card| card.draw(&colors, cx).into_any_element());
        let column = div()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(360.).min(viewport.width - margin * 2.))
            .children(cards);
        let corner = point(viewport.width - margin, viewport.height - margin);
        deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .position(corner)
                .child(column),
        )
        .with_priority(PRIORITY)
        .into_any_element()
    }
}

impl Card {
    fn draw(&self, colors: &Colors, cx: &mut Context<Cards>) -> impl IntoElement {
        let tag = self.tag.clone();
        let close_label = cx.global::<Sdk>().hooks.words.dismiss_notification.clone();
        let hovered = colors.hovered;
        div()
            .id(self.tag.clone())
            .role(Role::Status)
            .debug_selector(|| "airship-notification".into())
            .relative()
            .occlude()
            .flex()
            .flex_col()
            .rounded_xl()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .shadow_lg()
            .overflow_hidden()
            .text_color(colors.text)
            .on_hover(cx.listener({
                let tag = tag.clone();
                move |this, is_hovered: &bool, _, cx| {
                    if *is_hovered {
                        this.pause_timer(&tag);
                    } else {
                        this.run_timer(&tag, cx);
                    }
                }
            }))
            .child(
                div()
                    .flex()
                    .items_start()
                    .p_1()
                    .child(self.draw_body(colors, cx))
                    .child(
                        Button::new("dismiss")
                            .debug_selector(|| "airship-notification-dismiss".into())
                            .aria_label(close_label)
                            .flex_none()
                            .size_7()
                            .rounded_full()
                            .text_color(colors.secondary)
                            .hover(move |style| style.bg(hovered))
                            .on_click(cx.listener({
                                let tag = tag.clone();
                                move |this, _, _, cx| this.dismiss(&tag, cx)
                            }))
                            .child("\u{2715}"),
                    ),
            )
            .children((!self.push.buttons.is_empty()).then(|| self.draw_buttons(colors, cx)))
            .with_animation(
                "arrive",
                Animation::new(SLIDE).with_easing(ease_out_quint()),
                |card, shown| card.left(px(48.) * (1. - shown)).opacity(shown),
            )
    }

    fn draw_body(&self, colors: &Colors, cx: &mut Context<Cards>) -> impl IntoElement {
        let tag = self.tag.clone();
        let hovered = colors.hovered;
        let title = self.push.title.clone().map(|title| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(gpui::text!(SharedString::from(title)))
        });
        let alert = self.push.alert.clone().unwrap_or_default();
        let texts = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .text_sm()
            .children(title)
            .child(
                div()
                    .text_color(colors.secondary)
                    .child(gpui::text!(SharedString::from(alert))),
            );
        let icon = self.icon.clone();
        let image = self.image.clone();
        Button::new("open")
            .debug_selector(|| "airship-notification-open".into())
            .flex_1()
            .min_w_0()
            .p_3()
            .rounded_lg()
            .hover(move |style| style.bg(hovered))
            .on_click(cx.listener(move |this, _, _, cx| this.respond(&tag, None, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_3()
                            .children(icon.map(|icon| div().flex_none().size_10().child(icon)))
                            .child(texts),
                    )
                    .children(image.map(|image| div().w_full().h(px(150.)).child(image))),
            )
    }

    fn draw_buttons(&self, colors: &Colors, cx: &mut Context<Cards>) -> impl IntoElement {
        let hovered = colors.hovered;
        let buttons = self.push.buttons.iter().enumerate().map(|(index, button)| {
            let (tag, id) = (self.tag.clone(), button.id.clone());
            let selector = format!("airship-notification-{id}");
            Button::new(("button", index))
                .debug_selector(move || selector.clone())
                .flex_1()
                .min_w_0()
                .flex()
                .justify_center()
                .px_2()
                .py_2()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.accent)
                .hover(move |style| style.bg(hovered))
                .on_click(cx.listener(move |this, _, _, cx| this.respond(&tag, Some(&id), cx)))
                .child(gpui::text!(SharedString::from(button.label.clone())))
        });
        div()
            .flex()
            .border_t_1()
            .border_color(colors.border)
            .children(buttons)
    }
}
