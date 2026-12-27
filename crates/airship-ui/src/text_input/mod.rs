//! A text field with IME, clipboard and undo.
//!
//! Started from GPUI's `examples/input.rs` (Apache-2.0).

mod actions;
mod buffer;
mod cells;
mod element;
mod ime;
mod layout;
mod runs;
mod words;

use std::{ops::Range, rc::Rc, time::Duration};

use gpui::{
    AccessibleAction, App, Bounds, Context, EventEmitter, FocusHandle, Focusable, Hsla,
    IntoElement, KeyContext, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render,
    Role, SharedString, StyleRefinement, Subscription, Task, Window, accesskit::ActionData, canvas,
    div, hsla, point, prelude::*, px,
};

use crate::focus::{came_by_tab, disable, forget_tab, shown_on_focus};
use crate::layers::is_covered;
use crate::scroll_area::{BarHandler, BarPress, FieldBar, ScrollState};
use crate::scroll_style::{ScrollbarColors, ScrollbarWidth};
pub(crate) use actions::{CONTEXT, bind_keys};
use buffer::{Buffer, Edit};
use element::{TextElement, to_text};
use layout::{Layouts, Place, TextLayout};

const BLINK_INTERVAL: Duration = Duration::from_millis(500);

/// The colours that the ambient text style does not cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputColors {
    pub placeholder: Hsla,
    pub selection: Hsla,
    /// Defaults to the text colour.
    pub caret: Option<Hsla>,
}

