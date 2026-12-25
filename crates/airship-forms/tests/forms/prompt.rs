use std::{sync::Arc, time::Duration};

use airship_core::Error;
use airship_forms::{
    CustomView, OptInPrompt, OptInStatus, Part, PromptEvent, PromptKind, PromptOptions,
    PromptString, PromptText, Scheme, Suppression, ToastAlign, ToastEdge,
};
use airship_ui::Button;
use gpui::{
    AppContext, Context, Div, Entity, Hsla, InteractiveElement, Modifiers, ParentElement, Styled,
    TestAppContext, VisualTestContext, Window, div, px, red,
};

use crate::support::{Computer, Notifications, click, press, quit, says, settle, show};

const TWO_WEEKS: u64 = 14 * 24 * 60 * 60;

fn start<'a>(
    cx: &'a mut TestAppContext,
    computer: &Computer,
    services: &Arc<Notifications>,
    options: PromptOptions,
) -> (Entity<OptInPrompt>, &'a mut VisualTestContext) {
    start_in(cx, computer, services, options, "en-US")
}

fn start_in<'a>(
    cx: &'a mut TestAppContext,
    computer: &Computer,
    services: &Arc<Notifications>,
    options: PromptOptions,
    locale: &str,
) -> (Entity<OptInPrompt>, &'a mut VisualTestContext) {
    let services = services.clone();
    let environment = computer.environment(locale);
    show(cx, |_, cx| {
        cx.new(|cx| OptInPrompt::new(options, services, environment, cx))
    })
}

/// Asks, and returns everything that happens by the time the prompt has settled.
fn ask(
    prompt: &Entity<OptInPrompt>,
    computer: &Computer,
    act: impl FnOnce(&mut VisualTestContext),
    cx: &mut VisualTestContext,
) -> Vec<PromptEvent> {
    let mut events = cx.events(prompt);
    prompt.update(cx, |prompt, cx| prompt.prompt(cx));
    settle(cx);
    // It takes a moment to slide in.
    computer.wait(1, cx);
    act(cx);
    computer.wait(1, cx);
    std::iter::from_fn(|| events.try_recv().ok()).collect()
}

fn is_shown(cx: &mut VisualTestContext) -> bool {
    settle(cx);
    cx.debug_bounds("alert").is_some()
}

fn paints(cx: &mut VisualTestContext, color: Hsla) -> bool {
    settle(cx);
    let quads = cx.update(|window, _| window.painted_quads());
    quads.iter().any(|quad| quad.background == color.into())
}

#[gpui::test]
fn accepting_opts_the_user_in(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    assert!(!is_shown(cx));
    let accept = |cx: &mut _| click(cx, "accept");
    let events = ask(&prompt, &computer, accept, cx);
    assert_eq!(
        events,
        [
            PromptEvent::Shown,
            PromptEvent::Accepted,
            PromptEvent::Hidden,
            PromptEvent::OptedIn
        ]
    );
    assert!(!is_shown(cx));
    assert_eq!(*services.status.lock(), OptInStatus::OptedIn);

    let events = ask(&prompt, &computer, |_| {}, cx);
    assert_eq!(events, [PromptEvent::Suppressed(Suppression::OptedIn)]);
}

#[gpui::test]
fn denying_leaves_the_user_alone_for_two_weeks(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, first) = start(cx, &computer, &services, PromptOptions::alert());
    let deny = |cx: &mut _| click(cx, "deny");
    let events = ask(&prompt, &computer, deny, first);
    assert_eq!(
        events,
        [PromptEvent::Shown, PromptEvent::Denied, PromptEvent::Hidden]
    );
    drop(prompt);
    quit(first);

    let (prompt, second) = start(cx, &computer, &services, PromptOptions::alert());
    let events = ask(&prompt, &computer, |_| {}, second);
    assert_eq!(
        events,
        [PromptEvent::Suppressed(Suppression::AskedRecently)]
    );
    computer.wait(TWO_WEEKS, second);
    let events = ask(&prompt, &computer, |_| {}, second);
    assert_eq!(events, [PromptEvent::Shown]);
}

