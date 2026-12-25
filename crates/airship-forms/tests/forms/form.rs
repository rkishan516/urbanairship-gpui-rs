use std::sync::Arc;

use airship_channel::{CommercialConsent, EmailOptions, TrackingConsent};
use airship_core::{Error, testing::TEST_EPOCH_MS};
use airship_forms::{
    CommercialOptIn, Country, EmailChannel, FormChannels, FormSize, FormString, FormText,
    Registration, SmsChannel, SubscriptionEvent, SubscriptionForm, SubscriptionOptions,
    Translations,
};
use futures::FutureExt;
use gpui::{AppContext, Entity, Pixels, TestAppContext, VisualTestContext, px};
use serde_json::json;

use crate::support::{Computer, Sent, Server, click, fill, names, press, quit, says, settle, show};

const INVALID_EMAIL: &str = "Enter an email address like";
const INVALID_PHONE: &str = "Enter a complete phone number";
const TERMS_REQUIRED: &str = "Accept the terms";

fn options(channels: FormChannels) -> SubscriptionOptions {
    let terms = r#"I accept the <a href="https://shop.example/terms">terms</a>."#;
    SubscriptionOptions::new(channels, Translations::new("en", FormText::new(terms)))
}

fn email() -> FormChannels {
    FormChannels::Email(EmailChannel::default())
}

fn sms() -> SmsChannel {
    SmsChannel::new("15035550100")
        .country(Country::united_states())
        .country(Country::new("GB", "United Kingdom", "44"))
}

struct Page<'a> {
    server: Arc<Server>,
    form: Entity<SubscriptionForm>,
    cx: &'a mut VisualTestContext,
}

fn open(cx: &mut TestAppContext, options: SubscriptionOptions) -> Page<'_> {
    open_in(cx, options, "en-US")
}

fn open_in<'a>(cx: &'a mut TestAppContext, options: SubscriptionOptions, locale: &str) -> Page<'a> {
    let server = Arc::new(Server::default());
    let services = server.clone();
    let environment = Computer::new().environment(locale);
    let (form, cx) = show(cx, |window, cx| {
        cx.new(|cx| SubscriptionForm::new(options, services, environment, window, cx))
    });
    Page { server, form, cx }
}

impl Page<'_> {
    fn typed(&mut self, field: &str) -> bool {
        says(self.cx, field)
    }
}

#[gpui::test]
fn a_corrected_address_is_registered(cx: &mut TestAppContext) {
    let page = open(cx, options(email()));
    let mut events = page.cx.events(&page.form);
    fill(page.cx, "email", "ann@shop");
    click(page.cx, "terms");
    assert!(!says(page.cx, INVALID_EMAIL), "too early to complain");

    click(page.cx, "submit");
    assert!(says(page.cx, INVALID_EMAIL));
    assert_eq!(page.server.sent(), []);

    // Focus is back in the field, so typing goes on where it stopped.
    page.cx.simulate_input(".example");
    assert!(!says(page.cx, INVALID_EMAIL), "it is correct now");
    click(page.cx, "submit");

    let consent = EmailOptions {
        commercial: CommercialConsent::OptedIn(TEST_EPOCH_MS),
        transactional_opted_in_ms: Some(TEST_EPOCH_MS),
        ..EmailOptions::default()
    };
    assert_eq!(
        page.server.sent(),
        [Sent::Email("ann@shop.example".into(), consent)]
    );
    assert!(says(page.cx, "You are signed up"));
    assert!(page.cx.debug_bounds("submit").is_none());
    let registered = SubscriptionEvent::Registered(Registration::Email {
        address: "ann@shop.example".into(),
        channel_id: "channel-1".into(),
    });
    let last = std::iter::from_fn(|| events.try_recv().ok()).last();
    assert_eq!(last, Some(registered));
}

#[gpui::test]
fn the_keyboard_is_enough(cx: &mut TestAppContext) {
    let page = open(cx, options(email()));
    press(page.cx, "tab tab");
    page.cx.simulate_input("ann@shop.example");
    press(page.cx, "enter");
    assert!(says(page.cx, TERMS_REQUIRED));
    assert_eq!(page.server.sent(), []);

    // Focus went to the terms.
    press(page.cx, "space");
    assert!(!says(page.cx, TERMS_REQUIRED));
    let terms = page.cx.update(|window, cx| window.focused(cx));
    press(page.cx, "shift-tab enter");
    assert_eq!(page.server.sent().len(), 1);
    assert!(says(page.cx, "You are signed up"));

    // The form is gone, and the keyboard still works.
    press(page.cx, "tab");
    let focused = page.cx.update(|window, cx| window.focused(cx));
    assert!(focused.is_some_and(
        |f| Some(&f) != terms.as_ref() && page.cx.update(|window, _| f.is_rendered(window))
    ));
}

