use airship_layout::model::{
    LabelRelation, NodeId, Score, ScoreStyle, ToggleLayout, ToggleLayoutKind, ToggleStyle, View,
    ViewKind,
};
use airship_layout::scene::SceneEvent;
use airship_ui::{Button, Figure, FocusRing, text_baseline};
use gpui::{
    AnyElement, App, BorderStyle, Bounds, Canvas, Context, Corners, Edges, ElementId, Hsla, Pixels,
    Point, Role, SharedString, TextAlign, TextStyle, Toggled, Window, canvas, div, fill, point,
    prelude::*, px, quad, size, transparent_black,
};

use super::squares::{Arrangement, Squares};
use super::{Frame, Name, filling, graphic, hugs, identifier, part_id};
use crate::scene_view::{SceneView, Under, note_front_button};
use crate::style::{self, Extent, Slot};

impl SceneView {
    pub(super) fn draw_toggle(
        &mut self,
        view: &View,
        style: &ToggleStyle,
        mut slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_on = self.state.is_selected(view.id);
        // The Web SDK builds a view of the kind `toggle` in another way than those in a controller.
        let is_toggle = matches!(view.kind, ViewKind::Toggle(_));
        let control = match style {
            ToggleStyle::Switch { toggle_colors } => {
                let color = if is_on {
                    &toggle_colors.on
                } else {
                    &toggle_colors.off
                };
                let color = style::hsla(self.state.color(color));
                if is_toggle {
                    let below = if hugs(slot.height) {
                        below_baseline(window)
                    } else {
                        px(0.)
                    };
                    let figure = switch(is_on, color, |area| (area.origin, px(1.)));
                    let figure = figure.flex_none().size(SWITCH_SIDE).mb(below);
                    figure.into_any_element()
                } else {
                    slot = as_square(slot);
                    let figure = switch(is_on, color, |area| {
                        let side = area.size.width.min(area.size.height);
                        let square = Bounds::centered_at(area.center(), size(side, side));
                        (square.origin, side / 100.)
                    });
                    figure.absolute().inset_0().into_any_element()
                }
            }
            ToggleStyle::Checkbox { bindings } => {
                let binding = if is_on {
                    &bindings.selected
                } else {
                    &bindings.unselected
                };
                let layers = graphic::binding(binding, &self.state);
                let side = graphic::DEFAULT_SIDE;
                let mark = graphic::stack(part_id(view.id, "mark"), layers);
                let mark = if is_toggle {
                    let square = div().absolute().top_0().left_0().w_full();
                    square.aspect_square().child(mark).into_any_element()
                } else {
                    mark
                };
                filling(slot)
                    .apply(div())
                    .relative()
                    .when(hugs(slot.width), |area| area.w(side))
                    .when(hugs(slot.height), |area| area.h(side))
                    .child(mark)
                    .into_any_element()
            }
        };
        let role = match (&view.kind, style) {
            (ViewKind::RadioInput(_), _) => Role::RadioButton,
            (_, ToggleStyle::Switch { .. }) => Role::Switch,
            (_, ToggleStyle::Checkbox { .. }) => Role::CheckBox,
        };
        let mut frame = Frame::column(vec![control]).with_role(role);
        frame.layout = match style {
            ToggleStyle::Checkbox { .. } => frame.layout.items_center().justify_center(),
            ToggleStyle::Switch { .. } if self.is_rtl() => frame.layout.items_end(),
            ToggleStyle::Switch { .. } => frame.layout.items_start(),
        };
        frame.toggled = Some(is_on);
        if let Some(name) = self.name_from_label(view, LabelRelation::Labels) {
            frame.name = Name::Else(name);
        }
        self.frame(view, slot, frame, cx)
    }

    /// A toggle in a controller has none, its shapes fit in it.
    pub(super) fn figure_of(&self, view: &View) -> Option<Figure> {
        let ViewKind::Toggle(toggle) = &view.kind else {
            return None;
        };
        Some(match toggle.style {
            ToggleStyle::Checkbox { .. } => Figure::Filling,
            ToggleStyle::Switch { .. } => Figure::Fixed {
                side: SWITCH_SIDE,
                is_at_right: self.is_rtl(),
            },
        })
    }