#[gpui::test]
fn only_the_first_answer_counts(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    let change_of_mind = |cx: &mut VisualTestContext| {
        let accept = cx.debug_bounds("accept").expect("it is shown").center();
        click(cx, "deny");
        // The prompt is still sliding out.
        computer.wait_millis(20, cx);
        cx.simulate_click(accept, Modifiers::none());
    };
    let events = ask(&prompt, &computer, change_of_mind, cx);
    assert_eq!(
        events,
        [PromptEvent::Shown, PromptEvent::Denied, PromptEvent::Hidden]
    );
    assert_eq!(*services.status.lock(), OptInStatus::Undecided);
}

#[gpui::test]
fn a_prompt_that_nobody_sees_takes_no_answer(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    let mut events = cx.events(&prompt);
    prompt.update(cx, |prompt, cx| {
        prompt.accept(cx);
        prompt.deny(cx);
    });
    settle(cx);
    assert!(events.try_recv().is_err());
    assert_eq!(*services.status.lock(), OptInStatus::Undecided);
}

#[gpui::test]
fn focus_returns_when_the_time_is_up(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.timing.disappear_after = Some(Duration::from_secs(15));
    let (prompt, cx) = start(cx, &computer, &services, options);
    let ignore = |cx: &mut VisualTestContext| {
        press(cx, "tab");
        let before = cx.update(|window, cx| window.focused(cx));
        press(cx, "tab");
        assert_ne!(cx.update(|window, cx| window.focused(cx)), before);
        computer.wait(15, cx);
        assert_eq!(cx.update(|window, cx| window.focused(cx)), before);
    };
    let events = ask(&prompt, &computer, ignore, cx);
    assert_eq!(events, [PromptEvent::Shown, PromptEvent::Hidden]);
}

#[gpui::test]
fn asks_only_who_can_still_decide(cx: &mut TestAppContext) {
    for (status, event) in [
        (
            OptInStatus::Unavailable,
            PromptEvent::Suppressed(Suppression::Unavailable),
        ),
        (
            OptInStatus::OptedOut,
            PromptEvent::Suppressed(Suppression::OptedOut),
        ),
        (OptInStatus::Permitted, PromptEvent::OptedIn),
    ] {
        let computer = Computer::new();
        let services = Notifications::new(status);
        let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
        assert_eq!(ask(&prompt, &computer, |_| {}, cx), [event]);
        assert!(!is_shown(cx));
    }
}

#[gpui::test]
fn appears_and_disappears_on_the_clock_of_the_call(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.automatic = true;
    options.timing.appear_after = Duration::from_secs(5);
    options.timing.disappear_after = Some(Duration::from_secs(15));
    let (prompt, cx) = start(cx, &computer, &services, options);
    let mut events = cx.events(&prompt);
    computer.wait_millis(4_999, cx);
    assert!(!is_shown(cx));
    computer.wait_millis(1, cx);
    assert!(is_shown(cx));
    computer.wait_millis(9_999, cx);
    assert!(is_shown(cx));
    computer.wait(1, cx);
    computer.wait(1, cx);
    assert!(!is_shown(cx), "both delays count from the call");
    assert_eq!(events.try_recv().ok(), Some(PromptEvent::Shown));
    assert_eq!(events.try_recv().ok(), Some(PromptEvent::Hidden));
}

/// Asks with these delays. Returns what happened within a minute, and whether the prompt was
/// on screen two seconds after it was due and at the end.
fn timed(
    appear_after: u64,
    disappear_after: u64,
    cx: &mut TestAppContext,
) -> (Vec<PromptEvent>, [bool; 2]) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.timing.appear_after = Duration::from_secs(appear_after);
    options.timing.disappear_after = Some(Duration::from_secs(disappear_after));
    let (prompt, cx) = start(cx, &computer, &services, options);
    let mut events = cx.events(&prompt);
    prompt.update(cx, |prompt, cx| prompt.prompt(cx));
    settle(cx);
    computer.wait(appear_after, cx);
    computer.wait(1, cx);
    computer.wait(1, cx);
    let soon = is_shown(cx);
    computer.wait(60, cx);
    let events = std::iter::from_fn(|| events.try_recv().ok()).collect();
    (events, [soon, is_shown(cx)])
}

