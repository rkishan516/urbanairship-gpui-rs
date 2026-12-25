use std::{cell::RefCell, rc::Rc};

use airship_gpui::{
    forms::{
        CustomView, EmailChannel, FormChannels, FormText, ModalOptions, OptInPrompt, PromptEvent,
        PromptOptions, Registration, SubscriptionForm, SubscriptionOptions, Suppression,
        Translations,
    },
    opt_in_prompt, subscription_form, subscription_modal,
    ui::{Button, Scheme, Toggle},
};
use gpui::{
    Context, Div, Hsla, InteractiveElement, Modifiers, ParentElement, TestAppContext, Window, blue,
    div, green, red,
};

use crate::support::{App, World};

impl App {
    fn sign_up(&mut self) {
        self.click("email");
        self.window.simulate_input("ada@example.com");
        self.click("terms");
        self.click("submit");
        self.until_seen("success");
    }

    fn paints(&mut self, color: Hsla) -> bool {
        self.settle();
        let quads = self.window.update(|window, _| window.painted_quads());
        quads.iter().any(|quad| quad.background == color.into())
    }
}

fn email() -> SubscriptionOptions {
    let text = Translations::new("en", FormText::new("I agree."));
    SubscriptionOptions::new(FormChannels::Email(EmailChannel::default()), text)
}

