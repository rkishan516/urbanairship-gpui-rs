mod bidi;
mod element;
mod joined;
mod layout;
mod line_break;
mod placement;

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyboardButton, MouseButton, ParentElement, Pixels, Point, RenderOnce, Role,
    SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window,
    accesskit::{Live, Rect},
    div, hsla,
    prelude::FluentBuilder,
    px,
};

use crate::focus::{Repeats, clickable, control_focus, shows_focus_ring};
use crate::focus_ring::FocusRing;
use crate::layers::{is_covered, keep_clicks_from_all};
use crate::scroll_area::IDLE;
pub(crate) use element::Anchor;
pub use element::{DrawnText, TextSelection};
use element::{LastLayout, RichTextElement};
pub(crate) use joined::{is_in, joined};
pub(crate) use layout::spaced;
pub use layout::{TextPlace, text_baseline};
pub(crate) use line_break::{break_points, without_hanging_blanks};

/// How a [`TextSpan`] differs from the text style around the element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpanStyle {
    pub weight: Option<FontWeight>,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub color: Option<Hsla>,
    /// The colour of a link while the mouse button is down on it.
    pub pressed_color: Option<Hsla>,
    /// The colour behind the text.
    pub highlight: Option<Hsla>,
    /// The radius of the corners at both ends of a highlight.
    pub highlight_radius: Pixels,
    pub size: Option<Pixels>,
    /// How far the text is above the baseline, or below it if negative. The height
    /// of the row does not follow raised or lowered text.
    pub raise: Pixels,
    pub font_family: Option<SharedString>,
    /// Passed to [`RichText::on_link`]. A link looks like any other text unless styled.
    pub link: Option<SharedString>,
}

/// Text in one style. It may contain line breaks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextSpan {
    pub text: SharedString,
    pub style: SpanStyle,
}

impl TextSpan {
    pub fn new(text: impl Into<SharedString>, style: SpanStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

type LinkHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type LinkKeyHandler = Rc<dyn Fn(KeyboardButton, &mut Window, &mut App)>;

/// A paragraph of styled spans with clickable links.
///
/// The [`Styled`] methods set the box and the base text style: font, size, line
/// height, colour and alignment. Rows wrap to the width of the element. Links are
/// tab stops, and enter opens the focused one.
#[derive(IntoElement)]
pub struct RichText {
    id: ElementId,
    base: Stateful<Div>,
    spans: Vec<TextSpan>,
    max_lines: Option<usize>,
    fills_height: bool,
    letter_spacing: Pixels,
    raised: Pixels,
    is_rtl: bool,
    is_in_middle: bool,
    focus_ring: FocusRing,
    cuts_ring: bool,
    on_link: Option<LinkHandler>,
    on_link_key: Option<LinkKeyHandler>,
    has_fixed_links: bool,
    has_links_in_control: bool,
    alert: Option<SharedString>,
    drawn: DrawnText,
    selection: Option<TextSelection>,
}

impl RichText {
    pub fn new(id: impl Into<ElementId>, spans: impl IntoIterator<Item = TextSpan>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()).relative(),
            id,
            spans: spans.into_iter().collect(),
            max_lines: None,
            fills_height: false,
            letter_spacing: px(0.),
            raised: px(0.),
            is_rtl: false,
            is_in_middle: false,
            focus_ring: hsla(0.6, 0.9, 0.55, 1.0).into(),
            cuts_ring: false,
            on_link: None,
            on_link_key: None,
            has_fixed_links: false,
            has_links_in_control: false,
            alert: None,
            drawn: DrawnText::default(),
            selection: None,
        }
    }

    /// Cuts the text with an ellipsis after this many rows.
    pub fn max_lines(mut self, lines: usize) -> Self {
        self.max_lines = Some(lines.max(1));
        self
    }

    /// Makes the element as high as the box around it. The rows that fit are in the
    /// middle of it, and the text ends in an ellipsis if there are more. One row
    /// shows in any case.
    pub fn fill_height(mut self) -> Self {
        self.base = self.base.h_full();
        self.fills_height = true;
        self
    }