impl Default for InputColors {
    fn default() -> Self {
        Self {
            placeholder: hsla(0.0, 0.0, 0.5, 1.0),
            selection: hsla(0.6, 0.9, 0.6, 0.35),
            caret: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputEvent {
    /// The user changed the text. [`TextInput::set_text`] does not emit this.
    Changed,
    /// Enter in a single-line input, ctrl-enter or cmd-enter in a multi-line one.
    Submitted,
}

/// What a double or triple click selects, and a drag then extends by.
#[derive(Clone, Copy, PartialEq)]
enum Granularity {
    Grapheme,
    Word,
    Line,
}

/// Where the row of the caret goes.
#[derive(Clone, Copy)]
enum Reveal {
    /// No further than it takes to see it in the field.
    InField,
    /// Also in the scroll areas around the field.
    Nearest,
    /// To the top of the field and of the areas around it.
    AtTop,
}

struct Selecting {
    by: Granularity,
    /// The unit that the button went down on.
    from: Range<usize>,
}

/// An editable text field.
///
/// Font, size and text colour come from the surrounding element or from
/// [`set_style`](Self::set_style), which also sets the box: padding, border,
/// background and size. A multi-line input grows with its text up to any
/// height or maximum height that the style sets, and then scrolls.
pub struct TextInput {
    focus: FocusHandle,
    buffer: Buffer,
    placeholder: SharedString,
    label: Option<SharedString>,
    disabled: bool,
    required: bool,
    colors: InputColors,
    selected_text: Option<Hsla>,
    letter_spacing: Pixels,
    style: StyleRefinement,
    focused_style: StyleRefinement,
    layout: Option<Rc<TextLayout>>,
    layouts: Layouts,
    text_bounds: Bounds<Pixels>,
    /// Inside the border.
    frame: Bounds<Pixels>,
    /// How far the text of a single line is scrolled. Without focus it shows its start.
    scroll_x: Pixels,
    /// Where the text of many lines is.
    rows: ScrollState,
    bar: FieldBar,
    on_bar: Option<BarHandler>,
    /// Scrolls to the caret when the text is drawn next.
    reveal: Option<Reveal>,
    /// The caret stands at the end of a row that wraps, not at the start of the next one.
    at_row_end: bool,
    /// The column that moving up and down keeps to.
    goal_x: Option<Pixels>,
    selecting: Option<Selecting>,
    caret_visible: bool,
    blink: Option<Task<()>>,
    _focus_changes: [Subscription; 2],
}

impl EventEmitter<TextInputEvent> for TextInput {}

impl TextInput {
    pub fn single_line(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(false, window, cx)
    }

    pub fn multi_line(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new(true, window, cx)
    }

    fn new(multi_line: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let focus_changes = [
            cx.on_focus(&focus, window, Self::focused),
            cx.on_blur(&focus, window, Self::blurred),
        ];
        Self {
            rows: ScrollState::of_field(focus.clone()),
            focus,
            buffer: Buffer::new(multi_line),
            placeholder: SharedString::default(),
            label: None,
            disabled: false,
            required: false,
            colors: InputColors::default(),
            selected_text: None,
            letter_spacing: px(0.),
            style: StyleRefinement::default(),
            focused_style: StyleRefinement::default(),
            layout: None,
            layouts: Layouts::default(),
            text_bounds: Bounds::default(),
            frame: Bounds::default(),
            scroll_x: px(0.),
            bar: FieldBar::default(),
            on_bar: None,
            reveal: None,
            at_row_end: false,
            goal_x: None,
            selecting: None,
            caret_visible: true,
            blink: None,
            _focus_changes: focus_changes,
        }
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    /// Replaces the text and forgets the undo history. Emits no event.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer.reset(text);
        self.drag_on_from_caret();
        self.at_row_end = false;
        self.goal_x = None;
        // In a change handler the caret of what was typed is still to be shown.
        self.reveal.get_or_insert(Reveal::InField);
        cx.notify();
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = text.into();
        cx.notify();
    }

    /// The name that assistive technology reads for the field.
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.label = Some(label.into());
        cx.notify();
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        self.selecting = None;
        cx.notify();
    }

    /// Tells assistive technology that the user has to fill in the field.
    pub fn set_required(&mut self, required: bool, cx: &mut Context<Self>) {
        self.required = required;
        cx.notify();
    }

    /// Limits later edits to this many Unicode scalar values.
    pub fn set_max_length(&mut self, max: Option<usize>, cx: &mut Context<Self>) {
        self.buffer.max_length = max;
        cx.notify();
    }

    pub fn set_colors(&mut self, colors: InputColors, cx: &mut Context<Self>) {
        self.colors = colors;
        cx.notify();
    }

    /// The colour of the text that is selected. Without one it keeps its own.
    pub fn set_selected_text(&mut self, color: Option<Hsla>, cx: &mut Context<Self>) {
        self.selected_text = color;
        cx.notify();
    }

    /// Adds this much room after every character, or takes it away if negative.
    pub fn set_letter_spacing(&mut self, spacing: Pixels, cx: &mut Context<Self>) {
        self.letter_spacing = spacing;
        cx.notify();
    }

    /// Replaces the style of the box and its text.
    pub fn set_style(
        &mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement,
        cx: &mut Context<Self>,
    ) {
        self.style = style(StyleRefinement::default());
        cx.notify();
    }

    /// Replaces the style that applies on top while the field has focus.
    pub fn set_focused_style(
        &mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement,
        cx: &mut Context<Self>,
    ) {
        self.focused_style = style(StyleRefinement::default());
        cx.notify();
    }

    /// How the scroll bar of a multi-line input looks. `None` for the greys of a browser.
    pub fn set_scroll_bar(
        &mut self,
        width: ScrollbarWidth,
        colors: Option<ScrollbarColors>,
        cx: &mut Context<Self>,
    ) {
        self.bar.width = width;
        self.bar.colors = colors;
        cx.notify();
    }

    /// Hears the presses on the scroll bar of a multi-line input, which keeps them from what is
    /// around the input.
    pub fn on_bar(&mut self, handler: impl Fn(&BarPress, &mut Window, &mut App) + 'static) {
        self.on_bar = Some(Rc::new(handler));
    }

    /// Whether text runs from right to left. That puts the scroll bar on the left, and the arrow
    /// keys go the other way through the text.
    pub fn set_rtl(&mut self, is_rtl: bool, cx: &mut Context<Self>) {
        self.bar.is_rtl = is_rtl;
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.buffer.select(0, self.text().len());
        cx.notify();
    }

    pub fn selected_text(&self) -> &str {
        self.buffer.selected_text()
    }

    fn focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_caret(true, cx);
        if self.buffer.is_multi_line() {
            return;
        }
        if came_by_tab(&self.focus, cx) {
            self.buffer.select(0, self.text().len());
            window.notify_text_selection_changed(&self.focus);
        } else {
            self.reveal = Some(Reveal::InField);
        }
    }

    fn blurred(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.commit() {
            cx.emit(TextInputEvent::Changed);
        }
        self.selecting = None;
        self.blink = None;
        cx.notify();
    }

    /// Shows the caret now and, while `blinking`, toggles it from then on.
    fn show_caret(&mut self, blinking: bool, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink = (blinking && !cx.reduce_motion()).then(|| {
            cx.spawn(async move |input, cx| {
                loop {
                    cx.background_executor().timer(BLINK_INTERVAL).await;
                    let toggled = input.update(cx, |input, cx| {
                        input.caret_visible = !input.caret_visible;
                        cx.notify();
                    });
                    if toggled.is_err() {
                        return;
                    }
                }
            })
        });
        cx.notify();
    }

    fn caret(&self) -> Place {
        Place {
            offset: self.buffer.cursor(),
            at_row_end: self.at_row_end,
        }
    }

    /// Keeps the caret on the row of `place`, if that is where it went.
    fn stay_on_row(&mut self, place: Place) {
        self.at_row_end = place.at_row_end && place.offset == self.buffer.cursor();
    }

    fn selection_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.at_row_end = false;
        self.reveal = Some(Reveal::InField);
        self.show_caret(self.focus.is_focused(window), cx);
        window.notify_text_selection_changed(&self.focus);
    }

