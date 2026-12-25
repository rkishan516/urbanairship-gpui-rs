use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

use airship_core::Error;
use airship_forms::{
    Automatic, EmailChannel, FormChannels, FormText, ModalEvent, ModalOptions, SmsChannel,
    SubscriptionModal, SubscriptionOptions, Timing, Translations,
};
use gpui::{
    App, AppContext, Entity, Modifiers, TestAppContext, VisualTestContext, Window, point, px,
};

use crate::support::{Computer, Server, click, fill, press, quit, says, settle, show};

const WEEK: u64 = 7 * 24 * 60 * 60;

/// Appears after 20 s, leaves after 15 s and asks again after a week.
fn automatic() -> Automatic {
    Automatic::new(Timing {
        appear_after: Duration::from_secs(20),
        disappear_after: Some(Duration::from_secs(15)),
        ask_again_after: Duration::from_secs(WEEK),
    })
}

fn start<'a>(
    cx: &'a mut TestAppContext,
    computer: &Computer,
    server: &Arc<Server>,
    automatic: Option<Automatic>,
) -> (Entity<SubscriptionModal>, &'a mut VisualTestContext) {
    let channels = FormChannels::Email(EmailChannel::default());
    start_with(cx, computer, server, channels, automatic)
}

fn start_with<'a>(
    cx: &'a mut TestAppContext,
    computer: &Computer,
    server: &Arc<Server>,
    channels: FormChannels,
    automatic: Option<Automatic>,
) -> (Entity<SubscriptionModal>, &'a mut VisualTestContext) {
    let options = ModalOptions {
        automatic,
        ..ModalOptions::default()
    };
    show(cx, make(computer, server, channels, options))
}

fn start_as<'a>(
    cx: &'a mut TestAppContext,
    computer: &Computer,
    server: &Arc<Server>,
    options: ModalOptions,
) -> (Entity<SubscriptionModal>, &'a mut VisualTestContext) {
    let channels = FormChannels::Email(EmailChannel::default());
    show(cx, make(computer, server, channels, options))
}

fn make(
    computer: &Computer,
    server: &Arc<Server>,
    channels: FormChannels,
    options: ModalOptions,
) -> impl FnOnce(&mut Window, &mut App) -> Entity<SubscriptionModal> + use<> {
    let texts = Translations::new("en", FormText::new("I accept the terms."));
    let form = SubscriptionOptions::new(channels, texts);
    let services = server.clone();
    let environment = computer.environment("en-US");
    |window, cx| {
        cx.new(|cx| SubscriptionModal::new(form, options, services, environment, window, cx))
    }
}

fn is_open(cx: &mut VisualTestContext) -> bool {
    settle(cx);
    cx.debug_bounds("panel").is_some()
}

fn open(modal: &Entity<SubscriptionModal>, cx: &mut VisualTestContext) -> bool {
    let opened = modal.update(cx, |modal, cx| modal.open(cx));
    settle(cx);
    opened
}

fn sign_up(cx: &mut VisualTestContext) {
    // The field has focus already.
    cx.simulate_input("ann@shop.example");
    click(cx, "terms");
    click(cx, "submit");
}

#[gpui::test]
fn an_ignored_modal_leaves_and_returns_after_a_week(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (_, first) = start(cx, &computer, &server, Some(automatic()));
    computer.wait_millis(19_999, first);
    assert!(!is_open(first));
    computer.wait_millis(1, first);
    assert!(is_open(first));
    computer.wait_millis(14_999, first);
    assert!(is_open(first));
    computer.wait_millis(1, first);
    assert!(!is_open(first));
    quit(first);

    let (_, second) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(60, second);
    assert!(!is_open(second), "asked a minute ago");
    computer.wait(WEEK, second);
    assert!(!is_open(second), "decided once per start");
    quit(second);

    let (_, third) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, third);
    assert!(is_open(third));
}

