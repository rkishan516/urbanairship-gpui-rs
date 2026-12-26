use std::collections::HashMap;

use airship_layout::model::{
    Dropdown, LabelRelation, NodeId, TextAppearance, TextInput as TextInputModel, TextInputType,
    View, ViewKind,
};
use airship_layout::scene::SceneEvent;
use airship_ui::{
    InputColors, ScrollbarColors, ScrollbarWidth, Select, SelectColors, SelectEvent, SelectOption,
    TextInput, TextInputEvent, font_features, is_covered, text_baseline,
};
use gpui::{
    AnyElement, App, Context, Entity, Focusable, Hsla, MouseButton, Pixels, Refineable, Role,
    SharedString, StyleRefinement, Subscription, TextRun, TextStyle, Window, accesskit::Live, div,
    hsla, prelude::*, px, relative, rgb, white,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::container::inner_ring;
use super::placed::FirstRow;
use super::{Frame, Name, graphic, hugs, is_required, part_id};
use crate::fonts;
use crate::scene_view::{BEHIND, BEHIND_OPACITY, PressOn, SceneView};
use crate::style::{self, Slot};

/// The room between the border of a field and its text.
const PADDING: f32 = 5.;
/// How high a row in a dropdown or in a field for many lines is in parts of the font size.
const LINE_HEIGHT: f32 = 1.15;

/// The fields that keep a caret, a selection or an open list between frames.
#[derive(Default)]
pub(crate) struct Controls {
    texts: HashMap<NodeId, Control<TextInput>>,
    selects: HashMap<NodeId, Control<Select>>,
}

impl Controls {
    /// Whether the caret is in one of the text fields.
    pub fn is_typing(&self, window: &Window, cx: &App) -> bool {
        let mut texts = self.texts.values();
        texts.any(|it| it.entity.focus_handle(cx).is_focused(window))
    }

    /// Whether the keyboard is in one of the text fields or lists.
    pub fn have_focus(&self, window: &Window, cx: &App) -> bool {
        let mut selects = self.selects.values();
        self.is_typing(window, cx)
            || selects.any(|it| it.entity.focus_handle(cx).is_focused(window))
    }

    /// Whether the keyboard is in the text field or in the list of `node`.
    fn is_focused(&self, node: NodeId, window: &Window, cx: &App) -> bool {
        let text = self.texts.get(&node).map(|it| it.entity.focus_handle(cx));
        let select = self.selects.get(&node).map(|it| it.entity.focus_handle(cx));
        let mut parts = text.into_iter().chain(select);
        parts.any(|focus| focus.is_focused(window))
    }
}

struct Control<T> {
    entity: Entity<T>,
    look: Option<Look>,
    _changes: Subscription,
}

/// What a control was last told, so that it only hears about changes.
#[derive(Debug, Clone, PartialEq)]
struct Look {
    style: StyleRefinement,
    letter_spacing: Pixels,
    name: SharedString,
    placeholder: SharedString,
    placeholder_color: Hsla,
    /// Behind the open list of a select.
    list_color: Hsla,
    is_disabled: bool,
    is_required: bool,
    options: Vec<SelectOption>,
    /// The side of the square that holds the arrow of a select.
    arrow: Pixels,
    /// Whether a select starts with a row that takes the choice back.
    is_clearable: bool,
    /// The scroll bar of a field for many lines.
    bar: (ScrollbarWidth, Option<ScrollbarColors>),
    is_rtl: bool,
}

impl Look {
    /// How wide the widest of these texts is, in whole pixels as in a browser.
    fn width_of<'a>(
        &self,
        texts: impl Iterator<Item = &'a SharedString>,
        window: &Window,
    ) -> Pixels {
        let style = text_style(&self.style, window);
        let size = style.font_size.to_pixels(window.rem_size());
        let mut font = style.font();
        font.features = font_features(&font.features, self.letter_spacing);
        let widths = texts.map(|text| {
            // A label may have more than one line, which a dropdown writes as one.
            let text = SharedString::from(text.replace(['\r', '\n'], " "));
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                ..Default::default()
            };
            let letters = text.graphemes(true).count() as f32;
            let line = window.text_system().layout_line(text, size, &[run], None);
            line.width + self.letter_spacing * letters
        });
        let widest = widths.fold(px(0.), Pixels::max);
        // The sum of the letters may be a hair over the whole pixel that it stands for.
        px((widest.as_f32() * 64.).floor() / 64.).ceil()
    }
}

