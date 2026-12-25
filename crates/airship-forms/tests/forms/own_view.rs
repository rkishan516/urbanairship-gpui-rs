//! Forms that the app draws itself.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use airship_core::Error;
use airship_forms::{
    CustomView, EmailChannel, FormChannels, FormString, FormText, ModalOptions, SmsChannel,
    SubscriptionEvent, SubscriptionForm, SubscriptionModal, SubscriptionOptions, Translations,
};
use airship_ui::{Button, Toggle};
use gpui::{
    AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, TestAppContext, VisualTestContext, Window, div,
};

use crate::support::{Computer, Sent, Server, click, fill, names, press, says, settle, show};

fn email() -> FormChannels {
    FormChannels::Email(EmailChannel::default())
}

fn both() -> FormChannels {
    let sms = SmsChannel::new("15035550100");
    FormChannels::Both(EmailChannel::default(), sms)
}

fn options<E: IntoElement>(
    channels: FormChannels,
    draw: impl Fn(&SubscriptionForm, &mut Window, &mut Context<SubscriptionForm>) -> E + 'static,
) -> SubscriptionOptions {
    let text = FormText::new("I accept the terms.").set(FormString::Heading, "Ten percent off");
    let mut options = SubscriptionOptions::new(channels, Translations::new("en", text));
    options.view = Some(CustomView::new(draw));
    options
}

/// The questions of a form the way an app might draw them, without a control for the terms.
fn questions(form: &SubscriptionForm, cx: &mut Context<SubscriptionForm>) -> Div {
    let fields = form.fields().enumerate().map(|(ix, field)| {
        let input = div()
            .debug_selector(move || format!("own-field-{ix}"))
            .child(field.input());
        div()
            .child(field.label())
            .child(input)
            .children(field.error())
    });
    let label = form.text(if form.is_submitting() {
        FormString::Submitting
    } else {
        FormString::Submit
    });
    div()
        .debug_selector(|| "own-form".into())
        .child(form.text(FormString::Heading))
        .children(fields)
        .children(form.problem())
        .children(form.terms_error())
        .child(
            Button::new("own-submit")
                .debug_selector(|| "own-submit".into())
                .aria_label(label.plain())
                .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)))
                .child(label),
        )
}

fn own_form(form: &SubscriptionForm, _: &mut Window, cx: &mut Context<SubscriptionForm>) -> Div {
    if form.is_complete() {
        return div().child(form.text(FormString::SuccessHeading));
    }
    let terms = Toggle::checkbox("own-terms", form.accepts_terms())
        .debug_selector(|| "own-terms".into())
        .focus_handle(form.terms_focus())
        .on_change(cx.listener(|form, accepts, _, cx| form.set_accepts_terms(*accepts, cx)))
        .child(form.terms());
    questions(form, cx).child(terms)
}

struct Page<'a> {
    server: Arc<Server>,
    form: Entity<SubscriptionForm>,
    cx: &'a mut VisualTestContext,
}

impl Page<'_> {
    /// The email addresses that reached the server.
    fn emails(&self) -> Vec<String> {
        let sent = self.server.sent().into_iter();
        sent.filter_map(|sent| match sent {
            Sent::Email(address, _) => Some(address),
            Sent::Sms(..) => None,
        })
        .collect()
    }
}

fn open(cx: &mut TestAppContext, options: SubscriptionOptions) -> Page<'_> {
    let server = Arc::new(Server::default());
    let services = server.clone();
    let environment = Computer::new().environment("en-US");
    let (form, cx) = show(cx, |window, cx| {
        cx.new(|cx| SubscriptionForm::new(options, services, environment, window, cx))
    });
    Page { server, form, cx }
}

fn open_in_modal(
    cx: &mut TestAppContext,
    options: SubscriptionOptions,
) -> (Entity<SubscriptionModal>, &mut VisualTestContext) {
    let services = Arc::new(Server::default());
    let environment = Computer::new().environment("en-US");
    let (modal, cx) = show(cx, |window, cx| {
        let modal = ModalOptions::default();
        cx.new(|cx| SubscriptionModal::new(options, modal, services, environment, window, cx))
    });
    modal.update(cx, |modal, cx| modal.open(cx));
    settle(cx);
    (modal, cx)
}

#[gpui::test]
fn a_form_shows_the_view_of_the_app_and_nothing_else(cx: &mut TestAppContext) {
    let page = open(cx, options(email(), own_form));
    let host = page.cx.debug_bounds("host").unwrap();
    let own = page.cx.debug_bounds("own-form").expect("the app's view");
    assert_eq!(own.origin, host.bottom_left(), "no padding around it");
    assert!(page.cx.debug_bounds("submit").is_none());
    assert!(says(page.cx, "Ten percent off") && says(page.cx, "Email address"));
    assert_eq!(names(page.cx, "Form"), ["Ten percent off"]);
}