#[gpui::test]
fn typing_keeps_the_modal(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (_, cx) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, cx);
    cx.simulate_input("a");
    computer.wait(60, cx);
    assert!(is_open(cx));
}

#[gpui::test]
fn a_registered_user_is_asked_again_like_anyone_else(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let (_, first) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, first);
    sign_up(first);
    assert_eq!(server.sent().len(), 1);
    assert!(says(first, "You are signed up"));
    computer.wait_millis(4_999, first);
    assert!(is_open(first));
    computer.wait_millis(1, first);
    assert!(!is_open(first));
    quit(first);

    let (_, second) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, second);
    assert!(!is_open(second), "asked less than a week ago");
    quit(second);

    computer.clock.advance(Duration::from_secs(WEEK));
    let (_, third) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, third);
    assert!(
        is_open(third),
        "the Web SDK does not remember a registration"
    );
}

#[gpui::test]
fn the_app_can_spare_registered_users(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let sparing = Automatic {
        skip_registered: true,
        ..automatic()
    };
    let (_, first) = start(cx, &computer, &server, Some(sparing.clone()));
    computer.wait(20, first);
    sign_up(first);
    computer.wait(5, first);
    assert!(!is_open(first));
    quit(first);

    computer.clock.advance(Duration::from_secs(100 * WEEK));
    let (modal, second) = start(cx, &computer, &server, Some(sparing));
    computer.wait(20, second);
    assert!(!is_open(second));
    assert!(open(&modal, second), "the app still can");
}

#[gpui::test]
fn modals_share_one_memory_unless_the_app_names_them(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let (_, news) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, news);
    assert!(is_open(news));
    quit(news);

    let texts = FormChannels::Sms(SmsChannel::new("15035550100"));
    let (_, offers) = start_with(cx, &computer, &server, texts, Some(automatic()));
    computer.wait(20, offers);
    assert!(!is_open(offers), "the other modal asked a moment ago");
    quit(offers);

    let named = ModalOptions {
        id: "survey".into(),
        automatic: Some(automatic()),
        ..ModalOptions::default()
    };
    let (_, survey) = start_as(cx, &computer, &server, named);
    computer.wait(20, survey);
    assert!(is_open(survey));
}

#[gpui::test]
fn a_modal_stays_away_while_the_last_time_lies_ahead(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let at_once = || Some(Automatic::new(Timing::default()));
    let (_, first) = start(cx, &computer, &server, at_once());
    assert!(is_open(first));
    quit(first);

    computer.clock.set_back(Duration::from_secs(60));
    let (_, second) = start(cx, &computer, &server, at_once());
    assert!(!is_open(second), "as on the web");
    computer.wait(59, second);
    assert!(!is_open(second), "decided once per start");
    quit(second);

    computer.clock.advance(Duration::from_secs(2));
    let (_, third) = start(cx, &computer, &server, at_once());
    assert!(is_open(third));
}

#[gpui::test]
fn a_time_on_screen_of_zero_keeps_the_modal(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let timing = Timing {
        disappear_after: Some(Duration::ZERO),
        ..Timing::default()
    };
    let (_, cx) = start(cx, &computer, &server, Some(Automatic::new(timing)));
    assert!(is_open(cx));
    computer.wait(60, cx);
    assert!(is_open(cx), "zero means that it does not leave by itself");
}

#[gpui::test]
fn a_delay_of_zero_after_success_keeps_the_modal(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let options = ModalOptions {
        dismiss_after_success: Some(Duration::ZERO),
        ..ModalOptions::default()
    };
    let (modal, cx) = start_as(cx, &computer, &server, options);
    open(&modal, cx);
    sign_up(cx);
    assert_eq!(server.sent().len(), 1);
    computer.wait(60, cx);
    assert!(is_open(cx), "zero means that the user closes it");
}