/// The text of a control in this style.
fn text_style(style: &StyleRefinement, window: &Window) -> TextStyle {
    let mut text = window.text_style();
    text.refine(&style.text);
    text
}

/// How much room for text a field in this style has when nothing says its width. A field for many
/// lines has it for this scroll bar too.
fn own_width(style: &StyleRefinement, bar: Option<ScrollbarWidth>, window: &Window) -> Pixels {
    let text = text_style(style, window);
    let size = text.font_size.to_pixels(window.rem_size());
    let fonts = window.text_system();
    let font = fonts.resolve_font(&text.font());
    let letter = fonts.layout_width(font, size, 'x');
    match bar {
        Some(bar) => fonts::area_width(letter, bar.room()),
        None => fonts::field_width(letter, fonts.bounding_box(font, size).size.width),
    }
}

/// How high the row of a field for one line is.
fn only_row(style: &StyleRefinement, window: &Window) -> Pixels {
    let text = text_style(style, window);
    let size = text.font_size.to_pixels(window.rem_size());
    let fonts = window.text_system();
    let wanted = text.font();
    let font = fonts.resolve_font(&wanted);
    let drawn = fonts
        .get_font_for_id(font)
        .filter(|drawn| !drawn.family.eq_ignore_ascii_case(&wanted.family))
        .unwrap_or(wanted);
    let scale = window.scale_factor();
    let height = fonts::row_height(
        &drawn,
        fonts.ascent(font, size) * scale,
        fonts.descent(font, size) * scale,
        size * scale,
    );
    height / scale
}

/// The emoji of a country. Windows has no flags and shows the two letters.
fn flag(country_code: &str) -> String {
    let letters = country_code.chars().map(|letter| {
        let place = letter.to_ascii_uppercase() as u32;
        match letter.is_ascii_alphabetic() {
            true => char::from_u32(place - 'A' as u32 + '🇦' as u32).unwrap_or(letter),
            false => letter,
        }
    });
    letters.collect()
}

impl SceneView {
    /// Where the words of a field for one line stand.
    pub(super) fn row_of_field(&self, input: &TextInputModel, window: &Window) -> Option<FirstRow> {
        if input.input_type == TextInputType::TextMultiline {
            return None;
        }
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        let size = size * self.text_scale() as f32;
        let style = self.text_look(&input.text_appearance).text_size(size);
        let height = only_row(&style, window);
        let font = text_style(&style, window).font();
        Some(FirstRow {
            height: Some(height.into()),
            base: text_baseline(&font, size, height, window).into(),
        })
    }

    pub(super) fn draw_text_input(
        &mut self,
        view: &View,
        input: &TextInputModel,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_multiline = input.input_type == TextInputType::TextMultiline;
        let placeholder = input.placeholder.clone().unwrap_or_default();
        let mut look = self.look(view, &input.text_appearance, placeholder.into(), window);
        let mut children = Vec::new();
        let has_countries = input.input_type == TextInputType::Sms && !input.locales.is_empty();
        if has_countries {
            // Unlike other fields, this one takes the font and the size of the layout.
            look.style = self
                .text_style(&input.text_appearance, cx)
                .line_height(relative(LINE_HEIGHT))
                .p(px(PADDING));
            children.push(self.draw_locales(view, input, &look, window, cx));
        }
        if !is_multiline {
            let height = only_row(&look.style, window);
            look.style = look.style.line_height(height);
        }
        let grows = is_multiline && hugs(slot.width) && hugs(slot.height);
        look.style = if grows {
            // Even an empty field has room for a caret.
            look.style.flex_1().min_w(px(2. * PADDING + 1.))
        } else if hugs(slot.width) {
            let bar = is_multiline.then_some(look.bar.0);
            let width = own_width(&look.style, bar, window) + px(2. * PADDING);
            look.style.w(width).min_w_0()
        } else {
            look.style.flex_1().min_w_0()
        };
        // The Web SDK leaves a field beside countries as high as its row.
        if !hugs(slot.height) && !has_countries {
            look.style = look.style.h_full();
        }
        children.push(self.sync_text_input(view.id, is_multiline, look, window, cx));
        if let Some(icon) = self.state.icon(view.id) {
            let glyph = graphic::Layer::Glyph(graphic::glyph(icon, &self.state));
            children.push(
                div()
                    .flex_none()
                    .relative()
                    .size(graphic::DEFAULT_SIDE)
                    .mx(px(PADDING))
                    .child(graphic::stack(part_id(view.id, "icon_end"), vec![glyph]))
                    .into_any_element(),
            );
        }
        children.extend(self.add_blank(view.id));
        let is_focused = self.controls.is_focused(view.id, window, cx);
        self.frame_field(view, slot, children, is_focused, cx)
    }

