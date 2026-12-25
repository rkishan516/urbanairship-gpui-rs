//! What an app reaches with [`Theme::style`], which stands for the style sheet of a web page.

use std::sync::Arc;

use airship_forms::{
    CustomView, EmailChannel, FormChannels, FormString, FormText, ModalOptions, OptInPrompt,
    OptInStatus, Part, PromptOptions, Scheme, SubscriptionForm, SubscriptionModal,
    SubscriptionOptions, Theme, Translations,
};
use gpui::{
    AppContext, Background, Bounds, Hsla, Modifiers, Pixels, Point, Quad, ScaledPixels,
    ScrollDelta, ScrollEvent, Styled, TestAppContext, VisualTestContext, blue, div, green, hsla,
    point, px, red,
};

use crate::support::{Computer, Notifications, Server, click, fill, press, says, settle, show};

const FORM: [Part; 7] = [
    Part::Form,
    Part::Banner,
    Part::Heading,
    Part::Field,
    Part::Terms,
    Part::Submit,
    Part::Footer,
];
const SUCCESS: [Part; 3] = [Part::Form, Part::SuccessHeading, Part::SuccessMessage];
const ANSWERS: [Part; 3] = [Part::FocusedField, Part::HoveredSubmit, Part::Error];
const MODAL: [Part; 3] = [Part::Backdrop, Part::Panel, Part::Close];
const ALERT: [Part; 7] = [
    Part::Alert,
    Part::Logo,
    Part::Title,
    Part::Message,
    Part::Buttons,
    Part::Accept,
    Part::Deny,
];

/// Gives each part a colour of its own.
fn colored(parts: impl IntoIterator<Item = Part>) -> Theme {
    parts.into_iter().fold(Theme::default(), |theme, part| {
        // A button would mix its colour with what lies behind it when the pointer is on it.
        theme.style(part, move |style, _| style.bg(color(part)).opacity(1.))
    })
}

fn color(part: Part) -> Hsla {
    let name = format!("{part:?}");
    let sum = name.bytes().fold(0u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(byte.into())
    });
    hsla((sum % 997) as f32 / 997., 1., 0.5, 1.)
}

fn paints(cx: &mut VisualTestContext, color: Hsla) -> bool {
    settle(cx);
    let quads = cx.update(|window, _| window.painted_quads());
    quads.iter().any(|quad| quad.background == color.into())
}

/// The colour that the user sees at a place.
fn seen(cx: &mut VisualTestContext, place: Point<Pixels>) -> Background {
    settle(cx);
    let (quads, scale) = cx.update(|window, _| (window.painted_quads(), window.scale_factor()));
    let place = place.scale(scale);
    let mut from_the_top = quads.iter().rev();
    let quad = from_the_top.find(|quad| !quad.background.is_transparent() && covers(quad, place));
    quad.expect("something is painted there").background
}

/// Whether a quad covers a place, which it does not outside its round corners.
fn covers(quad: &Quad, place: Point<ScaledPixels>) -> bool {
    let (bounds, radii) = (quad.bounds, quad.corner_radii);
    let (left, right) = (place.x - bounds.left(), bounds.right() - place.x);
    let (top, bottom) = (place.y - bounds.top(), bounds.bottom() - place.y);
    let corners = [
        (left, top, radii.top_left),
        (right, top, radii.top_right),
        (left, bottom, radii.bottom_left),
        (right, bottom, radii.bottom_right),
    ];
    let is_in_all = corners.iter().all(|(x, y, radius)| {
        let [x, y] = [x, y].map(|distance| (radius.0 - distance.0).max(0.));
        x.hypot(y) <= radius.0
    });
    is_in_all && bounds.contains(&place) && quad.content_mask.bounds.contains(&place)
}

/// The boxes that have a border of a colour.
fn bordered(cx: &mut VisualTestContext, color: Hsla) -> Vec<Bounds<ScaledPixels>> {
    settle(cx);
    let quads = cx.update(|window, _| window.painted_quads());
    let bordered = quads.iter().filter(|quad| quad.border_color == color);
    let mut boxes: Vec<_> = bordered.map(|quad| quad.bounds).collect();
    // GPUI paints the sides of a border one by one.
    boxes.dedup();
    boxes
}