#[gpui::test]
fn a_prompt_that_would_leave_before_it_comes_stays(cx: &mut TestAppContext) {
    assert_eq!(timed(5, 3, cx), (vec![PromptEvent::Shown], [true, true]));
}

#[gpui::test]
fn a_prompt_that_leaves_as_it_comes_is_not_seen(cx: &mut TestAppContext) {
    let seen_and_gone = vec![PromptEvent::Shown, PromptEvent::Hidden];
    assert_eq!(timed(5, 5, cx), (seen_and_gone, [false, false]));
}

#[gpui::test]
fn a_time_on_screen_of_zero_keeps_the_prompt(cx: &mut TestAppContext) {
    assert_eq!(timed(0, 0, cx), (vec![PromptEvent::Shown], [true, true]));
    assert_eq!(timed(5, 0, cx), (vec![PromptEvent::Shown], [true, true]));
}

#[gpui::test]
fn a_prompt_counts_as_asked_when_it_is_called(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.timing.appear_after = Duration::from_secs(5);
    let (prompt, cx) = start(cx, &computer, &services, options);
    prompt.update(cx, |prompt, cx| {
        prompt.prompt(cx);
        // The status of the user is still unknown, so this call does not count.
        prompt.hide(cx);
    });
    let call_off = |cx: &mut VisualTestContext| prompt.update(cx, |prompt, cx| prompt.hide(cx));
    assert_eq!(ask(&prompt, &computer, call_off, cx), []);
    computer.wait(60, cx);
    assert!(!is_shown(cx));
    let events = ask(&prompt, &computer, |_| {}, cx);
    let asked = PromptEvent::Suppressed(Suppression::AskedRecently);
    assert_eq!(events, [asked], "nobody saw it, and it counts all the same");

    computer.wait(TWO_WEEKS, cx);
    assert_eq!(ask(&prompt, &computer, |_| {}, cx), []);
    computer.wait(5, cx);
    assert!(is_shown(cx));
}

#[gpui::test]
fn the_wait_until_the_next_time_counts_whole_seconds(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.timing.ask_again_after = Duration::ZERO;
    let (prompt, cx) = start(cx, &computer, &services, options);
    let mut events = cx.events(&prompt);
    let mut asks_after = |millis| {
        computer.wait_millis(millis, cx);
        prompt.update(cx, |prompt, cx| prompt.prompt(cx));
        settle(cx);
        let outcome = events.try_recv().ok();
        prompt.update(cx, |prompt, cx| prompt.hide(cx));
        settle(cx);
        while events.try_recv().is_ok() {}
        outcome
    };
    let asked = PromptEvent::Suppressed(Suppression::AskedRecently);
    assert_eq!(asks_after(100), Some(PromptEvent::Shown));
    assert_eq!(asks_after(800), Some(asked), "in the same second");
    assert_eq!(asks_after(150), Some(PromptEvent::Shown), "in the next one");
}

#[gpui::test]
fn a_prompt_stays_away_while_the_last_time_lies_ahead(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.timing.ask_again_after = Duration::ZERO;
    let (prompt, cx) = start(cx, &computer, &services, options);
    let deny = |cx: &mut _| click(cx, "deny");
    ask(&prompt, &computer, deny, cx);
    computer.clock.set_back(Duration::from_secs(60));
    let events = ask(&prompt, &computer, |_| {}, cx);
    let asked = PromptEvent::Suppressed(Suppression::AskedRecently);
    assert_eq!(events, [asked], "as on the web");
}

/// Asks once with the options of the prompt as `change` leaves them.
fn ask_once(
    prompt: &Entity<OptInPrompt>,
    change: impl FnOnce(&mut PromptOptions),
    cx: &mut VisualTestContext,
) {
    prompt.update(cx, |prompt, cx| {
        let mut options = prompt.options().clone();
        change(&mut options);
        prompt.prompt_with(options, cx);
    });
    settle(cx);
}