    /// The countries of an SMS input, in front of the number.
    fn draw_locales(
        &mut self,
        view: &View,
        input: &TextInputModel,
        look: &Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let options = input.locales.iter().enumerate().map(|(index, locale)| {
            let name = format!("{} {}", locale.country_code, locale.prefix);
            SelectOption::new(index.to_string(), flag(&locale.country_code)).with_name(name)
        });
        let options: Vec<_> = options.collect();
        let size = style::points(self.font_size(&input.text_appearance));
        let width = look.width_of(options.iter().map(|it| &it.label), window);
        let style = look.style.clone();
        let look = Look {
            style: style
                .flex_none()
                .self_stretch()
                .pr_0()
                .gap(size * 0.15)
                .w(width + px(PADDING) + size * 0.9),
            name: self.words(&["ua_country_code"], "Country code"),
            options,
            arrow: size * 0.75,
            ..look.clone()
        };
        let node = view.id;
        let selected = self.state.sms_locale(node);
        self.sync_select(node, Some(selected), look, window, cx, move |index| {
            let index = index?;
            Some(SceneEvent::SmsLocaleSelected { input: node, index })
        })
    }

    pub(super) fn draw_dropdown(
        &mut self,
        view: &View,
        dropdown: &Dropdown,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let placeholder = dropdown.placeholder.clone().unwrap_or_default();
        let mut look = self.look(view, &dropdown.text_appearance, placeholder.into(), window);
        let order = self.state.item_order(view.id);
        look.options = order
            .into_iter()
            .filter_map(|index| {
                let option = dropdown.options.get(index)?;
                let keys: Vec<&String> = option.refs.iter().chain(&option.r#ref).collect();
                let label = self.words(&keys, &option.label);
                Some(SelectOption::new(index.to_string(), label))
            })
            .collect();
        // The arrow follows the size of the layout, though the words do not.
        let size = style::points(self.font_size(&dropdown.text_appearance));
        look.arrow = size * 0.75;
        look.style = look.style.gap(size * 0.45);
        look.style = if hugs(slot.width) {
            let texts = look.options.iter().map(|it| &it.label);
            let width = look.width_of(texts.chain([&look.placeholder]), window);
            let width = width + px(2. * PADDING) + size * 1.2;
            look.style.w(width).min_w_0()
        } else {
            look.style.flex_1().min_w_0()
        };
        if !hugs(slot.height) {
            look.style = look.style.h_full();
        }
        // As on the web, where the first entry of a dropdown that may stay
        // without an answer shows the placeholder and stands for no answer.
        look.is_clearable = !dropdown.validation.required;
        let node = view.id;
        let selected = self.state.selected_option(node);
        let select = self.sync_select(node, selected, look, window, cx, move |index| {
            Some(match index {
                Some(index) => SceneEvent::OptionSelected {
                    dropdown: node,
                    index,
                },
                None => SceneEvent::OptionCleared { dropdown: node },
            })
        });
        let is_focused = self.controls.is_focused(view.id, window, cx);
        self.frame_field(view, slot, vec![select], is_focused, cx)
    }

    fn frame_field(
        &mut self,
        view: &View,
        slot: Slot,
        children: Vec<AnyElement>,
        is_focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_rtl = self.is_rtl();
        let row = div()
            .flex()
            .when(is_rtl, |row| row.flex_row_reverse())
            .items_center()
            .w_full()
            .when(!hugs(slot.height), |row| row.h_full())
            // A press in a field selects text. It does not drag the banner.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    if is_covered(window) {
                        return;
                    }
                    this.note_press(PressOn::Field);
                    this.take_press(event, window, cx);
                }),
            )
            .children(children);
        let mut children = vec![row.into_any_element()];
        if self.state.shows_error(view.id) {
            children.push(self.draw_alert(view.id));
        }
        let mut frame = Frame::column(children).with_role(Role::Group);
        frame.layout = self.dim_when_off(frame.layout, view.id);
        if hugs(slot.width) {
            frame.layout = frame.layout.max_w_full();
        }
        frame.name = Name::Inside;
        if is_focused {
            let border = self.state.border(view.id);
            if border.is_some_and(|it| it.stroke_color.is_some()) {
                frame.border_opacity = 0.7;
            } else {
                frame.ring = Some(inner_ring());
            }
        }
        self.frame(view, slot, frame, cx)
    }

    /// Tells a screen reader that the input is wrong. It draws nothing, as the
    /// layout has its own way to show that.
    fn draw_alert(&self, node: NodeId) -> AnyElement {
        div()
            .id(part_id(node, "alert"))
            .role(Role::Alert)
            .aria_label(self.words(&["ua_invalid_input"], "Invalid input"))
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
            .absolute()
            .into_any_element()
    }

    /// A field writes with the font and the size of the app around the scene,
    /// as on the web. Only the rest comes from the layout.
    fn look(
        &self,
        view: &View,
        appearance: &TextAppearance,
        placeholder: SharedString,
        window: &Window,
    ) -> Look {
        let name = self
            .description(view.id)
            .or_else(|| self.name_from_label(view, LabelRelation::Labels))
            .unwrap_or_else(|| match view.kind {
                // As in a browser, where it is the value until an option is chosen.
                ViewKind::Dropdown(_) => SharedString::default(),
                _ => placeholder.clone(),
            });
        let name = match self.name_from_label(view, LabelRelation::Describes) {
            Some(more) if name.is_empty() => more,
            Some(more) => format!("{name}. {more}").into(),
            None => name,
        };
        let text = appearance.color.as_ref();
        let text = text.map_or(gpui::black(), |color| style::hsla(self.state.color(color)));
        let placeholder_color = appearance.place_holder_color.as_ref();
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        Look {
            style: self
                .text_look(appearance)
                .text_size(size * self.text_scale() as f32)
                .line_height(relative(LINE_HEIGHT))
                .p(px(PADDING)),
            letter_spacing: self.letter_spacing(appearance),
            name,
            placeholder,
            placeholder_color: placeholder_color
                .map_or(text, |color| style::hsla(self.state.color(color))),
            list_color: match self.state.background_color(view.id).map(style::hsla) {
                Some(color) if !color.is_transparent() => white().blend(color),
                // Without one, the list only has to show the text.
                _ if text.l > 0.6 => hsla(0., 0., 0.13, 1.),
                _ => white(),
            },
            is_disabled: !self.state.is_enabled(view.id),
            is_required: is_required(view),
            options: Vec::new(),
            arrow: px(0.),
            is_clearable: false,
            bar: (
                self.host_style.scrollbar_width,
                self.host_style.scrollbar_colors,
            ),
            is_rtl: self.is_rtl(),
        }
    }

    fn sync_text_input(
        &mut self,
        node: NodeId,
        is_multiline: bool,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control = self.controls.texts.entry(node).or_insert_with(|| {
            let press_bar = cx.listener(move |this, press, window, cx| {
                this.press_bar(node, *press, window, cx);
            });
            let entity = cx.new(|cx| {
                if is_multiline {
                    let mut input = TextInput::multi_line(window, cx);
                    input.on_bar(press_bar);
                    input
                } else {
                    TextInput::single_line(window, cx)
                }
            });
            let changes =
                cx.subscribe_in(&entity, window, move |this, input, event, window, cx| {
                    if *event == TextInputEvent::Changed {
                        let text = input.read(cx).text().to_owned();
                        this.apply(SceneEvent::TextChanged { input: node, text }, window, cx);
                    }
                });
            Control {
                entity,
                look: None,
                _changes: changes,
            }
        });
        let text = self.state.text(node);
        if control.entity.read(cx).text() != text {
            control
                .entity
                .update(cx, |input, cx| input.set_text(text, cx));
        }
        if control.look.as_ref() != Some(&look) {
            control.entity.update(cx, |input, cx| {
                input.set_label(look.name.clone(), cx);
                input.set_placeholder(look.placeholder.clone(), cx);
                input.set_required(look.is_required, cx);
                input.set_colors(
                    InputColors {
                        placeholder: look.placeholder_color,
                        selection: Hsla::from(rgb(BEHIND)).opacity(BEHIND_OPACITY),
                        caret: None,
                    },
                    cx,
                );
                input.set_selected_text(Some(white()), cx);
                // Disabling ends a selection, so it is only said when it changes.
                if input.is_disabled() != look.is_disabled {
                    input.set_disabled(look.is_disabled, cx);
                }
                input.set_scroll_bar(look.bar.0, look.bar.1, cx);
                input.set_rtl(look.is_rtl, cx);
                input.set_letter_spacing(look.letter_spacing, cx);
                input.set_style(|_| look.style.clone(), cx);
            });
            control.look = Some(look);
        }
        control.entity.clone().into_any_element()
    }

    /// `chosen` says what the scene hears when the user chooses the option
    /// with this index, or none.
    fn sync_select(
        &mut self,
        node: NodeId,
        selected: Option<usize>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
        chosen: impl Fn(Option<usize>) -> Option<SceneEvent> + 'static,
    ) -> AnyElement {
        let highlight = if self.state.environment().dark_mode {
            hsla(0.58, 1., 0.7, 0.25)
        } else {
            hsla(0.6, 0.9, 0.45, 0.25)
        };
        let control = self.controls.selects.entry(node).or_insert_with(|| {
            let entity = cx.new(|cx| Select::new(Vec::new(), window, cx));
            let changes =
                cx.subscribe_in(&entity, window, move |this, select, event, window, cx| {
                    let SelectEvent::Changed = event;
                    let index = select
                        .read(cx)
                        .selected()
                        .and_then(|it| it.value.parse().ok());
                    if let Some(event) = chosen(index) {
                        this.apply(event, window, cx);
                    }
                });
            Control {
                entity,
                look: None,
                _changes: changes,
            }
        });
        if control.look.as_ref() != Some(&look) {
            control.entity.update(cx, |select, cx| {
                if control.look.as_ref().map(|it| &it.options) != Some(&look.options) {
                    select.set_options(look.options.clone(), cx);
                }
                if control.look.as_ref().map(|it| it.is_disabled) != Some(look.is_disabled) {
                    select.set_disabled(look.is_disabled, cx);
                }
                if control.look.as_ref().map(|it| it.is_clearable) != Some(look.is_clearable) {
                    select.set_clearable(look.is_clearable, cx);
                }
                select.set_label(look.name.clone(), cx);
                select.set_placeholder(look.placeholder.clone(), cx);
                select.set_required(look.is_required, cx);
                select.set_colors(
                    SelectColors {
                        placeholder: look.placeholder_color,
                        options: look.list_color,
                        options_border: look.placeholder_color.opacity(0.4),
                        highlight,
                    },
                    cx,
                );
                select.set_letter_spacing(look.letter_spacing, cx);
                select.set_arrow_size(look.arrow, cx);
                select.set_style(|_| look.style.clone(), cx);
            });
            control.look = Some(look);
        }
        let wanted = selected.map(|index| index.to_string());
        let current = control.entity.read(cx).selected();
        if current.map(|it| it.value.as_ref()) != wanted.as_deref() {
            control
                .entity
                .update(cx, |select, cx| select.set_selected(wanted.as_deref(), cx));
        }
        control.entity.clone().into_any_element()
    }
}
