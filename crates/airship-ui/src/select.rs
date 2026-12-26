mod keys;

use gpui::{
    AccessibleAction, Action, Anchor, App, Bounds, Context, Edges, EventEmitter, FocusHandle,
    Focusable, Hsla, IntoElement, KeyContext, KeyDownEvent, LineCap, LineJoin, MouseButton,
    MouseDownEvent, PathBuilder, PathStyle, Pixels, Render, Role, ScrollHandle, SharedString,
    StrokeOptions, StyleRefinement, Subscription, Window, accesskit::ActionData, actions, anchored,
    canvas, deferred, div, hsla, point, prelude::*, px, white,
};

use crate::{
    focus::{clickable, disable, shown_on_focus},
    keys::bind,
    over_pages::over_pages,
    rich_text::plain_text,
};
use keys::{CLOSED_PAGE, Step, TypeAhead, step};

actions!(
    airship_ui,
    [
        /// Opens the options of the focused select.
        OpenOptions,
        /// Closes the options and chooses the one that the keys led to.
        CloseOptions,
        /// Chooses the highlighted option.
        ChooseOption,
        /// Opens the options, or goes on with what the user types.
        TypeSpace,
    ]
);

/// Chooses another option, or highlights it if the options are open.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = airship_ui, no_json)]
struct StepOption(Step);

/// A key that the open list takes without doing anything.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = airship_ui, no_json)]
struct Ignore;

const CONTEXT: &str = "AirshipSelect";

pub(crate) fn bind_keys(cx: &mut App) {
    let both: [(&str, Box<dyn Action>); 8] = [
        ("space", Box::new(TypeSpace)),
        ("shift-space", Box::new(TypeSpace)),
        ("down", Box::new(StepOption(Step::Next))),
        ("up", Box::new(StepOption(Step::Previous))),
        ("pagedown", Box::new(StepOption(Step::PageDown))),
        ("pageup", Box::new(StepOption(Step::PageUp))),
        ("home", Box::new(StepOption(Step::First))),
        ("end", Box::new(StepOption(Step::Last))),
    ];
    bind(CONTEXT, both, cx);
    let closed: [(&str, Box<dyn Action>); 8] = [
        ("enter", Box::new(OpenOptions)),
        ("shift-enter", Box::new(OpenOptions)),
        ("f4", Box::new(OpenOptions)),
        ("shift-f4", Box::new(OpenOptions)),
        ("alt-down", Box::new(OpenOptions)),
        ("alt-up", Box::new(OpenOptions)),
        ("right", Box::new(StepOption(Step::Next))),
        ("left", Box::new(StepOption(Step::Previous))),
    ];
    bind(&format!("{CONTEXT} && options == closed"), closed, cx);
    let open: [(&str, Box<dyn Action>); 24] = [
        ("shift-down", Box::new(StepOption(Step::Next))),
        ("ctrl-down", Box::new(StepOption(Step::Next))),
        ("shift-up", Box::new(StepOption(Step::Previous))),
        ("ctrl-up", Box::new(StepOption(Step::Previous))),
        ("shift-pagedown", Box::new(StepOption(Step::PageDown))),
        ("ctrl-pagedown", Box::new(StepOption(Step::PageDown))),
        ("shift-pageup", Box::new(StepOption(Step::PageUp))),
        ("ctrl-pageup", Box::new(StepOption(Step::PageUp))),
        ("shift-home", Box::new(StepOption(Step::First))),
        ("ctrl-home", Box::new(StepOption(Step::First))),
        ("shift-end", Box::new(StepOption(Step::Last))),
        ("ctrl-end", Box::new(StepOption(Step::Last))),
        ("enter", Box::new(ChooseOption)),
        ("shift-enter", Box::new(ChooseOption)),
        ("ctrl-enter", Box::new(ChooseOption)),
        ("alt-enter", Box::new(ChooseOption)),
        ("escape", Box::new(CloseOptions)),
        ("shift-escape", Box::new(CloseOptions)),
        ("tab", Box::new(CloseOptions)),
        ("shift-tab", Box::new(CloseOptions)),
        ("alt-down", Box::new(CloseOptions)),
        ("alt-up", Box::new(CloseOptions)),
        ("right", Box::new(Ignore)),
        ("left", Box::new(Ignore)),
    ];
    bind(&format!("{CONTEXT} && options == open"), open, cx);
}