#[gpui::test]
fn one_call_can_ask_in_its_own_way(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    let mut events = cx.events(&prompt);
    let as_a_bell = |options: &mut PromptOptions| {
        options.kind = PromptKind::Bell;
        options.edge = ToastEdge::Bottom;
        options.align = ToastAlign::End;
        options.timing.appear_after = Duration::from_secs(5);
        options.timing.disappear_after = Some(Duration::from_secs(8));
    };
    ask_once(&prompt, as_a_bell, cx);
    computer.wait(4, cx);
    assert!(!is_shown(cx) && cx.debug_bounds("bell").is_none());
    assert!(events.try_recv().is_err(), "it waits as the call says");

    computer.wait(1, cx);
    computer.wait(1, cx);
    let window = cx.update(|window, _| window.viewport_size());
    let bell = cx.debug_bounds("bell").expect("a bell, as the call says");
    assert!(bell.right() > window.width - px(40.));
    assert!(bell.bottom() > window.height - px(40.));
    assert!(!is_shown(cx), "no alert beside it");

    computer.wait(2, cx);
    computer.wait(1, cx);
    assert!(
        cx.debug_bounds("bell").is_none(),
        "it leaves as the call says"
    );
    let seen: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
    assert_eq!(seen, [PromptEvent::Shown, PromptEvent::Hidden]);

    // The next call asks as the prompt was made. The bell and the alert are remembered apart.
    let look = |cx: &mut VisualTestContext| {
        let alert = cx.debug_bounds("alert").expect("an alert again");
        assert!(alert.top() < px(40.));
        assert!(cx.debug_bounds("bell").is_none());
    };
    assert_eq!(ask(&prompt, &computer, look, cx), [PromptEvent::Shown]);
}

#[gpui::test]
fn one_call_can_bring_its_own_texts_and_its_own_wait(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    let deny = |cx: &mut _| click(cx, "deny");
    ask(&prompt, &computer, deny, cx);
    let asked = PromptEvent::Suppressed(Suppression::AskedRecently);
    let again = ask(&prompt, &computer, |_| {}, cx);
    assert_eq!(again, std::slice::from_ref(&asked));

    let mut events = cx.events(&prompt);
    let sooner = |options: &mut PromptOptions| {
        options.timing.ask_again_after = Duration::from_secs(1);
        let text = PromptText::default().set(PromptString::Title, "News from the shop?");
        options.text = options.text.clone().with("en", text);
    };
    ask_once(&prompt, sooner, cx);
    computer.wait(1, cx);
    assert_eq!(events.try_recv().ok(), Some(PromptEvent::Shown));
    assert!(says(cx, "News from the shop?"));
    assert!(says(cx, "Not now"), "the other texts stay");
    click(cx, "deny");
    computer.wait(1, cx);

    // That call counts as asked, and the prompt itself still waits two weeks.
    assert_eq!(ask(&prompt, &computer, |_| {}, cx), [asked]);
    computer.wait(TWO_WEEKS, cx);
    let look = |cx: &mut VisualTestContext| {
        assert!(says(cx, "Turn on notifications?"));
        assert!(!says(cx, "News from the shop?"));
    };
    assert_eq!(ask(&prompt, &computer, look, cx), [PromptEvent::Shown]);
}

#[gpui::test]
fn a_prompt_that_slides_out_does_not_take_the_texts_of_the_next_call(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    let deny_and_ask_again = |cx: &mut VisualTestContext| {
        click(cx, "deny");
        computer.wait_millis(20, cx);
        let other_title = |options: &mut PromptOptions| {
            let text = PromptText::default().set(PromptString::Title, "News from the shop?");
            options.text = options.text.clone().with("en", text);
        };
        ask_once(&prompt, other_title, cx);
        assert!(!says(cx, "News from the shop?"));
    };
    let events = ask(&prompt, &computer, deny_and_ask_again, cx);
    let asked = PromptEvent::Suppressed(Suppression::AskedRecently);
    assert_eq!(events.last(), Some(&asked));
}

#[gpui::test]
fn a_call_with_options_waits_for_the_prompt_that_is_on_its_way(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.timing.appear_after = Duration::from_secs(5);
    let (prompt, cx) = start(cx, &computer, &services, options);
    prompt.update(cx, |prompt, cx| prompt.prompt(cx));
    settle(cx);
    ask_once(&prompt, |options| options.kind = PromptKind::Bell, cx);
    computer.wait(5, cx);
    computer.wait(1, cx);
    assert!(is_shown(cx), "the first call stands");
    assert!(cx.debug_bounds("bell").is_none());
}