    pub(super) fn draw_toggle_layout(
        &mut self,
        view: &View,
        toggle: &ToggleLayout,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inside = self.inside(view, slot);
        self.add_line_break(view.id);
        let (mut children, ring_layer) =
            self.draw_below_content(view.id, &toggle.backgrounds, &toggle.view, inside, cx);
        children.extend(self.draw(&toggle.view, inside, window, cx));
        let mut frame = Frame::column(children).with_role(match toggle.kind {
            ToggleLayoutKind::Basic { .. } => Role::Switch,
            ToggleLayoutKind::Checkbox { .. } => Role::CheckBox,
            ToggleLayoutKind::Radio { .. } | ToggleLayoutKind::Score { .. } => Role::RadioButton,
        });
        frame.ring_layer = ring_layer;
        frame.toggled = Some(self.state.is_selected(view.id));
        frame.name = Name::Else(
            self.name_from_label(view, LabelRelation::Labels)
                .unwrap_or_else(|| self.spoken(&toggle.view)),
        );
        self.frame(view, slot, frame, cx)
    }

    pub(super) fn draw_score(
        &mut self,
        view: &View,
        score: &Score,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ScoreStyle::NumberRange {
            spacing,
            bindings,
            wrapping,
            ..
        } = &score.style;
        // A layout from the server could ask for any number of them.
        let numbers = score.style.numbers().into_iter().flatten();
        let numbers: Vec<f64> = numbers.take(MOST_SCORES).collect();
        let selected = self.state.score(view.id);
        let count = numbers.len();
        let mut font_size: f64 = 0.;
        for binding in [&bindings.selected, &bindings.unselected] {
            let appearance = binding.text_appearance.clone().unwrap_or_default();
            font_size = font_size.max(self.font_size(&appearance));
        }
        let mut items = Vec::new();
        for (index, number) in numbers.into_iter().enumerate() {
            let is_selected = selected == Some(number);
            let binding = if is_selected {
                &bindings.selected
            } else {
                &bindings.unselected
            };
            let appearance = binding.text_appearance.clone().unwrap_or_default();
            let layers = graphic::binding(binding, &self.state);
            let id = score_id(view.id, number);
            let mut item = self
                .score_button(view.id, number, id.clone(), cx)
                .aria_toggled(Toggled::from(is_selected))
                .aria_position_in_set(index);
            item.style().refine(&self.text_style(&appearance, cx));
            items.push(
                item.relative()
                    .size_full()
                    .child(graphic::stack((id, "mark"), layers))
                    .child(digits(number).absolute().inset_0())
                    .into_any_element(),
            );
        }
        let squares = Squares {
            items,
            arrangement: Arrangement {
                count,
                font_size: font_size as f32,
                gap: spacing.max(0.) as f32,
                wrapping: *wrapping,
                is_rtl: self.is_rtl(),
            },
            has_height: !hugs(slot.height),
        };
        let mut frame = Frame::column(vec![squares.into_any_element()]).with_role(Role::RadioGroup);
        frame.layout = self.dim_when_off(frame.layout, view.id);
        frame.count = Some(count);
        if let Some(name) = self.name_from_label(view, LabelRelation::Labels) {
            frame.name = Name::Else(name);
        }
        self.frame(view, slot, frame, cx)
    }

    fn score_button(
        &self,
        node: NodeId,
        score: f64,
        id: ElementId,
        cx: &mut Context<Self>,
    ) -> Button {
        note_front_button(Button::new(id), node, Under::Number(score), cx)
            .role(Role::RadioButton)
            .aria_label(ScoreStyle::text_of(score))
            .debug_selector(|| format!("score-{score}"))
            .disabled(!self.state.is_enabled(node))
            // The score is dimmed as a whole.
            .opacity(1.)
            .focus_ring(FocusRing::Auto)
            .ring_after_press()
            .on_press(cx.listener(Self::take_press))
            .on_click(cx.listener(move |this, event, window, cx| {
                let selected = SceneEvent::ScoreSelected { input: node, score };
                this.click(node, event, true, selected, window, cx);
            }))
    }

    /// The text of the label that says it belongs to `view`.
    pub(super) fn name_from_label(
        &self,
        view: &View,
        relation: LabelRelation,
    ) -> Option<SharedString> {
        let own = identifier(view)?;
        let mut found = None;
        self.state.layout().view.walk(&mut |other| {
            if let ViewKind::Label(label) = &other.kind
                && let Some(target) = &label.labels
                && target.view_id == own
                && target.relation == relation
                && found.is_none()
            {
                found = Some(self.spoken(other)).filter(|text| !text.is_empty());
            }
        });
        found
    }
}

/// The Web SDK has no limit. This one keeps a layout from taking all of the memory.
const MOST_SCORES: usize = 500;