#[gpui::test]
fn a_failure_keeps_what_was_typed(cx: &mut TestAppContext) {
    let mut page = open(cx, options(email()));
    fill(page.cx, "email", "ann@shop.example");
    click(page.cx, "terms");

    page.server.fail_next(Error::Network("offline".into()));
    click(page.cx, "submit");
    assert!(says(page.cx, "cannot be reached"));
    assert!(page.typed("ann@shop.example"));

    page.server.fail_next(Error::Http {
        status: 400,
        body: "no such domain".into(),
    });
    click(page.cx, "submit");
    assert!(says(page.cx, "This was not accepted"));
    assert!(!says(page.cx, "cannot be reached"));
    assert!(!says(page.cx, "no such domain"));

    page.server.fail_next(Error::DataCollectionDisabled);
    click(page.cx, "submit");
    assert!(says(page.cx, "That did not work"));

    press(page.cx, "end");
    page.cx.simulate_input("s");
    assert!(!says(page.cx, "That did not work"));
    press(page.cx, "enter");
    assert!(says(page.cx, "You are signed up"));
    assert!(
        matches!(page.server.sent().last(), Some(Sent::Email(a, _)) if a == "ann@shop.examples")
    );
}

#[gpui::test]
fn submitting_twice_sends_once(cx: &mut TestAppContext) {
    let page = open(cx, options(email()));
    fill(page.cx, "email", "ann@shop.example");
    click(page.cx, "terms");
    let answer = page.server.hold_next();
    click(page.cx, "submit");
    assert!(says(page.cx, "Signing up"));

    click(page.cx, "submit");
    click(page.cx, "email");
    press(page.cx, "enter");
    page.cx
        .update(|window, cx| page.form.update(cx, |form, cx| form.submit(window, cx)));
    page.cx.simulate_input("changed");
    assert!(!says(page.cx, "changed"));

    answer.send(()).unwrap();
    settle(page.cx);
    assert!(says(page.cx, "You are signed up"));
    assert_eq!(page.server.sent().len(), 1);
}

#[gpui::test]
fn a_registration_outlives_the_window(cx: &mut TestAppContext) {
    let page = open(cx, options(email()));
    fill(page.cx, "email", "ann@shop.example");
    click(page.cx, "terms");
    let answer = page.server.hold_next();
    click(page.cx, "submit");
    drop(page.form);
    quit(page.cx);
    assert!(!answer.is_canceled());
}

#[gpui::test]
fn a_confirmation_email_gets_its_properties(cx: &mut TestAppContext) {
    let properties = json!({ "place": "shop" }).as_object().cloned().unwrap();
    let given = properties.clone();
    let channel = EmailChannel {
        commercial: CommercialOptIn::Double {
            properties: Some(Arc::new(move || {
                let given = given.clone();
                async move { Ok(given) }.boxed()
            })),
        },
        ..EmailChannel::default()
    };
    let page = open(cx, options(FormChannels::Email(channel)));
    fill(page.cx, "email", "ann@shop.example");
    click(page.cx, "terms");
    click(page.cx, "submit");
    let consent = EmailOptions {
        commercial: CommercialConsent::DoubleOptIn,
        transactional_opted_in_ms: Some(TEST_EPOCH_MS),
        properties,
        ..EmailOptions::default()
    };
    assert_eq!(
        page.server.sent(),
        [Sent::Email("ann@shop.example".into(), consent)]
    );
    assert!(says(page.cx, "You are signed up"));
}

#[gpui::test]
fn consent_to_tracking_is_dated_when_the_form_is_submitted(cx: &mut TestAppContext) {
    let channel = EmailChannel {
        open_tracking: Some(true),
        click_tracking: Some(false),
        ..EmailChannel::default()
    };
    let page = open(cx, options(FormChannels::Email(channel)));
    fill(page.cx, "email", "ann@shop.example");
    click(page.cx, "terms");
    click(page.cx, "submit");
    let sent = page.server.sent();
    let [Sent::Email(_, options)] = sent.as_slice() else {
        panic!("not one email address: {sent:?}");
    };
    let (yes, no) = (
        TrackingConsent::OptedIn(TEST_EPOCH_MS),
        TrackingConsent::OptedOut(TEST_EPOCH_MS),
    );
    assert_eq!(options.open_tracking, Some(yes));
    assert_eq!(options.click_tracking, Some(no));
}