#[gpui::test]
fn a_reset_form_stays_open(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (modal, cx) = start(cx, &computer, &server, None);
    open(&modal, cx);
    sign_up(cx);
    computer.wait(1, cx);
    let form = modal.read_with(cx, |modal, _| modal.form().clone());
    form.update(cx, |form, cx| form.reset(cx));
    settle(cx);
    computer.wait(60, cx);
    assert!(is_open(cx), "the user may add another address");

    fill(cx, "email", "bob@shop.example");
    click(cx, "terms");
    click(cx, "submit");
    computer.wait(60, cx);
    assert!(!is_open(cx));
}

#[gpui::test]
fn giving_up_on_the_second_address_ends_the_form(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let both = FormChannels::Both(EmailChannel::default(), SmsChannel::new("15035550100"));
    let (modal, cx) = start_with(cx, &computer, &server, both, None);
    open(&modal, cx);
    cx.simulate_input("ann@shop.example");
    fill(cx, "phone", "4915550142");
    click(cx, "terms");
    server.fail_next(Error::Timeout);
    click(cx, "submit");
    computer.wait(60, cx);
    assert!(is_open(cx), "one address is still open");

    fill(cx, "email", "");
    click(cx, "submit");
    assert!(says(cx, "You are signed up"));
    assert_eq!(server.sent().len(), 2);
    computer.wait(5, cx);
    assert!(!is_open(cx));
}

#[gpui::test]
fn the_app_can_veto_without_using_up_the_question(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let may_open = Rc::new(Cell::new(false));
    let automatic = Automatic {
        predicate: Some(Rc::new({
            let may_open = may_open.clone();
            move |_| may_open.get()
        })),
        ..automatic()
    };
    let (_, first) = start(cx, &computer, &server, Some(automatic.clone()));
    computer.wait(20, first);
    assert!(!is_open(first));
    quit(first);

    may_open.set(true);
    let (_, second) = start(cx, &computer, &server, Some(automatic));
    computer.wait(20, second);
    assert!(is_open(second));
}

#[gpui::test]
fn opening_by_hand_cancels_the_timing(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (modal, first) = start(cx, &computer, &server, Some(automatic()));
    assert!(open(&modal, first));
    computer.wait(60, first);
    assert!(is_open(first), "nobody closed it");
    assert!(modal.update(first, |modal, cx| modal.close(cx)));
    assert!(!modal.update(first, |modal, cx| modal.close(cx)));
    computer.wait(60, first);
    assert!(!is_open(first));
    drop(modal);
    quit(first);

    let (_, second) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, second);
    assert!(is_open(second), "opening by hand does not count as asking");
}

#[gpui::test]
fn focus_stays_inside_until_escape(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (modal, cx) = start(cx, &computer, &server, None);
    let mut events = cx.events(&modal);
    press(cx, "tab");
    let host = cx.update(|window, cx| window.focused(cx));
    assert!(host.is_some());
    assert!(open(&modal, cx));

    let mut seen = Vec::new();
    for _ in 0..4 {
        let focused = cx.update(|window, cx| window.focused(cx));
        assert_ne!(focused, host);
        seen.push(focused);
        press(cx, "tab");
    }
    let focused = cx.update(|window, cx| window.focused(cx));
    assert_eq!(focused, seen[0], "field, button, terms, close and around");

    press(cx, "escape");
    assert!(!is_open(cx));
    assert_eq!(cx.update(|window, cx| window.focused(cx)), host);
    assert_eq!(events.try_recv().ok(), Some(ModalEvent::Opened));
    assert_eq!(events.try_recv().ok(), Some(ModalEvent::Closed));
}

#[gpui::test]
fn the_cross_and_the_backdrop_close_it(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (modal, cx) = start(cx, &computer, &server, None);
    open(&modal, cx);
    click(cx, "close");
    assert!(!is_open(cx));

    open(&modal, cx);
    cx.simulate_input("ann");
    cx.simulate_click(point(px(4.), px(4.)), Modifiers::none());
    assert!(!is_open(cx));
    open(&modal, cx);
    assert!(says(cx, "ann"), "what was typed is still there");
}