#[gpui::test]
fn an_own_form_registers_what_the_user_typed(cx: &mut TestAppContext) {
    let page = open(cx, options(email(), own_form));
    let events = Rc::new(RefCell::new(Vec::new()));
    page.cx.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&page.form, move |_, event: &SubscriptionEvent, _| {
            events.borrow_mut().push(event.clone());
        })
        .detach();
    });
    let release = page.server.hold_next();
    fill(page.cx, "own-field-0", "ann@shop.example");
    click(page.cx, "own-terms");
    click(page.cx, "own-submit");
    assert!(says(page.cx, "Signing up"), "while it waits for the answer");

    click(page.cx, "own-terms");
    release.send(()).unwrap();
    settle(page.cx);
    assert!(says(page.cx, "You are signed up"));
    let accepts = page.form.read_with(page.cx, |form, _| form.accepts_terms());
    assert!(accepts, "nobody takes back what is being sent");
    assert_eq!(page.emails(), ["ann@shop.example"]);
    assert!(matches!(
        events.borrow().last(),
        Some(SubscriptionEvent::Registered(_))
    ));
}

#[gpui::test]
fn an_own_form_learns_what_is_wrong(cx: &mut TestAppContext) {
    let page = open(cx, options(email(), own_form));
    fill(page.cx, "own-field-0", "ann");
    click(page.cx, "own-submit");
    assert!(says(page.cx, "Enter an email address like"));
    assert!(says(page.cx, "Accept the terms"));

    page.cx.simulate_input("@shop.example");
    settle(page.cx);
    assert!(
        !says(page.cx, "Enter an email address like"),
        "the wrong field had the focus"
    );
    click(page.cx, "own-submit");
    press(page.cx, "space");
    assert!(
        !says(page.cx, "Accept the terms"),
        "the control for the terms had the focus"
    );
    click(page.cx, "own-submit");
    assert_eq!(page.server.sent().len(), 1);
}

#[gpui::test]
fn an_own_form_shows_the_same_mistake_below_both_fields(cx: &mut TestAppContext) {
    let page = open(cx, options(both(), own_form));
    let refusal = || Error::Validation("unknown address".into());
    page.server.fail_next(refusal());
    page.server.fail_next(refusal());
    fill(page.cx, "own-field-0", "ann@shop.example");
    fill(page.cx, "own-field-1", "+15035550123");
    click(page.cx, "own-terms");
    click(page.cx, "own-submit");
    assert_eq!(page.server.sent().len(), 2);
    let shown = ["email-error-0", "phone-error-0"].map(|row| page.cx.debug_bounds(row).is_some());
    assert_eq!(shown, [true, true]);
}

#[gpui::test]
fn an_own_form_without_a_control_for_the_terms_keeps_the_focus(cx: &mut TestAppContext) {
    let page = open(
        cx,
        options(email(), |form: &_, _: &mut _, cx: &mut _| {
            questions(form, cx)
        }),
    );
    fill(page.cx, "own-field-0", "ann@shop.example");
    press(page.cx, "enter");
    assert!(says(page.cx, "Accept the terms"));
    page.cx.simulate_input(".uk");
    page.form
        .update(page.cx, |form, cx| form.set_accepts_terms(true, cx));
    press(page.cx, "enter");
    assert_eq!(page.emails(), ["ann@shop.example.uk"]);
}

#[gpui::test]
fn an_own_form_opens_in_a_modal_and_can_close_it(cx: &mut TestAppContext) {
    let draw = |form: &SubscriptionForm, _: &mut Window, cx: &mut Context<SubscriptionForm>| {
        let leave = Button::new("own-leave")
            .debug_selector(|| "own-leave".into())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SubscriptionEvent::Dismissed)))
            .child("Not now");
        questions(form, cx).child(leave)
    };
    let (modal, cx) = open_in_modal(cx, options(email(), draw));
    assert!(cx.debug_bounds("panel").is_some() && cx.debug_bounds("close").is_some());
    cx.simulate_input("ann@shop.example");
    settle(cx);
    assert!(says(cx, "ann@shop.example"), "the field has the focus");

    click(cx, "own-leave");
    assert!(!modal.read_with(cx, |modal, _| modal.is_open()));
    assert!(cx.debug_bounds("own-form").is_none());
}

#[gpui::test]
fn an_own_form_may_ask_for_the_address_later(cx: &mut TestAppContext) {
    let is_curious = Rc::new(Cell::new(false));
    let draw =
        move |form: &SubscriptionForm, _: &mut Window, cx: &mut Context<SubscriptionForm>| {
            if is_curious.get() {
                return questions(form, cx);
            }
            let is_curious = is_curious.clone();
            let tell = Button::new("own-teaser")
                .debug_selector(|| "own-teaser".into())
                .on_click(cx.listener(move |_, _, _, cx| {
                    is_curious.set(true);
                    cx.notify();
                }))
                .child("Tell me more");
            div().child(tell)
        };
    let options = || options(email(), draw.clone());
    let (_, first) = open_in_modal(cx, options());
    press(first, "tab enter");
    assert!(first.debug_bounds("own-field-0").is_some(), "by keyboard");

    let (modal, second) = open_in_modal(cx, options());
    press(second, "escape");
    assert!(!modal.read_with(second, |modal, _| modal.is_open()));
}