/// What the user sees in the four corners of the panel, at a distance from both edges. Close to
/// a round corner that is the backdrop.
fn corners(cx: &mut VisualTestContext, distance: Pixels) -> [Background; 4] {
    let area = bounds(cx, "panel").inset(distance);
    let bottom_left = point(area.left(), area.bottom());
    let places = [
        area.origin,
        area.top_right(),
        bottom_left,
        area.bottom_right(),
    ];
    places.map(|place| seen(cx, place))
}

/// The parts whose colour is nowhere in the window.
fn missing(cx: &mut VisualTestContext, parts: impl IntoIterator<Item = Part>) -> Vec<Part> {
    let parts = parts.into_iter();
    parts.filter(|part| !paints(cx, color(*part))).collect()
}

fn hover(cx: &mut VisualTestContext, selector: &'static str) {
    let place = bounds(cx, selector).center();
    cx.simulate_mouse_move(place, None, Modifiers::none());
    settle(cx);
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    settle(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
}

fn options(theme: Theme) -> SubscriptionOptions {
    let text = FormText::new("I accept the terms.")
        .set(FormString::BannerUrl, "https://shop.example/banner.png")
        .set(FormString::Heading, "Join us")
        .set(FormString::Footer, "Leave at any time.")
        .set(FormString::SuccessHeading, "Thanks")
        .set(FormString::SuccessMessage, "See you soon.");
    let channels = FormChannels::Email(EmailChannel::default());
    let mut options = SubscriptionOptions::new(channels, Translations::new("en", text));
    options.theme = theme;
    options
}

fn form(cx: &mut TestAppContext, theme: Theme) -> &mut VisualTestContext {
    let environment = Computer::new().environment("en-US");
    let (_, cx) = show(cx, |window, cx| {
        let services = Arc::<Server>::default();
        cx.new(|cx| SubscriptionForm::new(options(theme), services, environment, window, cx))
    });
    cx
}

fn modal(cx: &mut TestAppContext, options: SubscriptionOptions) -> &mut VisualTestContext {
    let computer = Computer::new();
    let environment = computer.environment("en-US");
    let (modal, cx) = show(cx, |window, cx| {
        let services = Arc::<Server>::default();
        let modal = ModalOptions::default();
        cx.new(|cx| SubscriptionModal::new(options, modal, services, environment, window, cx))
    });
    modal.update(cx, |modal, cx| modal.open(cx));
    // It takes a moment to fade in.
    computer.wait(1, cx);
    cx
}

fn prompt(cx: &mut TestAppContext, options: PromptOptions) -> &mut VisualTestContext {
    let computer = Computer::new();
    let environment = computer.environment("en-US");
    let services = Notifications::new(OptInStatus::Undecided);
    let (prompt, cx) = show(cx, |_, cx| {
        cx.new(|cx| OptInPrompt::new(options, services, environment, cx))
    });
    prompt.update(cx, |prompt, cx| prompt.prompt(cx));
    settle(cx);
    // It takes a moment to slide in.
    computer.wait(1, cx);
    cx
}

#[gpui::test]
fn every_part_of_a_form_takes_a_style(cx: &mut TestAppContext) {
    let theme = colored(FORM.into_iter().chain(ANSWERS).chain(SUCCESS))
        .style(Part::Banner, |style, _| style.h(px(40.)));
    let cx = form(cx, theme);
    assert_eq!(missing(cx, FORM), []);
    assert_eq!(missing(cx, ANSWERS), ANSWERS, "nobody did anything yet");

    click(cx, "email");
    assert_eq!(missing(cx, [Part::FocusedField]), []);
    hover(cx, "submit");
    assert_eq!(missing(cx, [Part::HoveredSubmit]), []);
    click(cx, "submit");
    assert_eq!(missing(cx, [Part::Error]), []);

    fill(cx, "email", "ann@shop.example");
    click(cx, "terms");
    click(cx, "submit");
    assert_eq!(missing(cx, SUCCESS), []);
}

#[gpui::test]
fn every_part_of_a_modal_takes_a_style(cx: &mut TestAppContext) {
    let theme = colored(MODAL.into_iter().chain([Part::HoveredClose]));
    let cx = modal(cx, options(theme));
    assert_eq!(missing(cx, MODAL), []);
    hover(cx, "close");
    assert_eq!(missing(cx, [Part::HoveredClose]), []);
}

#[gpui::test]
fn every_part_of_a_prompt_takes_a_style(cx: &mut TestAppContext) {
    let hovered = [Part::HoveredAccept, Part::HoveredDeny];
    let options = PromptOptions {
        logo: Some("https://shop.example/logo.png".into()),
        theme: colored(ALERT.into_iter().chain(hovered)),
        ..PromptOptions::alert()
    };
    let alert = prompt(cx, options);
    assert_eq!(missing(alert, ALERT), []);
    hover(alert, "accept");
    assert_eq!(missing(alert, [Part::HoveredAccept]), []);
    hover(alert, "deny");
    assert_eq!(missing(alert, [Part::HoveredDeny]), []);

    let options = PromptOptions {
        theme: colored([Part::Bell, Part::HoveredBell]),
        ..PromptOptions::bell()
    };
    let bell = prompt(cx, options);
    assert_eq!(missing(bell, [Part::Bell]), []);
    hover(bell, "bell");
    assert_eq!(missing(bell, [Part::HoveredBell]), []);
}

#[gpui::test]
fn a_style_can_differ_in_the_dark(cx: &mut TestAppContext) {
    let theme = |scheme| Theme {
        scheme,
        ..Theme::default().style(Part::Form, |style, scheme| {
            style.bg(scheme.pick(red(), green()))
        })
    };
    let light = form(cx, theme(None));
    assert!(paints(light, red()), "the window of the test is light");
    let dark = form(cx, theme(Some(Scheme::Dark)));
    assert!(paints(dark, green()) && !paints(dark, red()));
}

#[gpui::test]
fn a_second_style_of_a_part_adds_to_the_first(cx: &mut TestAppContext) {
    let theme = Theme::default()
        .style(Part::Submit, |style, _| style.bg(red()).h(px(90.)))
        .style(Part::Submit, |style, _| style.bg(green()));
    let cx = form(cx, theme);
    assert!(paints(cx, green()) && !paints(cx, red()));
    assert_eq!(bounds(cx, "submit").size.height, px(90.));
}

#[gpui::test]
fn a_mistake_shows_in_the_border_of_a_restyled_field(cx: &mut TestAppContext) {
    let theme = Theme::default().style(Part::Field, |style, _| style.border_color(green()));
    let error = theme.light.error;
    let cx = form(cx, theme);
    assert_eq!(bordered(cx, green()).len(), 1);
    click(cx, "submit");
    // The field with the mistake has focus, and focus has a border of its own.
    press(cx, "tab");
    assert_eq!(bordered(cx, error).len(), 1);
    assert_eq!(bordered(cx, green()), []);
}

#[gpui::test]
fn texts_take_the_size_that_their_part_has(cx: &mut TestAppContext) {
    let rows = ["Heading-0", "terms-0", "Footer-0"];
    let heights = |cx: &mut VisualTestContext| rows.map(|row| bounds(cx, row).size.height);
    let small = heights(form(cx, Theme::default()));
    let theme = [Part::Heading, Part::Terms, Part::Footer]
        .into_iter()
        .fold(Theme::default(), |theme, part| {
            theme.style(part, |style, _| style.text_size(px(48.)))
        });
    let large = heights(form(cx, theme));
    for (row, (small, large)) in rows.iter().zip(small.into_iter().zip(large)) {
        assert!(large > small * 2., "{row} grew from {small} to {large}");
    }
}

#[gpui::test]
fn spacing_and_sizes_are_free(cx: &mut TestAppContext) {
    let theme = Theme::default()
        .style(Part::Form, |style, _| style.p(px(50.)).gap(px(30.)))
        .style(Part::Submit, |style, _| style.w(px(150.)));
    let cx = form(cx, theme);
    let [heading, field, terms, submit] =
        ["Heading-0", "email", "terms", "submit"].map(|part| bounds(cx, part));
    assert_eq!(heading.left(), px(50.));
    assert_eq!(terms.top() - field.bottom(), px(30.));
    assert_eq!(submit.size.width, px(150.));
}

#[gpui::test]
fn a_long_form_scrolls_inside_a_restyled_backdrop(cx: &mut TestAppContext) {
    let theme = Theme::default()
        .style(Part::Backdrop, |style, _| style.p(px(100.)))
        .style(Part::Panel, |style, _| style.w(px(300.)).border(px(10.)))
        .style(Part::Form, |style, _| style.pb(px(3000.)));
    let cx = modal(cx, options(theme));
    let window = cx.update(|window, _| window.viewport_size());
    let panel = bounds(cx, "panel");
    assert_eq!(panel.size.width, px(300.));
    assert_eq!(panel.top(), px(100.));
    assert_eq!(panel.bottom(), window.height - px(100.));
}

#[gpui::test]
fn a_restyled_panel_shows_behind_the_form(cx: &mut TestAppContext) {
    let theme = Theme::default()
        .style(Part::Backdrop, |style, _| style.bg(blue()))
        .style(Part::Panel, |style, _| style.bg(green()).rounded(px(20.)));
    let cx = modal(cx, options(theme));
    assert_eq!(corners(cx, px(2.)), [blue().into(); 4]);
    assert_eq!(corners(cx, px(10.)), [green().into(); 4]);
    let cross = bounds(cx, "close").center();
    assert_eq!(seen(cx, cross), green().into());
}

#[gpui::test]
fn the_box_of_a_long_form_stays_whole_while_it_scrolls_in_a_modal(cx: &mut TestAppContext) {
    let theme = Theme::default()
        .style(Part::Backdrop, |style, _| style.bg(blue()))
        .style(Part::Form, |style, _| {
            let style = style.border(px(4.)).border_color(red()).rounded(px(20.));
            style.bg(green()).pb(px(3000.))
        });
    let cx = modal(cx, options(theme));
    let scale = cx.update(|window, _| window.scale_factor());
    let heading = bounds(cx, "Heading-0");
    for scrolled in [0., 200.] {
        cx.simulate_event(ScrollEvent {
            position: heading.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-scrolled))),
            ..ScrollEvent::default()
        });
        assert_eq!(bounds(cx, "Heading-0").top(), heading.top() - px(scrolled));
        assert_eq!(corners(cx, px(2.)), [blue().into(); 4]);
        assert_eq!(corners(cx, px(10.)), [green().into(); 4]);
        assert_eq!(bordered(cx, red()), [bounds(cx, "panel").scale(scale)]);
    }
}

#[gpui::test]
fn a_modal_draws_no_box_around_a_form_of_the_app(cx: &mut TestAppContext) {
    let theme = Theme::default().style(Part::Backdrop, |style, _| style.bg(blue()));
    let mut options = options(theme);
    options.view = Some(CustomView::new(|_, _, _| div().size(px(200.))));
    let cx = modal(cx, options);
    assert_eq!(corners(cx, px(40.)), [blue().into(); 4]);
}

#[gpui::test]
fn a_part_can_be_hidden(cx: &mut TestAppContext) {
    let theme = Theme::default()
        .style(Part::Close, |style, _| style.hidden())
        .style(Part::Footer, |style, _| style.hidden());
    let cx = modal(cx, options(theme));
    assert!(cx.debug_bounds("Footer-0").is_none());
    assert!(cx.debug_bounds("close").is_none());
    // From the field to the terms and the button, and then round again.
    press(cx, "tab tab tab");
    cx.simulate_input("ann@shop.example");
    assert!(
        says(cx, "ann@shop.example"),
        "tab stopped at the hidden cross"
    );
}