    /// Moves the text up without a change to the layout around it, also by a part of a device
    /// pixel. It takes the place of [`Styled::top`].
    pub fn raised(mut self, by: Pixels) -> Self {
        self.raised = by;
        self
    }

    /// Whether the paragraph runs from right to left, as `dir` of a browser says. The first word
    /// of a row is at the right then, and so is the start of a text of both directions. The
    /// alignment stays what [`Styled`] says.
    pub fn right_to_left(mut self, is_rtl: bool) -> Self {
        self.is_rtl = is_rtl;
        self
    }

    /// Tells that the element is in the middle of the room around it, however its rows are aligned.
    /// The words are then at the exact part of a pixel.
    pub fn in_the_middle(mut self) -> Self {
        self.is_in_middle = true;
        self
    }

    /// Adds this much room after every character, or takes it away if negative.
    pub fn letter_spacing(mut self, spacing: Pixels) -> Self {
        self.letter_spacing = spacing;
        self
    }

    /// What shows that a link has the keyboard focus. It follows the letters over all rows of the
    /// link. A colour stands for a line of two pixels.
    pub fn focus_ring(mut self, ring: impl Into<FocusRing>) -> Self {
        self.focus_ring = ring.into();
        self
    }

    /// The rows of the text cut the ring of a link, so that only what is beside its letters shows.
    #[doc(hidden)]
    pub fn cut_focus_ring(mut self) -> Self {
        self.cuts_ring = true;
        self
    }

    /// Makes the text an alert. A screen reader says `name` at once when the
    /// text appears, and again when `name` changes.
    pub fn alert(mut self, name: impl Into<SharedString>) -> Self {
        self.alert = Some(name.into());
        self
    }

    /// Tells `drawn` where the words are, for an app that selects text in them.
    pub fn track_text(mut self, drawn: &DrawnText) -> Self {
        self.drawn = drawn.clone();
        self
    }

    /// Shows a part of the text as selected.
    pub fn selection(mut self, selection: impl Into<Option<TextSelection>>) -> Self {
        self.selection = selection.into();
        self
    }

    /// Lets a press open a link however far it went, if it ends on the link. Otherwise a link
    /// that is dragged does not open.
    pub fn fixed_links(mut self) -> Self {
        self.has_fixed_links = true;
        self
    }

    /// Leaves a click on a link to the control around the text, and its keys to the handler of
    /// [`on_link_key`](Self::on_link_key).
    #[doc(hidden)]
    pub fn links_in_control(mut self, is_in_control: bool) -> Self {
        self.has_links_in_control = is_in_control;
        self
    }

    /// Hears of enter and space on a link, also where nothing comes of them, before the link opens.
    #[doc(hidden)]
    pub fn on_link_key(
        mut self,
        handler: impl Fn(KeyboardButton, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link_key = Some(Rc::new(handler));
        self
    }

    /// Makes links interactive. The handler gets the `link` of the span.
    pub fn on_link(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link = Some(Rc::new(handler));
        self
    }
}

/// Text in the style around it, without a node for assistive technology. It has a row even
/// without words, as the controls of a browser do.
pub(crate) fn plain_text(
    text: SharedString,
    letter_spacing: Pixels,
    max_lines: Option<usize>,
) -> impl IntoElement {
    let text = if text.is_empty() { " ".into() } else { text };
    RichTextElement {
        drawn: DrawnText::default(),
        text: text.clone(),
        spans: vec![(TextSpan::new(text, SpanStyle::default()), None)],
        max_lines,
        fills_height: false,
        letter_spacing,
        is_rtl: false,
        is_in_middle: false,
        raised: px(0.),
        link_press: None,
        selection: None,
        focused_link: None,
        cuts_ring: false,
        last_layout: LastLayout::default(),
    }
}

impl Styled for RichText {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

/// Neighbouring spans with the same target, which act as one link.
struct Link {
    target: SharedString,
    text: String,
}

/// How far a link follows the pointer before it counts as dragged. Browsers on Windows still
/// open it after 3 px.
const DRAG_DISTANCE: Pixels = px(4.);

/// The mouse button is down on a link.
struct LinkPress {
    link: usize,
    start: Point<Pixels>,
    is_dragged: bool,
}

impl LinkPress {
    fn follow(&mut self, position: Point<Pixels>) {
        let moved = position - self.start;
        self.is_dragged |= moved.x.abs().max(moved.y.abs()) >= DRAG_DISTANCE;
    }
}

impl RenderOnce for RichText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (links, mut spans) = join_links(self.spans);
        let pressed = window.use_keyed_state((self.id.clone(), "pressed"), cx, |_, _| None);
        let press: &Option<LinkPress> = pressed.read(cx);
        let pressed_link = press.as_ref().map(|press| press.link);
        for (span, link) in &mut spans {
            if link.is_some() && *link == pressed_link {
                span.style.color = span.style.pressed_color.or(span.style.color);
            }
        }
        let text: SharedString = spans
            .iter()
            .map(|(span, _)| span.text.as_ref())
            .collect::<String>()
            .into();

