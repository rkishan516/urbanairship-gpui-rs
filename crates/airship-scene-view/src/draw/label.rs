use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use airship_layout::markdown::Run;
use airship_layout::model::{
    FloatingIcon, Label, LabelRole, NodeId, TextAlignment, TextAppearance, TextStyle, View,
    ViewKind,
};
use airship_layout::scene::{LabelContent, SceneEvent};
use airship_ui::{
    DrawnText, FocusRing, RichText, SpanStyle, TextSpan, font_features, text_baseline,
};
use gpui::{
    AnyElement, Context, Div, FontFeatures, FontWeight, Hsla, Pixels, Role, SharedString,
    StyleRefinement, Window, div, font, prelude::*, px, relative, rgb,
};

use super::placed::FirstRow;
use super::{Frame, Name, graphic, hugs, part_id};
use crate::fonts::{self, NamedFont, System};
use crate::scene_view::SceneView;
use crate::style::{self, Slot};

/// How high a row is in parts of the font size, unless the layout says it.
const LINE_HEIGHT: f64 = 1.2;

/// The runs of every label, read again only when its text changes.
#[derive(Default)]
pub(crate) struct LabelRuns(RefCell<HashMap<NodeId, LabelRun>>);

struct LabelRun {
    text: String,
    is_plain: bool,
    runs: Rc<[Run]>,
}

impl LabelRuns {
    fn read(&self, node: NodeId, content: &LabelContent<'_>, text: &str) -> Rc<[Run]> {
        let is_plain = content.markdown.disabled;
        let mut labels = self.0.borrow_mut();
        if let Some(known) = labels.get(&node)
            && known.text == text
            && known.is_plain == is_plain
        {
            return known.runs.clone();
        }
        let runs: Rc<[Run]> = content.runs(text).into();
        let label = LabelRun {
            text: text.to_owned(),
            is_plain,
            runs: runs.clone(),
        };
        labels.insert(node, label);
        runs
    }
}

/// What the words of a label are drawn for.
pub(super) enum WordsOf {
    /// A screen reader says `alert` when the text appears.
    Label {
        alert: Option<SharedString>,
        drawn: DrawnText,
    },
    Button,
}