    /// Starts a drag that is under way anew, because what it started on is a place in the text
    /// before the change.
    fn drag_on_from_caret(&mut self) {
        if let Some(selecting) = &mut self.selecting {
            let caret = self.buffer.cursor();
            *selecting = Selecting {
                by: Granularity::Grapheme,
                from: caret..caret,
            };
        }
    }

    /// Runs an edit and reports it if the text changed.
    fn edit(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Buffer) -> bool,
    ) {
        if self.disabled {
            return;
        }
        let changed = edit(&mut self.buffer);
        self.goal_x = None;
        self.selection_changed(window, cx);
        if changed {
            self.drag_on_from_caret();
            window.notify_text_input_changed(&self.focus);
            cx.emit(TextInputEvent::Changed);
        }
    }

    /// Runs an edit at the caret, which then shows, also if the text stays the same.
    fn edit_in_view(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Buffer) -> bool,
    ) {
        self.edit(window, cx, edit);
        self.reveal = Some(Reveal::Nearest);
    }

    fn insert(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        self.edit_in_view(window, cx, |buffer| {
            buffer.replace(buffer.selection(), text, Edit::Whole)
        });
    }

    /// Replaces the text as if the user had, for assistive technology.
    fn fill_in(&mut self, data: Option<&ActionData>, window: &Window, cx: &mut Context<Self>) {
        if let Some(ActionData::Value(text)) = data {
            self.edit(window, cx, |buffer| {
                buffer.replace(0..buffer.text().len(), text, Edit::Whole)
            });
        }
    }

    fn scroll(&self) -> Point<Pixels> {
        point(self.scroll_x, self.rows.gone())
    }

    /// The layout, unless the text has changed since it was drawn.
    fn current_layout(&self) -> Option<&TextLayout> {
        self.layout
            .as_deref()
            .filter(|layout| layout.text.as_ref() == self.buffer.text())
    }

    /// The place in the text at a point of the window, as it was last drawn.
    /// Another event of the same frame can have changed the text since.
    fn place_under(&self, position: Point<Pixels>) -> Option<Place> {
        let drawn = self.layout.as_ref()?.place_at(to_text(position, self));
        if self.current_layout().is_some() {
            return Some(drawn);
        }
        Some(self.buffer.nearest(drawn.offset).into())
    }

    fn unit_at(&self, offset: usize, by: Granularity) -> Range<usize> {
        match by {
            Granularity::Grapheme => offset..offset,
            Granularity::Word => self.buffer.word_at(offset),
            Granularity::Line => {
                let text = self.buffer.text();
                let is_empty_end = offset == text.len() && text.ends_with('\n');
                let line = self.buffer.line_at(offset - usize::from(is_empty_end));
                line.start..(line.end + 1).min(text.len())
            }
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if is_covered(window) {
            window.prevent_default();
            return;
        }
        forget_tab(cx);
        if self.buffer.commit() {
            cx.emit(TextInputEvent::Changed);
        }
        let Some(place) = self.place_under(event.position) else {
            return;
        };
        let offset = place.offset;
        self.goal_x = None;
        let by = match event.click_count {
            0 | 1 => Granularity::Grapheme,
            2 => Granularity::Word,
            _ => Granularity::Line,
        };
        let from = if event.modifiers.shift && by == Granularity::Grapheme {
            self.buffer.select_to(offset);
            let selection = self.buffer.selection();
            if self.buffer.is_reversed() {
                selection.end..selection.end
            } else {
                selection.start..selection.start
            }
        } else {
            let unit = self.unit_at(offset, by);
            let end = if by == Granularity::Word && cfg!(windows) {
                self.buffer.blanks_after(&unit)
            } else {
                unit.end
            };
            self.buffer.select(unit.start, end);
            unit
        };
        self.selecting = Some(Selecting { by, from });
        window.focus(&self.focus, cx);
        window.request_virtual_keyboard();
        self.selection_changed(window, cx);
        self.stay_on_row(place);
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.selecting = None;
            return;
        }
        let Some(selecting) = &self.selecting else {
            return;
        };
        let Some(place) = self.place_under(event.position) else {
            return;
        };
        let offset = place.offset;
        let unit = self.unit_at(offset, selecting.by);
        let from = selecting.from.clone();
        if selecting.by == Granularity::Grapheme {
            let layout = self.current_layout();
            let (from, to) =
                layout.map_or((from.start, offset), |it| it.dragged(from.start, place));
            self.buffer.select(from, to);
        } else if unit.start < from.start {
            self.buffer.select(from.end, unit.start);
        } else {
            self.buffer.select(from.start, unit.end.max(from.end));
        }
        self.selection_changed(window, cx);
        self.stay_on_row(place);
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let multi_line = self.buffer.is_multi_line();
        self.rows.advance(window, cx);
        let input = cx.entity();
        // Before the text, which needs to know the frame.
        let frame = canvas(
            move |bounds, _, cx| input.update(cx, |input, _| input.frame = bounds),
            |_, _, _, _| {},
        );
        let mut root = div()
            .id("input")
            .role(if multi_line {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            })
            .aria_value(self.buffer.text().to_owned())
            .aria_placeholder(self.placeholder.clone())
            .when_some(self.label.clone(), |root, label| root.aria_label(label))
            .flex()
            .flex_col()
            .when(!multi_line, |root| root.justify_center())
            .child(frame.absolute().inset_0());
        root.style().refine(&self.style);
        if self.disabled {
            let focus = self.focus.clone().tab_stop(false);
            return disable(root, &focus, window).child(TextElement(cx.entity()));
        }
        if self.focus.is_focused(window) {
            root.style().refine(&self.focused_style);
        }
        let mut context = KeyContext::default();
        context.add(actions::CONTEXT);
        if multi_line {
            context.set("mode", actions::MULTI_LINE);
        }
        let input = cx.entity();
        self.on_actions(root, cx)
            .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                input.update(cx, |input, cx| input.fill_in(data, window, cx))
            })
            .when(self.required, |root| {
                root.a11y_synthetic_children(|it| it.parent_node().set_required())
            })
            .key_context(context)
            .track_focus(&self.focus)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .child(TextElement(cx.entity()))
            .children(shown_on_focus(&self.focus, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{TestAppContext, VisualTestContext};

    use super::*;

    /// Tests outside the crate cannot send accessibility requests.
    #[gpui::test]
    fn assistive_technology_fills_in_a_field(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(TextInput::single_line);
        let changes = Rc::new(Cell::new(0));
        let seen = changes.clone();
        let _changes = cx.update(|_, cx| {
            cx.subscribe(&input, move |_, event, _| {
                assert_eq!(*event, TextInputEvent::Changed);
                seen.set(seen.get() + 1);
            })
        });
        let fill_in = |text: &str, cx: &mut VisualTestContext| {
            input.update_in(cx, |input, window, cx| {
                input.fill_in(Some(&ActionData::Value(text.into())), window, cx);
                input.text().to_owned()
            })
        };
        assert_eq!(fill_in("a@example.com", cx), "a@example.com");
        assert_eq!(fill_in("b", cx), "b");
        assert_eq!(changes.get(), 2);
        input.update(cx, |input, cx| input.set_max_length(Some(3), cx));
        assert_eq!(fill_in("abcdef", cx), "abc");
        assert_eq!(fill_in("", cx), "");
    }
}