#[gpui::test]
fn a_call_that_names_no_scheme_keeps_the_one_of_the_prompt(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.theme.scheme = Some(Scheme::Dark);
    let (prompt, cx) = start(cx, &computer, &services, options);
    let mut once = PromptOptions::alert();
    once.theme.dark.background = red();
    prompt.update(cx, |prompt, cx| prompt.prompt_with(once, cx));
    settle(cx);
    computer.wait(1, cx);
    assert!(is_shown(cx));
    assert!(paints(cx, red()), "the window of the test is light");
}

#[gpui::test]
fn a_refusal_of_the_system_is_reported(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Arc::new(Notifications {
        status: OptInStatus::Undecided.into(),
        refusal: Some(Error::UserDeniedPermission),
    });
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    let accept = |cx: &mut _| click(cx, "accept");
    let events = ask(&prompt, &computer, accept, cx);
    assert_eq!(
        events.last(),
        Some(&PromptEvent::Failed(Error::UserDeniedPermission))
    );
}

#[gpui::test]
fn a_bell_works_with_the_keyboard(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let options = PromptOptions {
        edge: ToastEdge::Bottom,
        align: ToastAlign::End,
        ..PromptOptions::bell()
    };
    let (prompt, cx) = start(cx, &computer, &services, options);
    let events = ask(
        &prompt,
        &computer,
        |cx| {
            let window = cx.update(|window, _| window.viewport_size());
            let bell = cx.debug_bounds("bell").unwrap();
            assert!(bell.right() > window.width - px(40.));
            assert!(bell.bottom() > window.height - px(40.));
            assert!(says(cx, "Turn on notifications?"));
            press(cx, "tab");
            let before = cx.update(|window, cx| window.focused(cx));
            press(cx, "tab enter");
            assert_eq!(cx.update(|window, cx| window.focused(cx)), before);
        },
        cx,
    );
    assert!(events.contains(&PromptEvent::OptedIn));
}

#[gpui::test]
fn texts_follow_the_locale_one_by_one(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    options.automatic = true;
    options.text = options.text.with(
        "fr",
        PromptText::default().set(PromptString::Title, "Des nouvelles de la boutique ?"),
    );
    let (_, french) = start_in(cx, &computer, &services, options.clone(), "fr-BE");
    assert!(says(french, "Des nouvelles de la boutique ?"));
    assert!(says(french, "Plus tard"), "built in");

    let (_, german) = start_in(cx, &Computer::new(), &services, options, "de-DE");
    assert!(says(german, "Not now"));
}

#[gpui::test]
fn texts_are_read_as_the_html_they_are_on_the_web(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = PromptOptions::alert();
    let text = PromptText::default()
        .set(PromptString::Title, "News &amp; <i>offers</i>?")
        .set(
            PromptString::Message,
            "<p>First.</p><p>Second &mdash; <b>really</b>.</p>",
        )
        .set(PromptString::Accept, "<b>Yes</b>, please")
        .set(PromptString::Deny, "<u>No</u> thanks");
    options.text = options.text.with("en", text);
    let (prompt, cx) = start(cx, &computer, &services, options);
    let read_and_accept = |cx: &mut VisualTestContext| {
        for text in [
            "News & offers?",
            "First.",
            "Second — really.",
            "Yes, please",
            "No thanks",
        ] {
            assert!(says(cx, text), "{text}");
        }
        for markup in ["<p>", "&amp;", "<b>", "<u>", "<i>", "&mdash;"] {
            assert!(!says(cx, markup), "{markup}");
        }
        click(cx, "accept");
    };
    let events = ask(&prompt, &computer, read_and_accept, cx);
    assert!(events.contains(&PromptEvent::OptedIn), "{events:?}");
}

/// A prompt the way an app might draw it.
fn own_prompt(prompt: &OptInPrompt, _: &mut Window, cx: &mut Context<OptInPrompt>) -> Div {
    let button = |id: &'static str, label| {
        Button::new(id)
            .debug_selector(move || id.into())
            .child(prompt.text(label))
    };
    div()
        .debug_selector(|| "own-prompt".into())
        .children(prompt.logo())
        .child(prompt.text(PromptString::Title))
        .child(
            button("own-yes", PromptString::Accept)
                .on_click(cx.listener(|prompt, _, _, cx| prompt.accept(cx))),
        )
        .child(
            button("own-no", PromptString::Deny)
                .on_click(cx.listener(|prompt, _, _, cx| prompt.deny(cx))),
        )
}

