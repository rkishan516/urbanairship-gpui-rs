use std::{sync::Arc, time::Duration};

use airship::PushMessage;
use airship_ui::{Button, FocusRing, ImageFit, ImageState, RemoteImage, Scheme, over_pages};
use gpui::{
    Animation, AnimationExt, App, AppContext, Context, Entity, FocusHandle, FontWeight, Hsla,
    IntoElement, Pixels, Point, Role, SharedString, accesskit::Live, div, ease_out_quint, hsla,
    prelude::*, px, rgb,
};

use super::cards::Cards;
use crate::sdk::Sdk;

const SLIDE: Duration = Duration::from_millis(250);

/// One notification in the window.
pub(super) struct Card {
    pub tag: SharedString,
    pub push: Arc<PushMessage>,
    /// Contains the controls.
    pub focus: FocusHandle,
    /// How long the user could see it.
    pub seen: Duration,
    icon: Option<Entity<RemoteImage>>,
    image: Option<Entity<RemoteImage>>,
}

pub(super) struct Colors {
    surface: Hsla,
    border: Hsla,
    text: Hsla,
    secondary: Hsla,
    hovered: Hsla,
    accent: Hsla,
}

impl Colors {
    pub fn new(scheme: Scheme) -> Self {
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

impl Card {
    pub fn new(tag: SharedString, push: Arc<PushMessage>, cx: &mut Context<Cards>) -> Self {
        Self {
            focus: cx.focus_handle(),
            seen: Duration::ZERO,
            icon: push.icon.clone().map(|url| picture(url, cx)),
            image: push.image.clone().map(|url| picture(url, cx)),
            tag,
            push,
        }
    }

    /// `away` is where it comes from, seen from its place.
    pub fn draw(
        &self,
        colors: &Colors,
        away: Point<Pixels>,
        cx: &mut Context<Cards>,
    ) -> impl IntoElement {
        let tag = self.tag.clone();
        let close_label = cx.global::<Sdk>().hooks.words.dismiss_notification.clone();
        let hovered = colors.hovered;
        let card = div()
            .id(self.tag.clone())
            .role(Role::Status)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Polite))
            .debug_selector(|| "airship-notification".into())
            .track_focus(&self.focus)
            .relative()
            .flex_none()
            // The list of cards scrolls under the pointer.
            .block_mouse_except_scroll()
            // A click must not take the keyboard from what the user works on, such as a message
            // that is open below.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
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
                move |this, is_hovered: &bool, _, cx| this.hover(&tag, *is_hovered, cx)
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
            .children((!self.push.buttons.is_empty()).then(|| self.draw_buttons(colors, cx)));
        over_pages("card", card).with_animation(
            "arrive",
            Animation::new(SLIDE).with_easing(ease_out_quint()),
            move |card, shown| {
                let away = away * (1. - shown);
                card.left(away.x).top(away.y).opacity(shown)
            },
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
        let icon = unless_failed(&self.icon, cx);
        let image = unless_failed(&self.image, cx);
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
        // The card would cut a line around the button.
        let ring = FocusRing::Solid {
            width: px(2.),
            color: hsla(0.6, 0.9, 0.55, 1.),
            offset: px(-2.),
        };
        let buttons = self.push.buttons.iter().enumerate().map(|(index, button)| {
            let (tag, id) = (self.tag.clone(), button.id.clone());
            let selector = format!("airship-notification-{id}");
            Button::new(("button", index))
                .debug_selector(move || selector.clone())
                .focus_ring(ring)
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

/// In a browser, a picture that cannot be loaded leaves no gap in the notification.
fn unless_failed(picture: &Option<Entity<RemoteImage>>, cx: &App) -> Option<Entity<RemoteImage>> {
    let picture = picture.clone();
    picture.filter(|picture| picture.read(cx).state() != ImageState::Failed)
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