        let last_layout = window.use_keyed_state((self.id.clone(), "layout"), cx, |_, _| {
            LastLayout::default()
        });
        let last_layout = last_layout.read(cx).clone();
        let drawn = self.drawn;
        let mut stops = Vec::new();
        let mut focused_link = None;
        if let Some(on_link) = &self.on_link {
            for (ix, link) in links.iter().enumerate() {
                let id = ElementId::from((self.id.clone(), format!("link-{ix}")));
                let focus = control_focus(&id, None, false, window, cx);
                if shows_focus_ring(&id, &focus, window, cx) {
                    focused_link = Some((ix, self.focus_ring));
                }
                let on_link = on_link.clone();
                let on_key = self.on_link_key.clone();
                let is_in_control = self.has_links_in_control;
                let target = link.target.clone();
                let words = drawn.clone();
                let scale = window.scale_factor();
                let stop = div()
                    .id(id)
                    .absolute()
                    .size(px(0.))
                    .role(Role::Link)
                    .aria_label(link.text.clone())
                    .key_context(IDLE)
                    .track_focus(&focus)
                    .a11y_synthetic_children(move |it| {
                        // The words are placed by now: the text comes before its stops.
                        if let Some(bounds) = words.link_bounds(ix) {
                            let bounds = bounds.scale(scale);
                            let end = bounds.bottom_right();
                            it.parent_node().set_bounds(Rect {
                                x0: bounds.origin.x.as_f32().into(),
                                y0: bounds.origin.y.as_f32().into(),
                                x1: end.x.as_f32().into(),
                                y1: end.y.as_f32().into(),
                            });
                        }
                    });
                let click = move |click: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let ClickEvent::Keyboard(click) = click else {
                        return;
                    };
                    if let Some(on_key) = &on_key {
                        on_key(click.button, window, cx);
                    }
                    // Space scrolls, as in a browser.
                    if click.button == KeyboardButton::Enter && !is_in_control {
                        on_link(&target, window, cx)
                    }
                };
                stops.push(clickable(stop, Some(focus), Repeats::Nothing, click));
            }
        }