/// The [`deferred`] priority that the options draw at, above modals and toasts.
const OPTIONS_PRIORITY: usize = 1100;
const MAX_OPTIONS_HEIGHT: Pixels = px(280.);
/// In a window without room above and below the control.
const MIN_OPTIONS_HEIGHT: Pixels = px(60.);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub value: SharedString,
    pub label: SharedString,
    name: Option<SharedString>,
}

impl SelectOption {
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            name: None,
        }
    }

    /// Says what assistive technology reads and what typing finds, if that is not the label.
    pub fn with_name(self, name: impl Into<SharedString>) -> Self {
        Self {
            name: Some(name.into()),
            ..self
        }
    }

    fn name(&self) -> &SharedString {
        self.name.as_ref().unwrap_or(&self.label)
    }
}

/// The colours that the style of the control does not cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectColors {
    pub placeholder: Hsla,
    /// The background of the list of options.
    pub options: Hsla,
    pub options_border: Hsla,
    /// The background of the option that enter chooses.
    pub highlight: Hsla,
}

impl Default for SelectColors {
    fn default() -> Self {
        Self {
            placeholder: hsla(0.0, 0.0, 0.5, 1.0),
            options: white(),
            options_border: hsla(0.0, 0.0, 0.8, 1.0),
            highlight: hsla(0.6, 0.9, 0.9, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectEvent {
    /// The user chose another option or took the choice back.
    /// [`Select::set_selected`] does not emit this.
    Changed,
}

/// The open list. Its rows are the options, after the row that takes the
/// choice back if the select has one.
struct Open {
    /// The row that enter chooses.
    highlighted: Option<usize>,
    /// The row that the keys led to, which closing chooses. The mouse only highlights.
    reached: Option<usize>,
    scroll: ScrollHandle,
}

impl Open {
    /// How many rows page up and page down go.
    fn page(&self) -> usize {
        let Some(row) = self.scroll.bounds_for_item(0) else {
            return CLOSED_PAGE;
        };
        let in_view = (self.scroll.bounds().size.height / row.size.height).round() as usize;
        in_view.saturating_sub(1)
    }
}

/// A drop-down that picks one of many options.
///
/// The options open below the control, or above it if there is more room, and
/// never cover it. The keys
/// do what they do in a browser on Windows: while the options are closed, an
/// arrow or the first letters of a label choose at once. While they are open,
/// they highlight, and escape, tab or a press elsewhere chooses what they led to.
pub struct Select {
    focus: FocusHandle,
    options: Vec<SelectOption>,
    selected: Option<usize>,
    open: Option<Open>,
    typed: TypeAhead,
    placeholder: SharedString,
    label: Option<SharedString>,
    disabled: bool,
    required: bool,
    clearable: bool,
    colors: SelectColors,
    letter_spacing: Pixels,
    arrow_size: Pixels,
    style: StyleRefinement,
    focused_style: StyleRefinement,
    bounds: Bounds<Pixels>,
    _blur: Subscription,
}

impl EventEmitter<SelectEvent> for Select {}

impl Select {
    pub fn new(options: Vec<SelectOption>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let blur = cx.on_blur(&focus, window, |select, _, cx| select.close(cx));
        Self {
            focus,
            options,
            selected: None,
            open: None,
            typed: TypeAhead::default(),
            placeholder: SharedString::default(),
            label: None,
            disabled: false,
            required: false,
            clearable: false,
            colors: SelectColors::default(),
            letter_spacing: px(0.),
            arrow_size: px(12.),
            style: StyleRefinement::default(),
            focused_style: StyleRefinement::default(),
            bounds: Bounds::default(),
            _blur: blur,
        }
    }

    pub fn selected(&self) -> Option<&SelectOption> {
        self.options.get(self.selected?)
    }

    /// Selects the option with this value, or none if there is no such option.
    /// Emits no event.
    pub fn set_selected(&mut self, value: Option<&str>, cx: &mut Context<Self>) {
        self.selected = value.and_then(|value| self.option_with(value));
        cx.notify();
    }

    /// Replaces the options and keeps the selected value if it is still there. An open list stays
    /// open at the same option.
    pub fn set_options(&mut self, options: Vec<SelectOption>, cx: &mut Context<Self>) {
        self.change_rows(|select| {
            let selected = select.selected().map(|option| option.value.clone());
            select.options = options;
            select.selected = selected.and_then(|value| select.option_with(&value));
        });
        cx.notify();
    }

    /// What the control shows while nothing is selected.
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = text.into();
        cx.notify();
    }

    /// The name that assistive technology reads for the control.
    pub fn set_label(&mut self, label: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.label = Some(label.into()).filter(|label| !label.is_empty());
        cx.notify();
    }

    /// Disabling closes the options and chooses the one that the keys led to, as in a browser.
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        if disabled {
            self.close(cx);
        }
        cx.notify();
    }

    /// Tells assistive technology that the user has to choose something.
    pub fn set_required(&mut self, required: bool, cx: &mut Context<Self>) {
        self.required = required;
        cx.notify();
    }

    /// Puts a row with the placeholder above the options. Choosing it takes
    /// the choice back and emits [`SelectEvent::Changed`] like any other
    /// change, after which [`Select::selected`] is `None`.
    pub fn set_clearable(&mut self, clearable: bool, cx: &mut Context<Self>) {
        self.change_rows(|select| select.clearable = clearable);
        cx.notify();
    }

    pub fn set_colors(&mut self, colors: SelectColors, cx: &mut Context<Self>) {
        self.colors = colors;
        cx.notify();
    }

    /// Adds this much room after every character, or takes it away if negative.
    pub fn set_letter_spacing(&mut self, spacing: Pixels, cx: &mut Context<Self>) {
        self.letter_spacing = spacing;
        cx.notify();
    }

    /// The side of the square that holds the arrow. It is 12 px unless this says otherwise.
    pub fn set_arrow_size(&mut self, side: Pixels, cx: &mut Context<Self>) {
        self.arrow_size = side;
        cx.notify();
    }

    /// Replaces the style of the control. The options take its text style.
    pub fn set_style(
        &mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement,
        cx: &mut Context<Self>,
    ) {
        self.style = style(StyleRefinement::default());
        cx.notify();
    }

    /// Replaces the style that applies on top while the control has focus.
    pub fn set_focused_style(
        &mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement,
        cx: &mut Context<Self>,
    ) {
        self.focused_style = style(StyleRefinement::default());
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        self.open = Some(Open {
            highlighted: None,
            reached: None,
            scroll: ScrollHandle::new(),
        });
        if let Some(row) = self.chosen_row() {
            self.go_to(row, cx);
        }
        cx.notify();
    }

    /// Closes the options and chooses the one that the keys led to.
    fn close(&mut self, cx: &mut Context<Self>) {
        let reached = self.open.as_ref().and_then(|open| open.reached);
        self.choose(reached, cx);
    }

    fn option_with(&self, value: &str) -> Option<usize> {
        let mut options = self.options.iter();
        options.position(|option| option.value.as_ref() == value)
    }

    /// Lets an open list follow its options to their new rows. Without the option that the keys
    /// led to, it starts again at the choice.
    fn change_rows(&mut self, change: impl FnOnce(&mut Self)) {
        let value_of = |row: usize| {
            let option = row.checked_sub(self.rows_above());
            option.map(|option| self.options[option].value.clone())
        };
        let open = self.open.as_ref();
        let before = open.map(|open| [open.highlighted, open.reached].map(|row| row.map(value_of)));
        change(self);
        let Some(before) = before else { return };
        let [highlighted, reached] = before.map(|value| match value? {
            Some(value) => Some(self.row_of(self.option_with(&value)?)),
            None => self.clearable.then_some(0),
        });
        let highlighted = highlighted.or(reached).or(self.chosen_row());
        if let Some(open) = &mut self.open {
            open.highlighted = highlighted;
            open.reached = reached;
            if let Some(row) = highlighted {
                open.scroll.scroll_to_item(row);
            }
        }
    }

    /// How many rows stand above the options.
    fn rows_above(&self) -> usize {
        usize::from(self.clearable)
    }

    fn row_of(&self, option: usize) -> usize {
        option + self.rows_above()
    }

    /// The row of the choice. While no option is chosen, the row that says so is.
    fn chosen_row(&self) -> Option<usize> {
        match self.selected {
            Some(option) => Some(self.row_of(option)),
            None => self.clearable.then_some(0),
        }
    }

    /// Where the keys lead: to a highlight in the open list, else to a choice.
    fn go_to(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else {
            return self.choose(Some(row), cx);
        };
        open.highlighted = Some(row);
        open.reached = Some(row);
        open.scroll.scroll_to_item(row);
        cx.notify();
    }

    /// The row that the next key starts from.
    fn current_row(&self) -> Option<usize> {
        match &self.open {
            Some(open) => open.highlighted,
            None => self.chosen_row(),
        }
    }

    fn step(&mut self, StepOption(key): &StepOption, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.row_of(self.options.len());
        let page = self.open.as_ref().map_or(CLOSED_PAGE, Open::page);
        if let Some(row) = step(self.current_row(), *key, count, page) {
            self.go_to(row, cx);
        }
    }

    fn highlighted(&self) -> Option<usize> {
        self.open.as_ref()?.highlighted
    }

    /// Chooses what this row of the list stands for.
    fn choose(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            cx.notify();
        }
        let Some(row) = row else { return };
        let option = row.checked_sub(self.rows_above());
        if option != self.selected {
            self.selected = option;
            cx.notify();
            cx.emit(SelectEvent::Changed);
        }
    }

    /// Chooses the option that assistive technology names.
    fn choose_requested(&mut self, data: Option<&ActionData>, cx: &mut Context<Self>) {
        let Some(ActionData::Value(wanted)) = data else {
            return;
        };
        let option = self
            .options
            .iter()
            .position(|option| option.name().as_ref() == wanted.as_ref());
        if let Some(option) = option {
            self.choose(Some(self.row_of(option)), cx);
        } else if self.clearable && (wanted.is_empty() || **wanted == *self.placeholder) {
            self.choose(Some(0), cx);
        }
    }

    fn set_open(&mut self, open: &bool, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if *open {
            self.open(cx);
        } else {
            self.close(cx);
        }
    }

    /// Finds an option by what the user types.
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.alt {
            return;
        }
        let Some(typed) = keystroke.key_char.as_deref() else {
            return;
        };
        if typed.chars().any(char::is_control) {
            return;
        }
        self.type_letters(typed, cx);
        cx.stop_propagation();
    }