#[gpui::test]
fn phone_numbers_follow_the_chosen_country(cx: &mut TestAppContext) {
    let page = open(cx, options(FormChannels::Sms(sms())));
    fill(page.cx, "phone", "020 7946 0958");
    click(page.cx, "terms");
    click(page.cx, "submit");
    assert!(says(page.cx, INVALID_PHONE));

    click(page.cx, "country");
    press(page.cx, "down enter");
    assert!(!says(page.cx, INVALID_PHONE));
    click(page.cx, "submit");
    assert_eq!(
        page.server.sent(),
        [Sent::Sms("442079460958".into(), "15035550100".into())]
    );
}

fn sms_only(countries: impl IntoIterator<Item = Country>) -> SubscriptionOptions {
    let channel = SmsChannel::new("15035550100");
    let channel = countries.into_iter().fold(channel, SmsChannel::country);
    options(FormChannels::Sms(channel))
}

#[gpui::test]
fn a_north_american_number_is_checked_as_on_the_web(cx: &mut TestAppContext) {
    for country in [Country::united_states(), Country::canada()] {
        let page = open(cx, sms_only([country]));
        assert!(
            !says(page.cx, "+1"),
            "the web shows no code beside the field"
        );
        click(page.cx, "terms");

        fill(page.cx, "phone", "503/555/0142");
        click(page.cx, "submit");
        assert!(says(page.cx, INVALID_PHONE));
        assert_eq!(page.server.sent(), []);

        fill(page.cx, "phone", "+1 (503) 555-0142");
        click(page.cx, "submit");
        assert_eq!(
            page.server.sent(),
            [Sent::Sms("15035550142".into(), "15035550100".into())]
        );
    }
}

#[gpui::test]
fn a_form_without_a_country_takes_a_number_in_full(cx: &mut TestAppContext) {
    let page = open(cx, sms_only([]));
    click(page.cx, "terms");
    // The web takes neither the zeros that stand for a plus sign nor a national number.
    for national in ["0044 20 7946 0958", "020 7946 0958"] {
        fill(page.cx, "phone", national);
        click(page.cx, "submit");
        assert!(says(page.cx, INVALID_PHONE), "{national}");
    }
    assert_eq!(page.server.sent(), []);

    fill(page.cx, "phone", "+44 20 7946 0958");
    click(page.cx, "submit");
    assert_eq!(
        page.server.sent(),
        [Sent::Sms("442079460958".into(), "15035550100".into())]
    );
}

#[gpui::test]
fn another_country_shows_its_code_and_takes_a_national_number(cx: &mut TestAppContext) {
    let page = open(cx, sms_only([Country::new("GB", "United Kingdom", "44")]));
    assert!(says(page.cx, "+44"));
    fill(page.cx, "phone", "020 7946 0958");
    click(page.cx, "terms");
    click(page.cx, "submit");
    assert_eq!(
        page.server.sent(),
        [Sent::Sms("442079460958".into(), "15035550100".into())]
    );
}

#[gpui::test]
fn a_form_for_both_retries_only_what_failed(cx: &mut TestAppContext) {
    let page = open(
        cx,
        options(FormChannels::Both(EmailChannel::default(), sms())),
    );
    click(page.cx, "terms");
    click(page.cx, "submit");
    assert!(says(page.cx, "Enter an email address or a phone number"));

    page.cx.simulate_input("ann@shop.example");
    fill(page.cx, "phone", "503 555 0142");
    page.server.fail_next(Error::Timeout);
    click(page.cx, "submit");
    assert!(says(page.cx, "cannot be reached"));
    assert_eq!(page.server.sent().len(), 2);
    assert!(says(page.cx, "ann@shop.example"));

    click(page.cx, "submit");
    let sent = page.server.sent();
    assert_eq!(sent.len(), 3);
    assert!(matches!(&sent[2], Sent::Email(address, _) if address == "ann@shop.example"));
    assert!(says(page.cx, "You are signed up"));
}

#[gpui::test]
fn keys_still_reach_the_page_after_giving_up_on_the_second_address(cx: &mut TestAppContext) {
    let page = open(
        cx,
        options(FormChannels::Both(EmailChannel::default(), sms())),
    );
    fill(page.cx, "email", "ann@shop.example");
    fill(page.cx, "phone", "503 555 0142");
    click(page.cx, "terms");
    page.server.fail_next(Error::Timeout);
    click(page.cx, "submit");

    fill(page.cx, "email", "");
    press(page.cx, "enter");
    assert!(says(page.cx, "You are signed up"));
    assert!(page.cx.update(|window, cx| {
        let focused = window.focused(cx);
        focused.is_some_and(|focused| focused.is_rendered(window))
    }));
}