        // GPUI moves a box by whole device pixels only. The words move by the rest.
        let scale = window.scale_factor();
        let whole = px((self.raised.as_f32() * scale).round() / scale);
        let element = RichTextElement {
            drawn: drawn.clone(),
            text: text.clone(),
            spans,
            max_lines: self.max_lines,
            fills_height: self.fills_height,
            letter_spacing: self.letter_spacing,
            is_rtl: self.is_rtl,
            is_in_middle: self.is_in_middle,
            raised: self.raised - whole,
            link_press: self.on_link.is_some().then(|| pressed.clone()),
            selection: self.selection,
            focused_link,
            cuts_ring: self.cuts_ring,
            last_layout,
        };
        self.base
            .when(self.raised != px(0.), |base| base.top(-whole))
            .map(|base| match self.alert {
                Some(name) => base
                    .role(Role::Alert)
                    .aria_label(name)
                    .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive)),
                None => base.role(Role::Label).aria_value(text),
            })
            .when_some(self.on_link, |base, on_link| {
                // `on_click` would tell assistive technology that the whole text can be
                // clicked. The links in it can.
                let down = pressed.clone();
                let away = pressed.clone();
                let end = pressed.clone();
                let under = drawn.clone();
                let has_fixed_links = self.has_fixed_links;
                let has_links_in_control = self.has_links_in_control;
                base.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if is_covered(window) {
                        return;
                    }
                    let press = under.link_at(event.position).map(|link| LinkPress {
                        link,
                        start: event.position,
                        is_dragged: false,
                    });
                    down.update(cx, |pressed, cx| set_pressed(pressed, press, cx));
                })
                // What is around the text can keep the release, as at the end of a drag.
                .capture_any_mouse_up(move |event, window, cx| {
                    if event.button == MouseButton::Left {
                        if !has_fixed_links {
                            keep_click_of_drag(&end, event.position, window, cx);
                        }
                        let end = end.clone();
                        window.defer(cx, move |_, cx| {
                            end.update(cx, |pressed, cx| set_pressed(pressed, None, cx));
                        });
                    } else {
                        // It ends the press of the left button, as in a browser.
                        end.update(cx, |pressed, cx| set_pressed(pressed, None, cx));
                    }
                })
                .on_mouse_up_out(MouseButton::Left, move |event, window, cx| {
                    if !has_fixed_links {
                        keep_click_of_drag(&away, event.position, window, cx);
                    }
                    away.update(cx, |pressed, cx| set_pressed(pressed, None, cx));
                })
                .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                    let pressed = pressed.update(cx, |pressed, cx| set_pressed(pressed, None, cx));
                    if let Some(mut press) = pressed
                        && drawn.link_at(event.position) == Some(press.link)
                    {
                        press.follow(event.position);
                        if has_links_in_control || press.is_dragged && !has_fixed_links {
                            return;
                        }
                        cx.stop_propagation();
                        on_link(&links[press.link].target, window, cx);
                    }
                })
            })
            .child(element)
            .children(stops)
    }
}

/// At the end of a drag that began on a link nothing is clicked, not even the control around the
/// text.
fn keep_click_of_drag(
    pressed: &Entity<Option<LinkPress>>,
    end: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let is_dragged = pressed.update(cx, |pressed, _| {
        pressed.as_mut().is_some_and(|press| {
            press.follow(end);
            press.is_dragged
        })
    });
    if is_dragged {
        let drag = keep_clicks_from_all(window);
        window.defer(cx, move |_, _| drop(drag));
    }
}

/// Returns the press before this one.
fn set_pressed(
    pressed: &mut Option<LinkPress>,
    press: Option<LinkPress>,
    cx: &mut Context<Option<LinkPress>>,
) -> Option<LinkPress> {
    let link = |it: &Option<LinkPress>| it.as_ref().map(|it| it.link);
    if link(pressed) != link(&press) {
        cx.notify();
    }
    std::mem::replace(pressed, press)
}

/// The links in `spans`, and each span with the index of the link it is part of.
fn join_links(spans: Vec<TextSpan>) -> (Vec<Link>, Vec<(TextSpan, Option<usize>)>) {
    let mut links: Vec<Link> = Vec::new();
    let mut continues = false;
    let spans = spans
        .into_iter()
        .map(|span| {
            let Some(target) = span.style.link.clone() else {
                continues = false;
                return (span, None);
            };
            match links
                .last_mut()
                .filter(|link| continues && link.target == target)
            {
                Some(link) => link.text.push_str(&span.text),
                None => links.push(Link {
                    target,
                    text: span.text.to_string(),
                }),
            }
            continues = true;
            (span, Some(links.len() - 1))
        })
        .collect();
    (links, spans)
}