    fn type_letters(&mut self, letters: &str, cx: &mut Context<Self>) {
        let clear = self.clearable.then(|| self.placeholder.to_string());
        let options = self.options.iter().map(|option| option.name().to_string());
        let names: Vec<String> = clear.into_iter().chain(options).collect();
        let now = cx.background_executor().now();
        let found = self.typed.find(letters, self.current_row(), &names, now);
        if let Some(row) = found {
            self.go_to(row, cx);
        }
    }

    fn type_space(&mut self, _: &TypeSpace, _: &mut Window, cx: &mut Context<Self>) {
        if self.typed.is_going_on(cx.background_executor().now()) {
            self.type_letters(" ", cx);
        } else if self.open.is_none() {
            self.open(cx);
        }
    }

    /// How high the options can be without covering the control. They open on the side with more
    /// room if they do not fit below.
    fn room_for_options(&self, window: &Window) -> Pixels {
        let edge = window.client_inset().unwrap_or_default();
        let above = self.bounds.top() - edge;
        let below = window.viewport_size().height - edge - self.bounds.bottom();
        let room = above.max(below);
        room.clamp(MIN_OPTIONS_HEIGHT, MAX_OPTIONS_HEIGHT)
    }

    fn render_options(
        &self,
        open: &Open,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let SelectColors {
            options,
            options_border,
            highlight,
            ..
        } = self.colors;
        let count = self.row_of(self.options.len());
        let clear = self.clearable.then_some([&self.placeholder; 2]);
        let of_options = self.options.iter().map(|it| [it.name(), &it.label]);
        let texts = clear.into_iter().chain(of_options);
        let chosen = self.chosen_row();
        let rows = texts.enumerate().map(|(ix, [name, label])| {
            let highlighted = open.highlighted == Some(ix);
            let row = div()
                .id(ix)
                .role(Role::ListBoxOption)
                .aria_label(name.clone())
                .aria_selected(chosen == Some(ix))
                .aria_position_in_set(ix)
                .px_2()
                .py_1()
                .flex_none()
                .cursor_pointer()
                .when(highlighted, |row| {
                    row.bg(highlight).aria_active_descendant()
                })
                .on_mouse_move(cx.listener(move |select, _, _, cx| {
                    if let Some(open) = &mut select.open
                        && open.highlighted != Some(ix)
                    {
                        open.highlighted = Some(ix);
                        cx.notify();
                    }
                }))
                .child(plain_text(one_line(label), self.letter_spacing, Some(1)));
            clickable(
                row,
                None,
                cx.listener(move |select, _, _, cx| select.choose(Some(ix), cx)),
            )
        });
        let trigger = self.bounds;
        let list = div()
            .id("options")
            .role(Role::ListBox)
            .aria_size_of_set(count)
            .occlude()
            .flex()
            .flex_col()
            .min_w(trigger.size.width)
            .max_w(window.viewport_size().width - px(8.))
            .max_h(self.room_for_options(window))
            .overflow_y_scroll()
            .track_scroll(&open.scroll)
            .bg(options)
            .border_1()
            .border_color(options_border)
            .rounded_md()
            .shadow_md()
            // A press must not reach what is around the control, nor take focus from it.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(move |select, event: &MouseDownEvent, _, cx| {
                // A press on the control itself closes the options there.
                if !select.bounds.contains(&event.position) {
                    select.close(cx);
                }
            }))
            .children(rows);
        deferred(
            anchored()
                .attach(trigger, Anchor::BottomLeft)
                .snap_to_window_with_margin(Edges {
                    left: px(4.),
                    right: px(4.),
                    ..Default::default()
                })
                .child(over_pages("layer", list)),
        )
        .with_priority(OPTIONS_PRIORITY)
    }
}