#[gpui::test]
fn an_address_from_the_form_joins_the_contact(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.add_view(|window, cx| subscription_form(email(), window, cx));
    app.sign_up();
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

#[gpui::test]
fn a_user_who_opted_out_is_not_asked_again(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    drop(app.airship.push().opt_out());
    let prompt = app.add_view(|_, cx| opt_in_prompt(PromptOptions::alert(), cx));
    let mut events = app.window.events(&prompt);
    app.window
        .update(|_, cx| prompt.update(cx, |prompt, cx| prompt.prompt(cx)));
    let event = app.until("answer", |_| events.try_recv().ok());
    assert_eq!(event, PromptEvent::Suppressed(Suppression::OptedOut));
}

#[gpui::test]
fn the_app_hears_of_the_registrations_of_all_forms(cx: &mut TestAppContext) {
    let world = World::new();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let tell = heard.clone();
    let options = world
        .options()
        .on_registration(move |registration, _| tell.borrow_mut().push(registration.clone()));
    let mut app = world.launch_with(options, cx);
    let modal =
        app.add_view(|window, cx| subscription_modal(email(), ModalOptions::default(), window, cx));
    app.window
        .update(|_, cx| modal.update(cx, |modal, cx| modal.open(cx)));
    app.until_seen("submit");
    app.sign_up();
    app.press("escape");
    app.until_gone("success");
    app.add_view(|window, cx| subscription_form(email(), window, cx));
    app.sign_up();
    app.settle();
    let heard = heard.borrow();
    assert_eq!(heard.len(), 2);
    assert!(heard.iter().all(|registration| {
        matches!(registration, Registration::Email { address, .. } if address == "ada@example.com")
    }));
}

#[gpui::test]
fn the_app_hears_of_a_registration_after_the_form_has_left(cx: &mut TestAppContext) {
    let world = World::new();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let tell = heard.clone();
    let options = world
        .options()
        .on_registration(move |registration, _| tell.borrow_mut().push(registration.clone()));
    let mut app = world.launch_with(options, cx);
    let form = app
        .add_view(|window, cx| subscription_form(email(), window, cx))
        .downgrade();
    app.click("email");
    app.window.simulate_input("ada@example.com");
    app.click("terms");
    let submit = app.until_seen("submit").center();
    app.window.simulate_click(submit, Modifiers::none());
    app.leave_page();
    app.until("the registration", |_| heard.borrow().first().cloned());
    assert!(form.upgrade().is_none());
    app.settle();
    assert_eq!(heard.borrow().len(), 1);
}

#[gpui::test]
fn the_app_opens_the_links_of_a_form(cx: &mut TestAppContext) {
    let world = World::new();
    let seen = Rc::new(RefCell::new(None));
    let tell = seen.clone();
    let options = world.options().on_open_url(move |url, is_click, _| {
        *tell.borrow_mut() = Some((url.to_owned(), is_click));
        true
    });
    let mut app = world.launch_with(options, cx);
    let terms = r#"I agree to the <a href="https://ferry.example/terms">terms</a>."#;
    let texts = Translations::new("en", FormText::new(terms));
    let form = SubscriptionOptions::new(FormChannels::Email(EmailChannel::default()), texts);
    app.add_view(|window, cx| subscription_form(form, window, cx));
    app.click("email");
    // To the submit button, the terms, and the link in them.
    for key in ["tab", "tab", "tab", "enter"] {
        app.press(key);
    }
    let seen = app.until("the link", |_| seen.take());
    assert_eq!(seen, ("https://ferry.example/terms".to_owned(), true));
    assert_eq!(app.window.opened_url(), None);
}

#[gpui::test]
fn the_scheme_of_the_app_reaches_forms_and_prompts(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world.options().scheme(Scheme::Dark);
    let mut app = world.launch_with(options, cx);
    let mut prompt = PromptOptions::alert();
    prompt.automatic = true;
    prompt.theme.dark.background = red();
    app.add_view(|_, cx| opt_in_prompt(prompt, cx));
    app.until_seen("alert");
    assert!(app.paints(red()), "the window of the test is light");

    let mut form = email();
    form.theme.dark.background = blue();
    app.add_view(|window, cx| subscription_form(form, window, cx));
    app.until_seen("email");
    assert!(app.paints(blue()));

    let mut light = email();
    light.theme.dark.background = green();
    light.theme.scheme = Some(Scheme::Light);
    app.add_view(|window, cx| subscription_form(light, window, cx));
    app.until_seen("email");
    assert!(!app.paints(green()), "a scheme of its own counts more");
}

/// Answers to the same selectors as the form of the SDK.
fn own_form(form: &SubscriptionForm, _: &mut Window, cx: &mut Context<SubscriptionForm>) -> Div {
    let own = div().debug_selector(|| "own-form".into());
    let named = |name: &'static str| div().debug_selector(move || name.into());
    if form.is_complete() {
        return own.child(named("success").child("Welcome aboard"));
    }
    let terms = Toggle::checkbox("terms", form.accepts_terms())
        .debug_selector(|| "terms".into())
        .on_change(cx.listener(|form, accepts, _, cx| form.set_accepts_terms(*accepts, cx)));
    let submit = Button::new("submit")
        .debug_selector(|| "submit".into())
        .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)));
    own.children(
        form.fields()
            .map(|field| named("email").child(field.input())),
    )
    .child(terms.child(form.terms()))
    .child(submit.child("Sign me up"))
}

#[gpui::test]
fn an_address_from_a_form_that_the_app_draws_joins_the_contact(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    let mut options = email();
    options.view = Some(CustomView::new(own_form));
    app.add_view(|window, cx| subscription_form(options, window, cx));
    app.sign_up();
    assert!(app.sees("own-form"));
    let contact = app.airship.contact().id().unwrap();
    let contact = app.server.contact(contact.as_str()).unwrap();
    assert_eq!(contact.channels.len(), 2, "{:?}", contact.channels);
}

#[gpui::test]
fn a_yes_to_a_prompt_that_the_app_draws_opts_in(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    let mut options = PromptOptions::alert();
    options.automatic = true;
    options.view = Some(CustomView::new(|_: &OptInPrompt, _, cx| {
        Button::new("own-yes")
            .debug_selector(|| "own-yes".into())
            .on_click(cx.listener(|prompt: &mut OptInPrompt, _, _, cx| prompt.accept(cx)))
            .child("Yes please")
    }));
    app.add_view(|_, cx| opt_in_prompt(options, cx));
    app.until_seen("own-yes");
    assert!(!app.sees("alert"));
    app.click("own-yes");
    app.until_gone("own-yes");
    app.until("opt-in", |app| {
        app.airship.push().is_opted_in().then_some(())
    });
}