fn with_own_view(options: PromptOptions) -> PromptOptions {
    PromptOptions {
        view: Some(CustomView::new(own_prompt)),
        ..options
    }
}

#[gpui::test]
fn a_prompt_shows_the_view_of_the_app_and_nothing_else(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = with_own_view(PromptOptions::alert());
    options.edge = ToastEdge::Bottom;
    options.logo = Some("https://shop.example/logo.png".into());
    options.theme = options.theme.style(Part::Logo, |logo, _| logo.bg(red()));
    let (prompt, cx) = start(cx, &computer, &services, options);
    assert!(cx.debug_bounds("own-prompt").is_none(), "nobody asked yet");
    let look_and_accept = |cx: &mut VisualTestContext| {
        assert!(!is_shown(cx));
        let own = cx.debug_bounds("own-prompt").expect("the app's view");
        let window = cx.update(|window, _| window.viewport_size());
        assert!(own.bottom() > window.height - px(40.));
        assert!(says(cx, "Turn on notifications?"));
        assert!(paints(cx, red()), "the logo");
        click(cx, "own-yes");
    };
    let events = ask(&prompt, &computer, look_and_accept, cx);
    assert_eq!(
        events,
        [
            PromptEvent::Shown,
            PromptEvent::Accepted,
            PromptEvent::Hidden,
            PromptEvent::OptedIn
        ]
    );
    assert!(cx.debug_bounds("own-prompt").is_none());
}

#[gpui::test]
fn an_own_prompt_takes_one_answer_and_is_remembered(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let options = with_own_view(PromptOptions::alert());
    let (prompt, cx) = start(cx, &computer, &services, options);
    let change_of_mind = |cx: &mut VisualTestContext| {
        let yes = cx.debug_bounds("own-yes").expect("the app's view").center();
        click(cx, "own-no");
        // The prompt is still sliding out.
        computer.wait_millis(20, cx);
        cx.simulate_click(yes, Modifiers::none());
    };
    let events = ask(&prompt, &computer, change_of_mind, cx);
    assert_eq!(
        events,
        [PromptEvent::Shown, PromptEvent::Denied, PromptEvent::Hidden]
    );
    let events = ask(&prompt, &computer, |_| {}, cx);
    assert_eq!(
        events,
        [PromptEvent::Suppressed(Suppression::AskedRecently)]
    );
}

#[gpui::test]
fn an_own_prompt_leaves_on_time_and_gives_focus_back(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let mut options = with_own_view(PromptOptions::bell());
    options.timing.disappear_after = Some(Duration::from_secs(15));
    let (prompt, cx) = start(cx, &computer, &services, options);
    let ignore = |cx: &mut VisualTestContext| {
        press(cx, "tab");
        let before = cx.update(|window, cx| window.focused(cx));
        press(cx, "tab");
        assert_ne!(cx.update(|window, cx| window.focused(cx)), before);
        assert!(cx.debug_bounds("own-prompt").is_some());
        computer.wait(15, cx);
        assert_eq!(cx.update(|window, cx| window.focused(cx)), before);
    };
    let events = ask(&prompt, &computer, ignore, cx);
    assert_eq!(events, [PromptEvent::Shown, PromptEvent::Hidden]);
    assert!(cx.debug_bounds("own-prompt").is_none());
}

#[gpui::test]
fn one_call_can_bring_its_own_view(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = start(cx, &computer, &services, PromptOptions::alert());
    ask_once(
        &prompt,
        |it| it.view = Some(CustomView::new(own_prompt)),
        cx,
    );
    computer.wait(1, cx);
    assert!(cx.debug_bounds("own-prompt").is_some() && !is_shown(cx));
    click(cx, "own-no");
    computer.wait(TWO_WEEKS + 1, cx);
    let look = |cx: &mut VisualTestContext| assert!(is_shown(cx), "as the prompt was made");
    assert_eq!(ask(&prompt, &computer, look, cx), [PromptEvent::Shown]);
}