/// Of the figure of a `toggle` with the style `switch`.
const SWITCH_SIDE: Pixels = px(32.);

/// A number of a score where the Web SDK has it. Its baseline is half the height of an "x" and a
/// twentieth of the square below the middle. The Web SDK ignores the `kerning` of the number.
fn digits(number: f64) -> Canvas<TextStyle> {
    let paint = move |area: Bounds<Pixels>, style: TextStyle, window: &mut Window, cx: &mut App| {
        let size = style.font_size.to_pixels(window.rem_size());
        let text = SharedString::from(ScoreStyle::text_of(number));
        let runs = [style.to_run(text.len())];
        let fonts = window.text_system();
        let x_height = fonts.x_height(fonts.resolve_font(&style.font()), size);
        let line = fonts.shape_line(text, size, &runs, None);
        let center = area.center();
        let baseline = center.y + area.size.height * 0.05 + x_height / 2.;
        // A browser puts half a pixel down, and GPUI puts it up.
        let scale = window.scale_factor();
        let baseline = px((baseline.as_f32() * scale).round() / scale);
        let origin = point(center.x - line.width / 2., baseline - line.ascent);
        let height = line.ascent + line.descent;
        // A number that cannot be painted is still there for assistive technology.
        let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
    };
    // GPUI does not know the font of the app while it paints what is `deferred`, as a modal is.
    canvas(|_, window, _| window.text_style(), paint)
}

/// The figure of the Web SDK, which is 32 units wide and high. It fills the thumb while it is on,
/// and the track while it is off, and draws the other part as a line. `place` says where in its
/// area the figure begins, and how long a unit is.
fn switch(
    is_on: bool,
    color: Hsla,
    place: impl Fn(Bounds<Pixels>) -> (Point<Pixels>, Pixels) + 'static,
) -> Canvas<()> {
    let paint = move |area: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let (origin, unit) = place(area);
        let part = |x: f32, y: f32, width: f32, height: f32| {
            Bounds::new(
                origin + point(unit * x, unit * y),
                size(unit * width, unit * height),
            )
        };
        let line = |bounds, corners: Corners<Pixels>, widths: Edges<Pixels>| {
            let style = BorderStyle::default();
            quad(bounds, corners, transparent_black(), widths, color, style)
        };
        let stroke = unit * 2.;
        let (end, round) = (unit * 6., unit * 10.);
        let parts = if is_on {
            let corners = Corners {
                top_left: end,
                bottom_left: end,
                ..Default::default()
            };
            let widths = Edges {
                right: px(0.),
                ..Edges::all(stroke)
            };
            [
                line(part(0., 10., 14., 12.), corners, widths),
                fill(part(12., 6., 20., 20.), color).corner_radii(round),
            ]
        } else {
            let corners = Corners {
                top_right: end,
                bottom_right: end,
                ..Default::default()
            };
            [
                line(
                    part(0., 6., 20., 20.),
                    Corners::all(round),
                    Edges::all(stroke),
                ),
                fill(part(18., 10., 14., 12.), color).corner_radii(corners),
            ]
        };
        for part in parts {
            window.paint_quad(part);
        }
    };
    canvas(|_, _, _| {}, paint)
}

/// The room below the baseline in a row of the page. The figure of a toggle stands on the
/// baseline of such a row.
fn below_baseline(window: &Window) -> Pixels {
    px(line_of_page(window).1)
}

/// How much of a row of the page is above and below the baseline.
pub(super) fn line_of_page(window: &Window) -> (f32, f32) {
    let text = window.text_style();
    let size = text.font_size.to_pixels(window.rem_size());
    let row = size * 1.15;
    let above = text_baseline(&text.font(), size, row, window);
    (above.into(), (row - above).into())
}

/// The slot of a picture that is as high as wide unless the layout says both.
fn as_square(slot: Slot) -> Slot {
    let width = match (slot.width, slot.height) {
        (Extent::Hug, Extent::Hug) => Extent::Part(1.),
        (Extent::Hug, Extent::Points(height)) => Extent::Points(height),
        (width, _) => width,
    };
    let is_open = hugs(slot.width) || hugs(slot.height);
    Slot {
        width,
        aspect_ratio: slot.aspect_ratio.or(is_open.then_some(1.)),
        ..slot
    }
}

fn score_id(node: NodeId, score: f64) -> ElementId {
    (part_id(node, "score"), score.to_string()).into()
}