impl SceneView {
    /// Where the words of a label or label button stand.
    pub(super) fn row_of_label(
        &self,
        node: NodeId,
        label: &Label,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> FirstRow {
        let appearance = self.state.label(node, label).appearance.clone();
        let style = self.text_style(&appearance, cx);
        let mut text = window.text_style();
        text.refine(&style.text);
        let size = style::points(self.font_size(&appearance));
        let row = style::points(self.row_height(&appearance));
        let base = text_baseline(&text.font(), size, row, window);
        FirstRow {
            height: None,
            base: (base - style::points(self.raised(&appearance))).into(),
        }
    }

    /// How far words are above the middle of their rows. What a layout adds to the height of a row
    /// goes below them.
    fn raised(&self, appearance: &TextAppearance) -> f64 {
        match appearance.line_height_multiplier {
            Some(_) => (line_height(appearance) - 1.).max(0.) / 2. * self.font_size(appearance),
            None => 0.,
        }
    }

    pub(super) fn draw_label(
        &mut self,
        view: &View,
        label: &Label,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = self.state.label(view.id, label);
        let text = self.words(&content.refs, content.text);
        let appearance = content.appearance.clone();
        let alert = label.is_accessibility_alert.then(|| {
            let described = self.description(view.id);
            described.unwrap_or_else(|| self.plain(view.id, &content, &text))
        });
        let is_alert = alert.is_some();
        let drawn = DrawnText::default();
        let words = WordsOf::Label {
            alert,
            drawn: drawn.clone(),
        };
        let children = self.draw_words(view.id, &content, &text, slot, words, cx);
        let mut frame = Frame::column(children);
        frame.layout = if hugs(slot.height) {
            let mut layout = self.text_style(&appearance, cx);
            layout.refine(&style::clip(StyleRefinement::default().flex().flex_col()));
            layout
        } else {
            self.words_layout(&appearance, slot, cx)
        };
        if self.takes_over_centring(view.id, &appearance) {
            frame.layout = frame.layout.text_center();
        }
        frame.words = Some(drawn);
        match label.accessibility_role {
            Some(LabelRole::Heading { level }) => {
                frame.role = Role::Heading;
                frame.level = Some(level.into());
                frame.name =
                    Name::Else(self.plain(view.id, &self.state.label(view.id, label), &text));
            }
            None => frame.role = Role::Label,
        }
        // The text has the name then. With a second one it would be read twice.
        if is_alert {
            frame.name = Name::Inside;
        }
        self.frame(view, slot, frame, cx)
    }

    /// Whether the rows of a label or label button are centred only because of what is around it.
    /// The words in a `<button>` are, and the Web SDK makes one of every layout to press.
    pub(super) fn takes_over_centring(&self, label: NodeId, appearance: &TextAppearance) -> bool {
        appearance.alignment.is_none() && self.state.is_in_pressable_layout(label)
    }

    /// The style of the frame of a label or button in `slot`. In one of free width the words are
    /// in a row in it, else it is that row.
    pub(super) fn words_layout(
        &self,
        appearance: &TextAppearance,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> StyleRefinement {
        let mut layout = self.text_style(appearance, cx);
        layout.refine(&if slot.fits_content() {
            style::one_cell()
        } else {
            self.words_row(appearance)
        });
        layout
    }

    /// The style of a row with words and icons in it. When the layout states no
    /// alignment, words that leave room beside them are in the middle, and the
    /// rows of a text that fills the width are at the start.
    fn words_row(&self, appearance: &TextAppearance) -> StyleRefinement {
        let layout = StyleRefinement::default().flex().items_center();
        let layout = match appearance.alignment {
            Some(TextAlignment::Center) | None => layout.justify_center(),
            // GPUI's start is the left side also in a reversed row.
            Some(side) => match (side == TextAlignment::End) != self.is_rtl() {
                true => layout.justify_end(),
                false => layout.justify_start(),
            },
        };
        if self.is_rtl() {
            layout.flex_row_reverse()
        } else {
            layout.flex_row()
        }
    }

    /// The text of a label between its icons, for a label or button in `slot`.
    pub(super) fn draw_words(
        &self,
        node: NodeId,
        content: &LabelContent<'_>,
        text: &str,
        slot: Slot,
        words_of: WordsOf,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let runs = self.label_runs.read(node, content, text);
        let mut spans = runs
            .iter()
            .map(|run| self.span(run, content))
            .collect::<Vec<_>>();
        if let Some(font) = installed(&content.appearance.font_families, cx) {
            for span in &mut spans {
                span.style.weight = span.style.weight.filter(|weight| font.follows(*weight));
            }
        }
        let has_link = spans.iter().any(|span| span.style.link.is_some());
        let mut words = RichText::new(part_id(node, "text"), spans)
            .min_w_0()
            .letter_spacing(self.letter_spacing(content.appearance))
            .right_to_left(self.is_rtl())
            .when(
                content.appearance.alignment.is_none(),
                RichText::in_the_middle,
            )
            .focus_ring(FocusRing::Auto)
            .cut_focus_ring();
        let mut aside = None;
        // Words that are higher than their label start at its top. Only in the cell of a grid do
        // margins put them in the middle of the rest of the room.
        let is_in_cell = matches!(words_of, WordsOf::Label { .. }) && hugs(slot.height);
        match words_of {
            WordsOf::Label { alert, drawn } => {
                let selection = self.add_words(node, self.plain(node, content, text), &drawn);
                words = words
                    .track_text(&drawn)
                    .selection(selection)
                    .when(self.has_text_cursor(), |words| words.cursor_text())
                    .when_some(alert, RichText::alert);
            }
            WordsOf::Button => aside = self.add_aside(node),
        }
        if has_link {
            self.draws_stop.set(true);
            if self.is_on_pages(node) {
                words = words.fixed_links();
            }
            words = words.links_in_control(self.is_in_control(node));
            words = words.on_link(cx.listener(move |this, link: &SharedString, window, cx| {
                // Enter on a link is a click to a browser, so it is lost there as well.
                if !this.is_on_turning_pages(node) {
                    this.apply(SceneEvent::LinkTapped(link.to_string()), window, cx);
                }
            }));
            let view = cx.weak_entity();
            words = words.on_link_key(move |key, window, cx| {
                let _ = view.update(cx, |this, cx| this.tap_by_key(node, key, window, cx));
            });
        }
        let raised = self.raised(content.appearance);
        if raised > 0. {
            words = words.raised(style::points(raised));
        }
        let is_alone = content.icon_start.is_none() && content.icon_end.is_none();
        // The box of the rows together cuts letters that are wider or higher than it.
        let is_low = line_height(content.appearance) < 1.;
        let clipped = |area: Div| {
            let mut area = area.min_w_0();
            area.style()
                .refine(&style::clip(StyleRefinement::default()));
            area
        };
        let words = match (hugs(slot.height), is_low) {
            (true, _) => clipped(div()).child(words).into_any_element(),
            (false, false) => clipped(div().h_full())
                // An ellipsis can stand beside a line that is not the last one, up to the end of
                // the room.
                .when(
                    text.contains('\n') && is_alone && !hugs(slot.width),
                    |area| area.w_full(),
                )
                .child(words.fill_height())
                .into_any_element(),
            (false, true) => {
                let rows = clipped(div().min_h_0()).child(words.fill_height());
                let area = div().min_w_0().h_full().flex().flex_col().justify_center();
                area.child(rows).into_any_element()
            }
        };
        let size = self.font_size(content.appearance);
        let icon = |part, icon: Option<&FloatingIcon>, is_first: bool| {
            let icon = icon?;
            let glyph = graphic::floating(&icon.icon, &self.state);
            let space = style::points(icon.space.max(0.));
            let area = div().flex_none().relative().size(style::points(size));
            let area = if is_first != self.is_rtl() {
                area.mr(space)
            } else {
                area.ml(space)
            };
            let glyph = graphic::stack(part_id(node, part), vec![glyph]);
            Some(area.child(glyph).into_any_element())
        };
        let start = icon("icon_start", content.icon_start, true);
        let end = icon("icon_end", content.icon_end, false);
        let words = start.into_iter().chain([words]).chain(end);
        if slot.fits_content() || is_in_cell {
            let row = div().children(words);
            let mut row = match is_in_cell {
                true => row.flex_none().my_auto(),
                false => row.min_w_0(),
            };
            row.style().refine(&self.words_row(content.appearance));
            return [row.into_any_element()].into_iter().chain(aside).collect();
        }
        words.chain(aside).collect()
    }

    /// Whether a button around `node` takes the clicks on its links, as in the Web SDK. One that is
    /// off leaves them alone.
    fn is_in_control(&self, node: NodeId) -> bool {
        let around = self.state.with_parents(node);
        let mut controls = around
            .filter(|view| matches!(view.kind, ViewKind::Button(_) | ViewKind::ToggleLayout(_)));
        controls.any(|view| self.state.is_enabled(view.id))
    }

    fn span(&self, run: &Run, content: &LabelContent<'_>) -> TextSpan {
        let markdown = &content.markdown.appearance;
        let mut span = SpanStyle {
            weight: run.style.bold.then(|| bolder(weight(content.appearance))),
            italic: run.style.italic,
            strikethrough: run.style.strikethrough,
            ..Default::default()
        };
        if run.style.highlight {
            let look = markdown.highlight.as_ref();
            let radius = look.and_then(|it| it.corner_radius).unwrap_or(0.);
            span.highlight_radius = style::points(radius.max(0.));
            let color = look.and_then(|it| it.color.as_ref());
            span.highlight = Some(match color {
                Some(color) => style::hsla(self.state.color(color)),
                None => HIGHLIGHT,
            });
        }
        if let Some(name) = &run.style.color {
            span.color = self.state.named_color(name).map(style::hsla);
        }
        if run.style.baseline_shift != 0. {
            let size = self.font_size(content.appearance);
            span.size = Some(style::points(size * run.style.size));
            span.raise = style::points(size * run.style.baseline_shift);
        }
        if let Some(link) = &run.style.link {
            span.link = Some(link.clone().into());
            let anchor = markdown.anchor.as_ref();
            let color = anchor.and_then(|it| it.color.as_ref());
            match color {
                Some(color) => span.color = Some(style::hsla(self.state.color(color))),
                None => {
                    span.color = Some(rgb(LINK).into());
                    span.pressed_color = Some(rgb(PRESSED_LINK).into());
                }
            }
            let has = |style| anchor.is_some_and(|it| it.styles.contains(&style));
            if has(TextStyle::Bold) {
                span.weight = Some(match run.style.is_bold_in_link {
                    true => bolder(FontWeight::BOLD),
                    false => FontWeight::BOLD,
                });
            }
            span.italic |= has(TextStyle::Italic);
            span.underline = has(TextStyle::Underlined);
        }
        TextSpan::new(run.text.clone(), span)
    }

    pub(super) fn font_size(&self, appearance: &TextAppearance) -> f64 {
        (appearance.size() * self.text_scale()).clamp(1., LARGEST_FONT)
    }

    pub(super) fn row_height(&self, appearance: &TextAppearance) -> f64 {
        self.font_size(appearance) * line_height(appearance)
    }

    pub(super) fn letter_spacing(&self, appearance: &TextAppearance) -> Pixels {
        let spacing = appearance.kerning.unwrap_or(0.) * self.text_scale();
        style::points(spacing.clamp(-LARGEST_FONT, LARGEST_FONT))
    }

    /// Font, colour and alignment of text.
    pub(super) fn text_style(
        &self,
        appearance: &TextAppearance,
        cx: &mut Context<Self>,
    ) -> StyleRefinement {
        let style = self
            .text_look(appearance)
            .text_size(style::points(self.font_size(appearance)))
            .line_height(relative(line_height(appearance) as f32));
        match installed(&appearance.font_families, cx) {
            Some(font) => font.on(style),
            None => style,
        }
    }

    /// The part of the text style that a field has in common with a label.
    pub(super) fn text_look(&self, appearance: &TextAppearance) -> StyleRefinement {
        let color = appearance.color.as_ref();
        let style = StyleRefinement::default()
            .text_color(color.map_or(gpui::black(), |it| style::hsla(self.state.color(it))))
            .font_weight(weight(appearance))
            .font_features(font_features(&FontFeatures::default(), px(0.)));
        let style = match (appearance.alignment, self.is_rtl()) {
            (Some(TextAlignment::Center), _) => style.text_center(),
            (Some(TextAlignment::End), false) | (Some(TextAlignment::Start) | None, true) => {
                style.text_right()
            }
            (Some(TextAlignment::End), true) | (Some(TextAlignment::Start) | None, false) => {
                style.text_left()
            }
        };
        let style = if appearance.has(TextStyle::Italic) {
            style.italic()
        } else {
            style
        };
        if appearance.has(TextStyle::Underlined) {
            style.underline()
        } else {
            style
        }
    }

    /// What assistive technology calls the whole scene: its first heading, or
    /// else its first text.
    pub(crate) fn title(&self) -> SharedString {
        let mut heading = None;
        let mut first = None;
        let mut on_buttons = HashSet::new();
        self.state.layout().view.walk(&mut |view: &View| {
            if matches!(view.kind, ViewKind::Button(_)) {
                view.walk(&mut |part: &View| {
                    on_buttons.insert(part.id);
                });
            }
            let ViewKind::Label(label) = &view.kind else {
                return;
            };
            let is_title = !on_buttons.contains(&view.id) && self.state.is_shown(view.id);
            if heading.is_some() || !is_title {
                return;
            }
            let content = self.state.label(view.id, label);
            let words = self.plain(view.id, &content, &self.words(&content.refs, content.text));
            if label.accessibility_role.is_some() {
                heading = Some(words);
            } else if first.is_none() {
                first = Some(words);
            }
        });
        let title = heading.or(first);
        title.unwrap_or_else(|| self.words(&["ua_message"], "Message"))
    }

    /// The text of a label without its markdown.
    pub(super) fn plain(
        &self,
        node: NodeId,
        content: &LabelContent<'_>,
        text: &str,
    ) -> SharedString {
        let runs = self.label_runs.read(node, content, text);
        let words: String = runs.iter().map(|run| run.text.as_str()).collect();
        words.into()
    }

    /// The words inside `view`, as one name for a control around them.
    pub(super) fn spoken(&self, view: &View) -> SharedString {
        let mut parts: Vec<String> = Vec::new();
        self.collect_spoken(view, &mut parts);
        parts.join(" ").into()
    }

    fn collect_spoken(&self, view: &View, parts: &mut Vec<String>) {
        if !self.state.is_visible(view.id) || view.common.accessibility_hidden {
            return;
        }
        if let Some(description) = self.description(view.id) {
            parts.push(description.to_string());
            return;
        }
        if let ViewKind::Label(label) = &view.kind {
            let content = self.state.label(view.id, label);
            let text = self.words(&content.refs, content.text);
            parts.push(self.plain(view.id, &content, &text).to_string());
        }
        for child in view.children() {
            self.collect_spoken(child, parts);
        }
    }
}

/// The system makes a picture of each letter. A layout may not ask for any size.
const LARGEST_FONT: f64 = 500.;

/// The colours that browsers give to a link that has none.
const LINK: u32 = 0x0000ee;
const PRESSED_LINK: u32 = 0xff0000;

/// What a highlight looks like when the layout gives no colour.
const HIGHLIGHT: Hsla = Hsla {
    h: 0.139,
    s: 1.,
    l: 0.52,
    a: 0.3,
};

/// The font for a list of families on this computer, or none to keep the font of the app.
fn installed(families: &[String], cx: &mut Context<SceneView>) -> Option<NamedFont> {
    let text_system = cx.text_system();
    let is_installed = |name: &str| {
        let wanted = font(SharedString::from(name.to_owned()));
        let found = text_system.get_font_for_id(text_system.resolve_font(&wanted));
        found.is_some_and(|found| found.family == wanted.family)
    };
    fonts::first_installed(families, System::HERE, is_installed)
}

/// How high a row is in parts of the font size.
fn line_height(appearance: &TextAppearance) -> f64 {
    let multiplier = appearance.line_height_multiplier;
    multiplier.map_or(LINE_HEIGHT, |it| it.clamp(0.1, 10.))
}

/// A weight of 0 is none, as in the Android SDK.
fn weight(appearance: &TextAppearance) -> FontWeight {
    match appearance.font_weight.filter(|weight| *weight != 0.) {
        Some(weight) => FontWeight(weight.clamp(100., 900.) as f32),
        None if appearance.has(TextStyle::Bold) => FontWeight::BOLD,
        None => FontWeight::NORMAL,
    }
}

/// The weight of bold words in text of `weight`, as `bolder` in CSS.
fn bolder(weight: FontWeight) -> FontWeight {
    match weight.0 {
        ..350. => FontWeight::NORMAL,
        350. ..550. => FontWeight::BOLD,
        _ => FontWeight::BLACK,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn weight_of(appearance: Value) -> FontWeight {
        let appearance: TextAppearance = serde_json::from_value(appearance).expect("a look");
        weight(&appearance)
    }

    #[test]
    fn a_font_weight_of_zero_says_nothing() {
        assert_eq!(weight_of(json!({ "font_weight": 0 })), FontWeight::NORMAL);
        let bold = json!({ "font_weight": 0, "styles": ["bold"] });
        assert_eq!(weight_of(bold), FontWeight::BOLD);
    }

    #[test]
    fn a_font_weight_wins_over_bold() {
        let light = json!({ "font_weight": 300, "styles": ["bold"] });
        assert_eq!(weight_of(light), FontWeight(300.));
        assert_eq!(weight_of(json!({ "font_weight": 2000 })), FontWeight(900.));
        assert_eq!(weight_of(json!({ "styles": ["bold"] })), FontWeight::BOLD);
        assert_eq!(weight_of(json!({})), FontWeight::NORMAL);
    }

    #[test]
    fn bold_words_are_bolder_than_the_text_around_them() {
        for (around, bold) in [
            (100., 400.),
            (349., 400.),
            (350., 700.),
            (400., 700.),
            (549., 700.),
            (550., 900.),
            (700., 900.),
            (900., 900.),
        ] {
            assert_eq!(bolder(FontWeight(around)), FontWeight(bold), "{around}");
        }
    }

    fn label(markdown: Value) -> Label {
        let label = json!({ "text": "", "text_appearance": {}, "markdown": markdown });
        serde_json::from_value(label).expect("a label")
    }

    fn content(label: &Label) -> LabelContent<'_> {
        LabelContent {
            text: &label.text,
            refs: Vec::new(),
            appearance: &label.text_appearance,
            icon_start: None,
            icon_end: None,
            markdown: &label.markdown,
        }
    }

    #[test]
    fn a_label_is_read_once_per_text() {
        let (styled, literal) = (label(json!({})), label(json!({ "disabled": true })));
        let view: View = serde_json::from_value(json!({ "type": "empty_view" })).expect("a view");
        let labels = LabelRuns::default();
        let read = |label, text| labels.read(view.id, &content(label), text);

        let first = read(&styled, "*a*");
        assert_eq!(first[0].text, "a");
        assert!(Rc::ptr_eq(&first, &read(&styled, "*a*")));
        assert_eq!(read(&literal, "*a*")[0].text, "*a*");
        assert_eq!(read(&styled, "*b*")[0].text, "b");
    }
}