impl Focusable for Select {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Select {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let spoken = self.selected().map_or(&self.placeholder, |it| it.name());
        let spoken = Some(spoken.clone()).filter(|words| !words.is_empty());
        let selected = self.selected().map(|option| option.label.clone());
        let shown = selected.as_ref().unwrap_or(&self.placeholder);
        let words = plain_text(one_line(shown), self.letter_spacing, Some(1));
        // The words keep their width, so that they are cut off and do not end in dots.
        let shown = div()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_x_hidden()
            .when(selected.is_none(), |shown| {
                shown.text_color(self.colors.placeholder)
            })
            .child(div().flex_none().min_w_full().child(words));
        let entity = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                entity
                    .update(cx, |select, cx| {
                        if std::mem::replace(&mut select.bounds, bounds) != bounds
                            && select.open.is_some()
                        {
                            cx.notify();
                        }
                    })
                    .ok();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let mut root = div()
            .id("select")
            .role(Role::ComboBox)
            .when(!self.disabled, |root| {
                root.aria_expanded(self.open.is_some())
            })
            .when_some(self.label.clone(), |root, label| root.aria_label(label))
            .when_some(spoken, |root, value| root.aria_value(value))
            .relative()
            .flex()
            .items_center()
            .gap_2();
        root.style().refine(&self.style);
        let arrow = chevron(self.arrow_size);
        let root = root.child(shown).child(arrow).child(measure);
        if self.disabled {
            return disable(root, &self.focus.clone().tab_stop(false), window);
        }
        let mut root = root;
        if self.focus.is_focused(window) {
            root.style().refine(&self.focused_style);
        }
        let mut context = KeyContext::default();
        context.add(CONTEXT);
        context.set("options", if self.is_open() { "open" } else { "closed" });
        let expand = cx.listener(Self::set_open);
        let collapse = cx.listener(Self::set_open);
        let select = cx.entity();
        root.when(self.required, |root| {
            root.a11y_synthetic_children(|it| it.parent_node().set_required())
        })
        .key_context(context)
        .track_focus(&self.focus)
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|select, _, window, cx| select.set_open(&!select.is_open(), window, cx)),
        )
        .on_a11y_action(AccessibleAction::Expand, move |_, window, cx| {
            expand(&true, window, cx)
        })
        .on_a11y_action(AccessibleAction::Collapse, move |_, window, cx| {
            collapse(&false, window, cx)
        })
        .on_a11y_action(AccessibleAction::SetValue, move |data, _, cx| {
            select.update(cx, |select, cx| select.choose_requested(data, cx))
        })
        .on_key_down(cx.listener(Self::key_down))
        .on_action(cx.listener(|select, _: &OpenOptions, _, cx| select.open(cx)))
        .on_action(cx.listener(|select, _: &CloseOptions, _, cx| select.close(cx)))
        .on_action(
            cx.listener(|select, _: &ChooseOption, _, cx| select.choose(select.highlighted(), cx)),
        )
        .on_action(cx.listener(Self::step))
        .on_action(cx.listener(Self::type_space))
        .on_action(|_: &Ignore, _, _| {})
        .children(shown_on_focus(&self.focus, window))
        .when_some(self.open.as_ref(), |root, open| {
            root.child(self.render_options(open, window, cx))
        })
    }
}

