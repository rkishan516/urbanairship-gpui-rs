//! Draws the dialogs that add and remove addresses.

use airship_layout::markdown;
use airship_remote::preference_center::{Prompt, PromptButton};
use airship_ui::{Button, Modal, RichText, SpanStyle, TextSpan};
use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, accesskit::Live,
    div, prelude::FluentBuilder, px, text,
};

use super::{
    PreferenceCenterView,
    address_form::AddressForm,
    addresses::{Dialog, spoken_address},
};
use crate::{text::PreferenceCenterText, theme::PreferenceCenterColors};

const SUBMIT: SharedString = SharedString::new_static("dialog/submit");
const CANCEL: SharedString = SharedString::new_static("dialog/cancel");

/// The buttons, which are the same ones when a dialog takes the place of another.
pub(super) struct DialogFocus {
    pub(super) submit: FocusHandle,
    pub(super) cancel: FocusHandle,
}

/// What the dialogs have in common.
struct Sheet {
    title: SharedString,
    description: Option<SharedString>,
    /// The address that it is about.
    address: Option<(SharedString, SharedString)>,
    footer: Option<String>,
    submit: PromptButton,
    cancel: Option<PromptButton>,
}

impl Sheet {
    fn prompt(prompt: &Prompt, text: &PreferenceCenterText) -> Self {
        let cancel = prompt.cancel_button.clone();
        let cancel = cancel.unwrap_or_else(|| PromptButton {
            text: text.cancel.to_string(),
            content_description: None,
        });
        Self {
            title: prompt.display.title.clone().into(),
            description: prompt.display.description.clone().map(SharedString::from),
            address: None,
            footer: prompt.display.footer.clone(),
            submit: prompt.submit_button.clone(),
            cancel: Some(cancel),
        }
    }
}

impl PreferenceCenterView {
    pub(super) fn dialog(
        &self,
        colors: &PreferenceCenterColors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Modal> {
        let dialog = self.addresses.dialog.as_ref()?;
        let mut form = None;
        let (sheet, first) = match dialog {
            Dialog::Add(add) => {
                add.paint(&self.text, colors, cx);
                form = Some(&**add);
                (
                    Sheet::prompt(&add.action.view, &self.text),
                    add.focus_handle(cx),
                )
            }
            Dialog::Remove { channel, action } => {
                let address = channel.address.clone().into();
                let spoken = spoken_address(&channel.address, &self.text);
                let sheet = Sheet {
                    address: Some((address, spoken)),
                    ..Sheet::prompt(&action.view, &self.text)
                };
                // Enter must not remove anything by accident.
                (sheet, self.dialog_focus.cancel.clone())
            }
            Dialog::Message(message) => {
                let sheet = Sheet {
                    title: message.name.clone().into(),
                    description: message.description.clone().map(SharedString::from),
                    address: None,
                    footer: None,
                    submit: message.button.clone(),
                    cancel: None,
                };
                (sheet, self.dialog_focus.submit.clone())
            }
        };
        let is_sending = form.is_some_and(|form| form.sending);
        let fonts = &self.theme.fonts;
        let space = self.theme.spacing;
        let muted =
            |words: SharedString| div().text_color(colors.secondary_text).child(text!(words));
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(space.chip)
            .children(sheet.cancel.map(|cancel| {
                dialog_button(
                    self.plain_button(CANCEL, cancel.text.clone().into(), colors),
                    cancel,
                )
                .focus_handle(&self.dialog_focus.cancel)
                .on_click(cx.listener(|view, _, _, cx| view.close_dialog(cx)))
            }))
            .child(
                dialog_button(
                    self.filled_button(SUBMIT, sheet.submit.text.clone().into(), colors),
                    sheet.submit,
                )
                .focus_handle(&self.dialog_focus.submit)
                .disabled(is_sending)
                .on_click(cx.listener(|view, _, window, cx| view.submit_dialog(window, cx))),
            );
        let panel = fonts
            .body
            .on(div())
            .id("dialog/panel")
            .debug_selector(|| "dialog/panel".into())
            .w(px(420.))
            .max_w_full()
            .max_h(window.viewport_size().height - space.page * 2.)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(space.item_y)
            .p(space.item_x)
            .rounded(space.corner_radius)
            .bg(colors.surface)
            .text_color(colors.text)
            .when_some(fonts.family.clone(), |panel, family| {
                panel.font_family(family)
            })
            .child(
                fonts
                    .section_title
                    .on(div())
                    .id("dialog/title")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(sheet.title.clone())
                    .child(sheet.title.clone()),
            )
            .children(sheet.address.map(|(address, spoken)| {
                fonts
                    .label
                    .on(div())
                    .id("dialog/address")
                    .role(Role::Paragraph)
                    .aria_label(spoken)
                    .child(address)
            }))
            .children(sheet.description.map(muted))
            .children(form.map(|form| self.fields(form, colors)))
            .children(sheet.footer.map(|footer| self.footer_text(&footer, colors)))
            .child(buttons);
        Some(
            Modal::new("dialog")
                .label(sheet.title)
                .initial_focus(&first)
                .on_dismiss(cx.listener(|view, _, _, cx| view.close_dialog(cx)))
                .p(space.page)
                .child(panel),
        )
    }

    fn submit_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.addresses.dialog {
            Some(Dialog::Add(_)) => self.submit_address(window, cx),
            Some(Dialog::Remove { channel, action }) => {
                self.remove(channel.clone(), (**action).clone(), window, cx);
            }
            Some(Dialog::Message(_)) => self.close_dialog(cx),
            None => {}
        }
    }

    fn fields(&self, form: &AddressForm, colors: &PreferenceCenterColors) -> Div {
        let fonts = &self.theme.fonts;
        // The fields carry their names for assistive technology themselves.
        let name = |name: SharedString| fonts.label.on(div()).child(name);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(form.country_name(&self.text).map(name))
            .children(form.country.clone())
            .child(name(form.name(&self.text)))
            .child(form.input.clone())
            .children(form.error(&self.text).map(|error| {
                div()
                    .id("dialog/error")
                    .role(Role::Alert)
                    .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
                    .text_color(colors.error)
                    .child(text!(error))
            }))
    }

    /// The small print, which can have links.
    fn footer_text(&self, source: &str, colors: &PreferenceCenterColors) -> AnyElement {
        let services = self.services.clone();
        let accent: Hsla = colors.accent;
        let spans = markdown::parse(source).into_iter().map(|run| {
            let link = run.style.link.map(SharedString::from);
            TextSpan::new(
                run.text,
                SpanStyle {
                    weight: run.style.bold.then_some(FontWeight::BOLD),
                    italic: run.style.italic,
                    strikethrough: run.style.strikethrough,
                    underline: link.is_some(),
                    color: link.is_some().then_some(accent),
                    link,
                    ..SpanStyle::default()
                },
            )
        });
        div()
            .text_color(colors.secondary_text)
            .child(
                RichText::new("dialog/footer", spans)
                    .focus_ring(accent)
                    .on_link(move |link, _, cx| services.open_url(link, cx)),
            )
            .into_any_element()
    }
}

fn dialog_button(element: Button, button: PromptButton) -> Button {
    element.when_some(button.content_description, |element, spoken| {
        element.aria_label(spoken)
    })
}
