//! Draws the contact's email addresses and phone numbers.

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, div, text,
};

use super::{
    PreferenceCenterView,
    addresses::{Dialog, spoken_address},
};
use crate::{
    rows::{AddControl, Address, Addresses, RemoveControl, ResendControl},
    theme::PreferenceCenterColors,
};

impl PreferenceCenterView {
    pub(super) fn addresses(
        &mut self,
        addresses: Addresses,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Addresses {
            channels,
            empty,
            retry,
            add,
        } = addresses;
        let empty = empty.filter(|_| channels.is_empty()).map(|empty| {
            let body = self.theme.fonts.body.on(div());
            body.text_color(colors.secondary_text).child(text!(empty))
        });
        let mut elements: Vec<AnyElement> = channels
            .into_iter()
            .map(|address| self.address(address, colors, cx).into_any_element())
            .collect();
        elements.extend(empty.map(IntoElement::into_any_element));
        elements.extend(retry.map(|key| self.load_failed(key, colors, cx)));
        elements.extend(add.map(|add| self.add_button(*add, colors, cx)));
        elements
    }

    fn load_failed(
        &mut self,
        retry: SharedString,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self.control_focus(&retry, cx);
        let message = self.text.addresses_failed.clone();
        let words = self.theme.fonts.body.on(div());
        let words = words.flex_1().min_w_0().text_color(colors.error);
        let button = self.plain_button(retry, self.text.retry.clone(), colors);
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(self.theme.spacing.chip)
            .child(words.child(text!(message)))
            .child(
                button
                    .focus_handle(&focus)
                    .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
            )
            .into_any_element()
    }

    fn address(
        &mut self,
        address: Address,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Address {
            channel,
            pending,
            resend,
            remove,
        } = address;
        let spoken = spoken_address(&channel.address, &self.text);
        let channel_id = channel.channel_id.clone();
        let shown = SharedString::from(channel.address.clone());

        let resend = resend.map(|ResendControl { key, resend }| {
            let focus = self.control_focus(&key, cx);
            let label = SharedString::from(resend.button.text.clone());
            let name = resend.button.content_description.clone();
            let name = name.map_or_else(|| label.clone(), SharedString::from);
            let channel = channel.clone();
            self.plain_button(key.clone(), label, colors)
                .focus_handle(&focus)
                .aria_label(format!("{name}, {spoken}"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.resend(key.clone(), resend.clone(), channel.clone(), window, cx);
                }))
        });
        let remove = remove.map(|RemoveControl { key, action }| {
            let focus = self.control_focus(&key, cx);
            let label = action.button.text.clone();
            let label = label.map_or_else(|| self.text.remove.clone(), SharedString::from);
            let name = action.button.content_description.clone();
            let name = name.map_or_else(|| label.clone(), SharedString::from);
            self.plain_button(key, label, colors)
                .focus_handle(&focus)
                .aria_label(format!("{name}, {spoken}"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    let (channel, action) = (channel.clone(), Box::new(action.clone()));
                    view.open(Dialog::Remove { channel, action }, window, cx);
                }))
        });

        let fonts = &self.theme.fonts;
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                fonts
                    .label
                    .on(div())
                    .id("address")
                    .role(Role::Paragraph)
                    .aria_label(spoken.clone())
                    .child(shown),
            )
            .children(pending.map(|pending| {
                let body = fonts.body.on(div());
                body.text_color(colors.secondary_text).child(text!(pending))
            }));
        div()
            .id(SharedString::from(channel_id))
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(self.theme.spacing.chip)
            .child(words)
            .children(resend)
            .children(remove)
    }

    fn add_button(
        &mut self,
        control: AddControl,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self.control_focus(&control.key, cx);
        let button = &control.action.button;
        let label = button
            .text
            .clone()
            .or_else(|| button.content_description.clone())
            .unwrap_or_else(|| control.action.view.display.title.clone());
        let name = button.content_description.clone();
        let name = name.unwrap_or_else(|| label.clone());
        self.plain_button(control.key.clone(), label.into(), colors)
            .focus_handle(&focus)
            .aria_label(name)
            .on_click(cx.listener(move |view, _, window, cx| {
                view.open_add(control.clone(), window, cx);
            }))
            .into_any_element()
    }
}
