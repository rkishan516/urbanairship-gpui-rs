use airship_gpui::{
    forms::{
        EmailChannel, FormChannels, FormText, ModalOptions, PromptOptions, SubscriptionOptions,
        Translations,
    },
    opt_in_prompt, subscription_form, subscription_modal,
};
use gpui::TestAppContext;

use crate::support::World;

fn email() -> SubscriptionOptions {
    let text = Translations::new("en", FormText::new("I agree."));
    SubscriptionOptions::new(FormChannels::Email(EmailChannel::default()), text)
}

#[gpui::test]
fn an_address_from_the_form_joins_the_contact(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.add_view(|window, cx| subscription_form(email(), window, cx));
    app.click("email");
    app.window.simulate_input("ada@example.com");
    app.click("terms");
    app.click("submit");
    app.until_seen("success");
    let contact = app.airship.contact().id().unwrap();
    let contact = app.server.contact(contact.as_str()).unwrap();
    assert_eq!(contact.channels.len(), 2, "{:?}", contact.channels);
}

#[gpui::test]
fn the_form_opens_as_a_dialog(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    let modal =
        app.add_view(|window, cx| subscription_modal(email(), ModalOptions::default(), window, cx));
    assert!(!app.sees("submit"));
    app.window
        .update(|_, cx| modal.update(cx, |modal, cx| modal.open(cx)));
    app.until_seen("submit");
    app.settle();
    app.press("escape");
    app.until_gone("submit");
}

#[gpui::test]
fn a_yes_to_the_prompt_opts_in(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    let prompt = app.add_view(|_, cx| opt_in_prompt(PromptOptions::alert(), cx));
    app.window
        .update(|_, cx| prompt.update(cx, |prompt, cx| prompt.prompt(cx)));
    app.click("accept");
    app.until_gone("alert");
    app.until("opt-in", |app| {
        app.airship.push().is_opted_in().then_some(())
    });
}