#[gpui::test]
fn a_form_for_both_takes_one_address(cx: &mut TestAppContext) {
    let page = open(
        cx,
        options(FormChannels::Both(EmailChannel::default(), sms())),
    );
    fill(page.cx, "phone", "503 555 0142");
    click(page.cx, "terms");
    click(page.cx, "submit");
    assert_eq!(
        page.server.sent(),
        [Sent::Sms("15035550142".into(), "15035550100".into())]
    );
    assert!(says(page.cx, "You are signed up"));
}

#[gpui::test]
fn a_link_in_the_terms_opens_without_accepting_them(cx: &mut TestAppContext) {
    let page = open(cx, options(email()));
    fill(page.cx, "email", "ann@shop.example");
    // To the submit button, the terms, and the link in them.
    press(page.cx, "tab tab tab enter");
    assert_eq!(
        page.cx.opened_url().as_deref(),
        Some("https://shop.example/terms")
    );
    click(page.cx, "submit");
    assert!(says(page.cx, TERMS_REQUIRED));
}

#[gpui::test]
fn texts_follow_the_locale_one_by_one(cx: &mut TestAppContext) {
    let mut options = options(email());
    options.text = options.text.with(
        "fr",
        FormText::new("J'accepte les conditions.").set(FormString::Submit, "Je m'abonne"),
    );
    let page = open_in(cx, options, "fr-CA");
    assert!(says(page.cx, "J'accepte les conditions."));
    assert!(says(page.cx, "Je m'abonne"));
    assert!(says(page.cx, "Adresse e-mail"), "built in");
}

#[gpui::test]
fn an_unknown_language_gets_the_default_texts(cx: &mut TestAppContext) {
    let page = open_in(cx, options(email()), "de-DE");
    assert!(says(page.cx, "I accept the terms."));
    assert!(says(page.cx, "Email address"));
}

fn with_text(channels: FormChannels, text: FormText) -> SubscriptionOptions {
    let mut options = options(channels);
    options.text = Translations::new("en", text);
    options
}

fn register(page: &mut Page<'_>) {
    fill(page.cx, "email", "ann@shop.example");
    click(page.cx, "terms");
    click(page.cx, "submit");
    assert_eq!(page.server.sent().len(), 1);
}

#[gpui::test]
fn a_heading_shows_only_when_the_app_gives_one(cx: &mut TestAppContext) {
    let mut bare = options(email());
    bare.size = FormSize::Large;
    let page = open(cx, bare);
    assert!(page.cx.debug_bounds("Heading-0").is_none(), "none given");
    // Only the padding of the form stands above its first field.
    let host = page.cx.debug_bounds("host").unwrap();
    let field = page.cx.debug_bounds("email").unwrap();
    assert_eq!(field.top() - host.bottom(), px(24.));
    assert_eq!(
        names(page.cx, "Form"),
        ["Sign up"],
        "named after its button"
    );

    let text = FormText::new("Terms.").set(FormString::Heading, "Ten percent off");
    let page = open(cx, with_text(email(), text));
    assert!(page.cx.debug_bounds("Heading-0").is_some());
    assert_eq!(names(page.cx, "Form"), ["Ten percent off"]);
}

#[gpui::test]
fn a_success_message_shows_only_when_the_app_gives_one(cx: &mut TestAppContext) {
    let mut page = open(cx, options(email()));
    register(&mut page);
    assert!(says(page.cx, "You are signed up"));
    assert!(
        page.cx.debug_bounds("SuccessMessage-0").is_none(),
        "none given"
    );
    assert_eq!(names(page.cx, "Status"), ["You are signed up"]);

    let text = FormText::new("Terms.").set(FormString::SuccessMessage, "See you soon.");
    let mut page = open(cx, with_text(email(), text));
    register(&mut page);
    assert!(page.cx.debug_bounds("SuccessMessage-0").is_some());
    assert_eq!(names(page.cx, "Status"), ["See you soon."]);
}

#[gpui::test]
fn an_address_to_confirm_has_a_message_of_its_own_only_when_the_app_gives_one(
    cx: &mut TestAppContext,
) {
    let double = || {
        FormChannels::Email(EmailChannel {
            commercial: CommercialOptIn::Double { properties: None },
            ..EmailChannel::default()
        })
    };
    let mut page = open(cx, options(double()));
    register(&mut page);
    assert!(
        page.cx.debug_bounds("SuccessMessage-0").is_none(),
        "none given"
    );

    // The Web SDK has one message for every kind of opt-in.
    let text = FormText::new("Terms.").set(FormString::SuccessMessage, "See you soon.");
    let mut page = open(cx, with_text(double(), text.clone()));
    register(&mut page);
    assert!(says(page.cx, "See you soon."));

    let text = text.set(FormString::ConfirmMessage, "Look into your inbox.");
    let mut page = open(cx, with_text(double(), text.clone()));
    register(&mut page);
    assert!(says(page.cx, "Look into your inbox.") && !says(page.cx, "See you soon."));

    let mut page = open(cx, with_text(email(), text));
    register(&mut page);
    assert!(
        says(page.cx, "See you soon."),
        "nothing to confirm after a single opt-in"
    );
}