/// A label as a browser writes it, which makes a space of a line break.
fn one_line(label: &SharedString) -> SharedString {
    if label.contains(['\r', '\n']) {
        label.replace(['\r', '\n'], " ").into()
    } else {
        label.clone()
    }
}

/// An arrow pointing down in a square with this side, in the text colour. It has the shape of the
/// arrow in the dropdowns of the Web SDK. There it is a picture behind the text, so a large one
/// does not make the row higher.
fn chevron(side: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let mut path = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: (side * 0.075).as_f32(),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            let [start, tip, end] = [(-0.329, -0.163), (0., 0.167), (0.329, -0.163)]
                .map(|(x, y)| bounds.center() + point(side * x, side * y));
            path.move_to(start);
            path.line_to(tip);
            path.line_to(end);
            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .flex_none()
    .w(side)
    .h_0()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    /// Tests outside the crate cannot send accessibility requests.
    #[gpui::test]
    fn assistive_technology_chooses_by_label(cx: &mut TestAppContext) {
        let (select, cx) = cx.add_window_view(|window, cx| {
            let options = vec![
                SelectOption::new("in", "India"),
                SelectOption::new("np", "Nepal"),
            ];
            Select::new(options, window, cx)
        });
        let mut choose = |label: &str| {
            select.update(cx, |select, cx| {
                select.choose_requested(Some(&ActionData::Value(label.into())), cx);
                select.selected().map(|option| option.value.to_string())
            })
        };
        assert_eq!(choose("Nepal").as_deref(), Some("np"));
        assert_eq!(choose("Atlantis").as_deref(), Some("np"));
    }

    #[gpui::test]
    fn assistive_technology_takes_the_choice_back(cx: &mut TestAppContext) {
        let (select, cx) = cx.add_window_view(|window, cx| {
            let mut select = Select::new(vec![SelectOption::new("in", "India")], window, cx);
            select.set_placeholder("Any country", cx);
            select
        });
        let mut choose = |label: &str, clearable: bool| {
            select.update(cx, |select, cx| {
                select.set_clearable(clearable, cx);
                select.choose_requested(Some(&ActionData::Value(label.into())), cx);
                select.selected().map(|option| option.value.to_string())
            })
        };
        assert_eq!(choose("India", false).as_deref(), Some("in"));
        assert_eq!(choose("Any country", false).as_deref(), Some("in"));
        assert_eq!(choose("Any country", true), None);
        assert_eq!(choose("India", true).as_deref(), Some("in"));
        assert_eq!(choose("", true), None);
    }
}