/// Another modal in the same window.
fn beside(
    cx: &mut VisualTestContext,
    computer: &Computer,
    server: &Arc<Server>,
) -> Entity<SubscriptionModal> {
    let channels = FormChannels::Email(EmailChannel::default());
    cx.update(make(computer, server, channels, ModalOptions::default()))
}

#[gpui::test]
fn only_one_modal_is_open_in_a_window(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (first, cx) = start(cx, &computer, &server, None);
    let second = beside(cx, &computer, &server);
    assert!(open(&first, cx));
    assert!(!open(&first, cx));
    assert!(!open(&second, cx));
    first.update(cx, |modal, cx| modal.close(cx));
    assert!(open(&second, cx));
    drop(second);
    settle(cx);
    assert!(
        open(&first, cx),
        "an open modal that is gone blocks nothing"
    );
}

#[gpui::test]
fn a_modal_does_not_keep_one_in_another_window_away(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (first, first_cx) = start(cx, &computer, &server, None);
    assert!(open(&first, first_cx));
    let (second, second_cx) = start(cx, &computer, &server, None);
    assert!(open(&second, second_cx));
    assert!(is_open(second_cx));
    quit(second_cx);
    assert!(first.read_with(cx, |modal, _| modal.is_open()));
}

#[gpui::test]
fn a_registration_goes_on_behind_a_closed_modal(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let (modal, cx) = start(cx, &computer, &server, None);
    open(&modal, cx);
    let answer = server.hold_next();
    sign_up(cx);
    press(cx, "escape");
    assert!(!is_open(cx));
    answer.send(()).unwrap();
    settle(cx);
    let form = modal.read_with(cx, |modal, _| modal.form().clone());
    assert!(form.read_with(cx, |form, _| form.is_complete()));

    open(&modal, cx);
    assert!(!says(cx, "ann@shop.example"), "ready for another address");
    assert!(cx.debug_bounds("submit").is_some());
}

#[gpui::test]
fn correcting_mistakes_keeps_the_modal(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let (_, cx) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, cx);
    computer.wait(14, cx);
    click(cx, "submit");
    assert!(says(cx, "Enter an email address like"));
    computer.wait(60, cx);
    assert!(is_open(cx), "the mistakes are still on screen");
}

#[gpui::test]
fn a_refused_opening_keeps_the_timing(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (modal, cx) = start(cx, &computer, &server, Some(automatic()));
    let other = beside(cx, &computer, &server);
    assert!(open(&other, cx));
    assert!(!open(&modal, cx), "another modal is open");
    other.update(cx, |other, cx| other.close(cx));
    computer.wait(20, cx);
    assert!(is_open(cx), "it still comes by itself");
}

#[gpui::test]
fn opening_an_open_modal_keeps_it(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::default());
    let (modal, cx) = start(cx, &computer, &server, Some(automatic()));
    computer.wait(20, cx);
    assert!(!open(&modal, cx), "it is open already");
    computer.wait(60, cx);
    assert!(is_open(cx), "the app wants it open");
}

#[gpui::test]
fn a_registration_outlives_the_modal(cx: &mut TestAppContext) {
    let (computer, server) = (Computer::new(), Arc::new(Server::default()));
    let both = FormChannels::Both(EmailChannel::default(), SmsChannel::new("15035550100"));
    let (_, first) = start_with(cx, &computer, &server, both, Some(automatic()));
    computer.wait(20, first);
    first.simulate_input("ann@shop.example");
    fill(first, "phone", "4915550142");
    click(first, "terms");
    let answer = server.hold_next();
    click(first, "submit");
    assert_eq!(server.sent().len(), 1);
    quit(first);
    answer.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(server.sent().len(), 2, "the user asked for both addresses");

    computer.clock.advance(Duration::from_secs(2 * WEEK));
    let sparing = Automatic {
        skip_registered: true,
        ..automatic()
    };
    let (_, second) = start(cx, &computer, &server, Some(sparing));
    computer.wait(20, second);
    assert!(!is_open(second), "signed up already");
}
