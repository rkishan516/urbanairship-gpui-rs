use airship_gpui::{
    forms::{
        Country, EmailChannel, FormChannels, FormString, FormText, ModalOptions, SmsChannel,
        SubscriptionEvent, SubscriptionForm, SubscriptionModal, SubscriptionOptions, Translations,
    },
    subscription_form, subscription_modal,
};
use gpui::{AnyView, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::{
    journal::{complain, say},
    kit::{self, Palette},
    themes,
};

pub struct Forms {
    form: Entity<SubscriptionForm>,
    modal: Entity<SubscriptionModal>,
}

const TERMS: &str = r#"I agree to the <a href="https://example.com/terms">terms</a>."#;

impl Forms {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sms = SmsChannel::new("15035550100")
            .country(Country::united_states())
            .country(Country::new("GB", "United Kingdom", "44"));
        let mut both = SubscriptionOptions::new(
            FormChannels::Both(EmailChannel::default(), sms),
            Translations::new("en", FormText::new(TERMS)),
        );
        let text = FormText::new(TERMS).set(FormString::Heading, "Ten percent off your next trip");
        let mut email = SubscriptionOptions::new(
            FormChannels::Email(EmailChannel::default()),
            Translations::new("en", text),
        );
        both.theme = themes::forms();
        email.theme = themes::forms();
        let form = subscription_form(both, window, cx);
        cx.subscribe(&form, |_, _, event, cx| match event {
            SubscriptionEvent::Edited | SubscriptionEvent::Dismissed => {}
            SubscriptionEvent::Registered(_) => say("The address joined the contact", cx),
            SubscriptionEvent::Failed(error) => complain(error, cx),
        })
        .detach();
        Self {
            form,
            modal: subscription_modal(email, ModalOptions::default(), window, cx),
        }
    }

    pub fn modal(&self) -> AnyView {
        self.modal.clone().into()
    }
}

impl Render for Forms {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let hint = "Registers an email address or a phone number with the contact.";
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                kit::section("Subscription form", hint, palette).child(kit::row().child(
                    kit::button("Open the form as a dialog", palette).on_click(cx.listener(
                        |page, _, _, cx| {
                            page.modal.update(cx, |modal, cx| modal.open(cx));
                        },
                    )),
                )),
            )
            .child(self.form.clone())
    }
}