#[gpui::test]
fn the_size_decides_where_the_button_goes(cx: &mut TestAppContext) {
    let small = open(cx, options(email()));
    let bounds = |cx: &mut VisualTestContext| {
        (
            cx.debug_bounds("email").unwrap(),
            cx.debug_bounds("submit").unwrap(),
        )
    };
    let (field, button) = bounds(small.cx);
    assert!(field.right() <= button.left() && button.top() < field.bottom());

    let mut large = options(email());
    large.size = FormSize::Large;
    let large = open(cx, large);
    let (field, button) = bounds(large.cx);
    assert!(field.bottom() <= button.top());
}

/// On the web every one of these texts goes into the page as HTML.
fn html_texts() -> SubscriptionOptions {
    let terms = concat!(
        "<p>I accept:</p>",
        r#"<ul><li>the <a href="https://shop.example/terms">terms</a></li>"#,
        "<li>the &lt;small&gt; print &copy; 2026</li></ul>",
    );
    let text = FormText::new(terms)
        .set(FormString::Heading, "Sign <b>up</b> &amp; save")
        .set(FormString::Submit, "<span>Join</span> us")
        .set(
            FormString::Footer,
            "<p>One.</p><p>Two <xyz>three</xyz>.</p>",
        )
        .set(FormString::InvalidEmail, "<strong>No</strong> address")
        .set(FormString::SuccessHeading, "<em>Thanks</em>!")
        .set(FormString::SuccessMessage, "See <code>you</code> soon.");
    let mut options = options(email());
    options.text = Translations::new("en", text);
    options
}

#[gpui::test]
fn texts_are_read_as_the_html_they_are_on_the_web(cx: &mut TestAppContext) {
    let page = open(cx, html_texts());
    for text in [
        "Sign up & save",
        "Join us",
        "I accept:",
        "the terms",
        "the <small> print © 2026",
        "One.",
        "Two three.",
    ] {
        assert!(says(page.cx, text), "{text}");
    }
    for markup in ["<b>", "&amp;", "<span>", "<p>", "<li>", "<xyz>", "&copy;"] {
        assert!(!says(page.cx, markup), "{markup}");
    }

    fill(page.cx, "email", "ann@shop");
    click(page.cx, "terms");
    click(page.cx, "submit");
    assert!(says(page.cx, "No address") && !says(page.cx, "<strong>"));

    page.cx.simulate_input(".example");
    click(page.cx, "submit");
    assert_eq!(page.server.sent().len(), 1);
    assert!(says(page.cx, "Thanks!") && says(page.cx, "See you soon."));
    assert!(!says(page.cx, "<em>") && !says(page.cx, "<code>"));
}

#[gpui::test]
fn a_link_in_a_list_of_the_terms_opens(cx: &mut TestAppContext) {
    let page = open(cx, html_texts());
    fill(page.cx, "email", "ann@shop.example");
    // To the submit button, the terms, and the link in their list.
    press(page.cx, "tab tab tab enter");
    assert_eq!(
        page.cx.opened_url().as_deref(),
        Some("https://shop.example/terms")
    );
}

#[gpui::test]
fn paragraphs_and_lists_stand_where_a_browser_puts_them(cx: &mut TestAppContext) {
    let page = open(cx, html_texts());
    let mut row = |selector| page.cx.debug_bounds(selector).expect(selector);
    let is_near = |one: Pixels, other: Pixels| (one - other).abs() < px(0.5);

    let [intro, first, second] = ["terms-0", "terms-1", "terms-2"].map(&mut row);
    assert!(
        is_near(first.left() - intro.left(), px(40.)),
        "the items of a list stand 40 pixels further in"
    );
    // The small form writes 14 pixels high, and a paragraph keeps that much room.
    assert!(is_near(first.top() - intro.bottom(), px(14.)));
    assert!(
        is_near(second.top(), first.bottom()),
        "no room between items"
    );

    let [one, two] = ["Footer-0", "Footer-1"].map(&mut row);
    assert!(is_near(two.top() - one.bottom(), px(14.)));
    assert!(is_near(one.left(), two.left()));
}
